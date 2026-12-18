//! A single in-flight evaluation under the existing run lock.

use super::{
    Checkpoint, State, checkpoint_name, load_state_with_digest, publish_checkpoint, save_state,
    sha256_hex,
};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const LOG_CAP: u64 = 16 * 1024 * 1024;

pub(super) struct Journal<'a> {
    dir: &'a Path,
}

struct Pending {
    step: usize,
    original: Option<String>,
    next: String,
    log_bytes: usize,
    log_digest: String,
    row: String,
}

impl Pending {
    fn parse(raw: &[u8]) -> Result<Self, String> {
        let (digest, body) = raw
            .split_at_checked(64)
            .ok_or("evaluation journal truncated")?;
        if sha256_hex(body).as_bytes() != digest {
            return Err("evaluation journal checksum mismatch".into());
        }
        let data: Value =
            serde_json::from_slice(body).map_err(|e| format!("evaluation journal: {e}"))?;
        let string = |key: &str| {
            data[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("missing evaluation journal {key}"))
        };
        let digest = |key| {
            let value = string(key)?;
            if value.len() != 64
                || !value
                    .bytes()
                    .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Err(format!("invalid evaluation journal {key} digest"));
            }
            Ok(value)
        };
        let number = |key: &str| {
            data[key]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("invalid evaluation journal {key}"))
        };
        if data["version"] != 1 || data.get("original").is_none() {
            return Err("unsupported evaluation journal".into());
        }
        Ok(Self {
            step: number("step")?,
            original: if data["original"].is_null() {
                None
            } else {
                Some(digest("original")?)
            },
            next: digest("next")?,
            log_bytes: number("log_bytes")?,
            log_digest: digest("log_digest")?,
            row: string("row")?,
        })
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        let raw = serde_json::to_vec(&json!({
            "version": 1, "step": self.step, "original": self.original, "next": self.next,
            "log_bytes": self.log_bytes, "log_digest": self.log_digest, "row": self.row,
        }))
        .map_err(|e| format!("encode evaluation journal: {e}"))?;
        let mut bytes = sha256_hex(&raw).into_bytes();
        bytes.extend(raw);
        Ok(bytes)
    }

    fn validate_row(&self, bin: &[u8]) -> Result<(), String> {
        let columns: Vec<_> = self.row.split('\t').collect();
        let expected_checkpoint = format!("{} {}", checkpoint_name(self.step), sha256_hex(bin));
        if self.row.contains(['\n', '\r'])
            || !matches!(columns.len(), 9 | 11)
            || columns[0] != self.step.to_string()
            || columns[8] != expected_checkpoint
        {
            return Err("pending evaluation row does not match its checkpoint".into());
        }
        Ok(())
    }
}

fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(true),
        Ok(_) => Err(format!("expected regular file {}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("stat {}: {e}", path.display())),
    }
}

pub(super) fn sync_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    File::open(dir)
        .and_then(|file| file.sync_all())
        .map_err(|e| format!("sync evaluation directory {}: {e}", dir.display()))?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn read_known(file: &mut File, cap: u64) -> Result<Vec<u8>, String> {
    let mut raw = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("read evaluation evidence: {e}"))?;
    if raw.len() as u64 > cap {
        return Err("evaluation evidence exceeds its read limit".into());
    }
    Ok(raw)
}

fn state_trailer(path: &Path) -> Result<Option<String>, String> {
    if !exists(path)? {
        return Ok(None);
    }
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut digest = [0; 64];
    file.seek(SeekFrom::End(-64))
        .and_then(|_| file.read_exact(&mut digest))
        .map_err(|e| format!("read {} state checksum: {e}", path.display()))?;
    String::from_utf8(digest.to_vec())
        .map(Some)
        .map_err(|_| "invalid state checksum".into())
}

impl<'a> Journal<'a> {
    pub(super) fn new(dir: &'a Path) -> Self {
        Self { dir }
    }

    fn marker(&self) -> PathBuf {
        self.dir.join("eval.pending")
    }

    fn staged(&self) -> PathBuf {
        self.dir.join("eval-state.pending")
    }

    fn log(&self) -> Result<(File, Vec<u8>), String> {
        let path = self.dir.join("log.tsv");
        if !exists(&path)? {
            return Err("pending evaluation requires its original log.tsv".into());
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("open evaluation log: {e}"))?;
        file.rewind()
            .map_err(|e| format!("rewind evaluation log: {e}"))?;
        let raw = read_known(&mut file, LOG_CAP)?;
        Ok((file, raw))
    }

    pub(super) fn validate_progress(
        &self,
        header: &str,
        step: usize,
        steps: usize,
        every: usize,
    ) -> Result<(), String> {
        let (_, raw) = self.log()?;
        let log = std::str::from_utf8(&raw).map_err(|_| "evaluation log needs UTF-8")?;
        let mut lines = log.lines();
        if !log.ends_with('\n') || lines.next() != Some(header) || step > steps {
            return Err("evaluation log header, tail or optimizer step is invalid".into());
        }
        let expected = (every..=step)
            .step_by(every)
            .chain((step == steps && !step.is_multiple_of(every)).then_some(step));
        for expected in expected {
            let got = lines
                .next()
                .and_then(|line| line.split_once('\t'))
                .and_then(|(step, _)| step.parse::<usize>().ok());
            if got != Some(expected) {
                return Err(format!(
                    "missing or unexpected evaluation log row at step {expected}; no pending evidence to recover"
                ));
            }
        }
        if lines.next().is_some() {
            return Err("evaluation log has rows beyond the current optimizer state".into());
        }
        Ok(())
    }

    fn prepare(
        &self,
        config: &str,
        state: &State,
        previous: Option<&str>,
        row: &str,
    ) -> Result<Pending, String> {
        let marker = self.marker();
        if exists(&marker)? {
            return Err("cannot stage a second pending evaluation".into());
        }
        let (file, log) = self.log()?;
        if !log.ends_with(b"\n") {
            return Err("evaluation log ends in a different incomplete row".into());
        }
        file.sync_all()
            .map_err(|e| format!("sync prior evaluation log: {e}"))?;
        exists(&self.staged())?;
        let next = save_state(&self.staged(), config, state)?;
        let pending = Pending {
            step: state.step,
            original: previous.map(str::to_owned),
            next,
            log_bytes: log.len(),
            log_digest: sha256_hex(&log),
            row: row.to_owned(),
        };
        let raw = pending.bytes()?;
        let stage = marker.with_extension("tmp");
        super::clear_checkpoint_stage(&stage)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stage)
            .map_err(|e| format!("create evaluation marker stage: {e}"))?;
        file.write_all(&raw)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("sync evaluation marker: {e}"))?;
        drop(file);
        fs::hard_link(&stage, marker).map_err(|e| format!("publish pending evaluation: {e}"))?;
        sync_dir(self.dir)?;
        super::clear_checkpoint_stage(&stage)?;
        Ok(pending)
    }

    fn apply(&self, pending: &Pending, bin: &[u8]) -> Result<(), String> {
        pending.validate_row(bin)?;
        let (mut log, raw) = self.log()?;
        let (prefix, suffix) = raw
            .split_at_checked(pending.log_bytes)
            .ok_or("evaluation log became shorter")?;
        let row = format!("{}\n", pending.row);
        if sha256_hex(prefix) != pending.log_digest || !row.as_bytes().starts_with(suffix) {
            return Err("evaluation log conflicts with the pending row".into());
        }
        let path = self.dir.join("state.t4s");
        let staged = self.staged();
        let current = state_trailer(&path)?;
        let staged_digest = state_trailer(&staged)?;
        if staged_digest
            .as_ref()
            .is_some_and(|digest| *digest != pending.next)
            || (current.as_deref() != Some(&pending.next)
                && (current != pending.original || staged_digest.as_deref() != Some(&pending.next)))
        {
            return Err("optimizer state conflicts with pending evaluation".into());
        }
        let checkpoint = self.dir.join(checkpoint_name(pending.step));
        exists(&checkpoint)?;
        publish_checkpoint(&checkpoint, bin)?;
        if current.as_deref() != Some(&pending.next) {
            fs::rename(&staged, path)
                .map_err(|e| format!("publish evaluated optimizer state: {e}"))?;
        }
        sync_dir(self.dir)?;
        log.write_all(&row.as_bytes()[suffix.len()..])
            .and_then(|()| log.sync_all())
            .map_err(|e| format!("sync evaluated row: {e}"))?;
        super::clear_checkpoint_stage(&staged)?;
        fs::remove_file(self.marker()).map_err(|e| format!("clear pending evaluation: {e}"))?;
        sync_dir(self.dir)
    }

    pub(super) fn commit(
        &self,
        config: &str,
        state: &State,
        previous: Option<&str>,
        bin: &[u8],
        row: &str,
    ) -> Result<String, String> {
        let pending = self.prepare(config, state, previous, row)?;
        self.apply(&pending, bin)?;
        Ok(pending.next)
    }

    pub(super) fn recover(
        &self,
        config: &str,
        template: &Checkpoint,
        steps: usize,
        every: usize,
    ) -> Result<(), String> {
        let marker = self.marker();
        if !exists(&marker)? {
            return Ok(());
        }
        let mut file = File::open(marker).map_err(|e| format!("open evaluation journal: {e}"))?;
        let pending = Pending::parse(&read_known(&mut file, 16 * 1024)?)?;
        drop(file);
        if pending.step == 0
            || pending.step > steps
            || (pending.step != steps && !pending.step.is_multiple_of(every))
        {
            return Err("pending evaluation has an unexpected step".into());
        }
        let path = self.dir.join("state.t4s");
        let staged = self.staged();
        let canonical = state_trailer(&path)?;
        let origin = if canonical.as_deref() == Some(&pending.next) {
            &path
        } else {
            &staged
        };
        let (state, digest) = load_state_with_digest(origin, config, &template.shape)?;
        if state.step != pending.step || digest != pending.next {
            return Err("pending evaluation does not match optimizer state".into());
        }
        if origin == &staged && canonical.is_some() {
            let (current, checksum) = load_state_with_digest(&path, config, &template.shape)?;
            if Some(checksum) != pending.original || current.step >= state.step {
                return Err("previous optimizer state conflicts with pending evaluation".into());
            }
        }
        self.apply(&pending, &template.with_families(&state.params)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ckpt::Shape;
    use crate::train::tests::TempRun;

    fn fixture() -> (Checkpoint, State, Vec<u8>, String) {
        let template = Checkpoint::blank(Shape::parse("4,8,1,2,1", 8).unwrap());
        let mut params = template.families();
        params[0][0] = 1.0;
        let state = State {
            step: 2,
            params,
            m: template.families(),
            v: template.families(),
        };
        let bin = template.with_families(&state.params).unwrap();
        let row = format!(
            "2\t0.1\t1\t2\t3\t4\t5\t6\t{} {}",
            checkpoint_name(2),
            sha256_hex(&bin)
        );
        (template, state, bin, row)
    }

    #[test]
    fn evaluation_recovers_from_each_published_boundary() {
        let (template, state, bin, row) = fixture();
        for boundary in 0..=4 {
            let dir = TempRun::new();
            let j = Journal::new(&dir.0);
            let log = dir.0.join("log.tsv");
            let path = dir.0.join("state.t4s");
            let checkpoint = dir.0.join(checkpoint_name(2));
            fs::write(&log, "header\n").unwrap();
            let previous = State {
                step: 1,
                params: template.families(),
                m: template.families(),
                v: template.families(),
            };
            let digest = save_state(&path, "fixture", &previous).unwrap();
            let pending = j.prepare("fixture", &state, Some(&digest), &row).unwrap();
            if boundary >= 1 {
                publish_checkpoint(&checkpoint, &bin).unwrap();
            }
            if boundary >= 2 {
                fs::rename(j.staged(), &path).unwrap();
            }
            if boundary == 3 {
                fs::write(&log, format!("header\n{}", &row[..12])).unwrap();
            }
            if boundary == 4 {
                fs::write(&log, format!("header\n{row}\n")).unwrap();
            }
            j.recover("fixture", &template, 2, 1).unwrap();
            j.recover("fixture", &template, 2, 1).unwrap();
            assert_eq!(
                fs::read_to_string(&log).unwrap(),
                format!("header\n{row}\n")
            );
            assert_eq!(fs::read(&checkpoint).unwrap(), bin);
            assert_eq!(
                load_state_with_digest(&path, "fixture", &template.shape)
                    .unwrap()
                    .1,
                pending.next
            );
            assert!(!j.marker().exists());
            assert!(!j.staged().exists());
            assert!(!dir.0.join("run.json").exists());
        }
    }

    #[test]
    fn evaluation_refuses_conflicting_log_state_or_checkpoint_without_replacing_them() {
        let (template, state, bin, row) = fixture();
        for conflict in ["log", "state", "checkpoint"] {
            let dir = TempRun::new();
            let j = Journal::new(&dir.0);
            let log = dir.0.join("log.tsv");
            fs::write(&log, "header\n").unwrap();
            j.prepare("fixture", &state, None, &row).unwrap();
            let modified = match conflict {
                "log" => log,
                "state" => dir.0.join("state.t4s"),
                _ => dir.0.join(checkpoint_name(2)),
            };
            fs::write(&modified, "different").unwrap();
            assert!(j.recover("fixture", &template, 2, 1).is_err(), "{conflict}");
            assert_eq!(fs::read(&modified).unwrap(), b"different");
            assert!(j.marker().exists());
            assert!(j.staged().exists());
        }
        assert_eq!(template.with_families(&state.params).unwrap(), bin);
    }

    #[test]
    fn progress_without_pending_evidence_rejects_gaps_and_torn_rows() {
        let (template, state, _, row) = fixture();
        let dir = TempRun::new();
        let j = Journal::new(&dir.0);
        let log = dir.0.join("log.tsv");
        save_state(&j.staged(), "fixture", &state).unwrap();
        fs::write(&log, "header\n").unwrap();
        j.recover("fixture", &template, 2, 2).unwrap();
        assert!(!dir.0.join("state.t4s").exists());
        assert!(j.validate_progress("header", 1, 2, 2).is_ok());
        for text in ["header\n".to_owned(), format!("header\n{row}")] {
            fs::write(&log, text).unwrap();
            assert!(j.validate_progress("header", 2, 2, 2).is_err());
        }
        fs::write(&log, format!("header\n{row}\n")).unwrap();
        assert!(j.validate_progress("header", 2, 2, 2).is_ok());
        assert!(j.validate_progress("header", 2, 2, 1).is_err());
    }
}
