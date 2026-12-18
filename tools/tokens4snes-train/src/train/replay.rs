//! Fixed numbers of primary and general windows per optimizer update.
//! Each independently shuffled stream is addressed by the absolute step.
use super::{Checkpoint, Config, Rng, Split, numeric_option, sha256_hex};
use std::collections::HashSet;
use std::path::Path;

fn options(args: &[String], batch: usize) -> Result<Option<(&Path, usize)>, String> {
    let rows = numeric_option::<usize>(args, "--replay-rows")?;
    let mut dirs = args
        .iter()
        .enumerate()
        .filter(|(_, arg)| *arg == "--replay-corpus");
    let first = dirs.next();
    if dirs.next().is_some() || args.iter().any(|v| v.starts_with("--replay-corpus=")) {
        return Err("supply --replay-corpus DIR once".into());
    }
    match (first, rows) {
        (None, None) => Ok(None),
        (Some((i, _)), Some(n)) if n > 0 && n < batch => {
            let path = args
                .get(i + 1)
                .filter(|s| !s.is_empty() && !s.starts_with("--"));
            Ok(Some((
                Path::new(path.ok_or("missing --replay-corpus directory")?),
                n,
            )))
        }
        _ => Err(
            "use --replay-corpus DIR with --replay-rows N strictly between 0 and --batch".into(),
        ),
    }
}

fn disjoint(a: &Split, b: &Split) -> Result<(), String> {
    let (short, long) = if a.starts.len() <= b.starts.len() {
        (a, b)
    } else {
        (b, a)
    };
    let docs: HashSet<&[u16]> = (0..short.starts.len()).map(|i| short.doc(i)).collect();
    if (0..long.starts.len()).any(|i| docs.contains(long.doc(i))) {
        return Err(
            "replay and primary corpora share an encoded training or development document".into(),
        );
    }
    Ok(())
}

pub(super) fn append(
    args: &[String],
    config: &Config,
    template: &Checkpoint,
    train: &mut Split,
    dev: &Split,
    line: &mut String,
) -> Result<usize, String> {
    let Some((path, rows)) = options(args, config.batch)? else {
        return Ok(0);
    };
    let manifest =
        std::fs::read(path.join("manifest.tsv")).map_err(|e| format!("replay manifest: {e}"))?;
    let extra = Split::read_with_manifest(path, "train", &manifest)?;
    let extra_dev = Split::read_with_manifest(path, "dev", &manifest)?;
    disjoint(train, &extra)?;
    disjoint(dev, &extra)?;
    disjoint(train, &extra_dev)?;
    disjoint(train, dev)?;
    disjoint(&extra, &extra_dev)?;
    let docs = train
        .starts
        .len()
        .checked_add(extra.starts.len())
        .ok_or("replay document count overflow")?;
    if docs > u32::MAX as usize || extra.starts.is_empty() || train.starts.is_empty() {
        return Err("invalid replay document count".into());
    }
    let base = train.tokens.len() as u64;
    train
        .tokens
        .try_reserve_exact(extra.tokens.len())
        .map_err(|e| format!("replay tokens: {e}"))?;
    train
        .starts
        .extend(extra.starts.into_iter().map(|start| base + start));
    train.bytes.extend(extra.bytes);
    train.tokens.extend(extra.tokens);
    line.push_str(&format!(
        " replay_v1={} replay_rows={rows} replay_template={}",
        sha256_hex(&manifest),
        sha256_hex(&template.raw)
    ));
    Ok(rows)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SamplerKind {
    Legacy,
    Feistel,
}

struct Stream {
    start: u32,
    end: u32,
    rows: usize,
    per_epoch: usize,
    seed: u64,
    kind: SamplerKind,
    epoch: Option<usize>,
    order: Vec<u32>,
    batch: Vec<u32>,
}

impl Stream {
    fn new(start: usize, end: usize, rows: usize, seed: u64, kind: SamplerKind) -> Result<Self, String> {
        if rows == 0 || start >= end || end - start < rows || end > u32::MAX as usize {
            return Err("batch larger than the training windows in a source".into());
        }
        Ok(Self {
            start: start as u32,
            end: end as u32,
            rows,
            per_epoch: (end - start) / rows,
            seed,
            kind,
            epoch: None,
            order: Vec::new(),
            batch: Vec::with_capacity(rows),
        })
    }

    fn at(&mut self, step: usize) -> &[u32] {
        let epoch = step / self.per_epoch;
        let at = step % self.per_epoch * self.rows;
        match self.kind {
            SamplerKind::Legacy => {
                if self.epoch != Some(epoch) {
                    self.order.clear();
                    self.order.extend(self.start..self.end);
                    let mut rng = Rng(self.seed.wrapping_mul(0x9e37_79b9) ^ (epoch as u64 + 1));
                    for i in (1..self.order.len()).rev() {
                        self.order.swap(i, rng.below(i + 1));
                    }
                    self.epoch = Some(epoch);
                }
                &self.order[at..at + self.rows]
            }
            SamplerKind::Feistel => {
                let len = (self.end - self.start) as usize;
                let perm = crate::corpus_mmap::FeistelPermutation::new(len, self.seed, epoch);
                self.batch.clear();
                for offset in at..at + self.rows {
                    self.batch.push(self.start + perm.permute(offset) as u32);
                }
                &self.batch
            }
        }
    }
}

pub(crate) struct Sampler {
    primary: Stream,
    replay: Option<Stream>,
    mixed: Vec<u32>,
}

impl Sampler {
    pub(crate) fn new_with_kind(
        primary: usize,
        total: usize,
        batch: usize,
        rows: usize,
        seed: u64,
        kind: SamplerKind,
    ) -> Result<Self, String> {
        let n = batch.checked_sub(rows).ok_or("replay rows exceed batch")?;
        let replay = (rows > 0)
            .then(|| Stream::new(primary, total, rows, seed ^ (1 << 63), kind))
            .transpose()?;
        Ok(Self {
            primary: Stream::new(0, primary, n, seed, kind)?,
            replay,
            mixed: Vec::new(),
        })
    }

    #[cfg(test)]
    pub(super) fn new(
        primary: usize,
        total: usize,
        batch: usize,
        rows: usize,
        seed: u64,
    ) -> Result<Self, String> {
        Self::new_with_kind(primary, total, batch, rows, seed, SamplerKind::Legacy)
    }

    pub(crate) fn indices(&mut self, step: usize) -> &[u32] {
        let primary = self.primary.at(step);
        let Some(other) = &mut self.replay else {
            return primary;
        };
        self.mixed.clear();
        self.mixed.extend_from_slice(primary);
        self.mixed.extend_from_slice(other.at(step));
        &self.mixed
    }

    pub(super) fn transitions_before(
        &mut self,
        step: usize,
        windows: &[(u32, u32, u16)],
        mut cooldown: Option<(&super::CooldownSource, &mut Sampler)>,
    ) -> Result<u64, String> {
        let mut count = 0u64;
        for s in 0..step {
            let indices = self.indices(s);
            let mut primary = indices.len();
            if let Some((src, sampler)) = cooldown.as_mut() {
                let n = src.row_count(s, primary);
                primary -= n;
                for &index in &sampler.indices(s)[..n] {
                    count = count
                        .checked_add(u64::from(src.windows[index as usize].2) - 1)
                        .ok_or("cooldown transition overflow")?;
                }
            }
            for &index in &indices[..primary] {
                count = count
                    .checked_add(u64::from(windows[index as usize].2) - 1)
                    .ok_or("transition overflow")?;
            }
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_ambiguous_or_empty_replay_requests() {
        for flags in [
            "--replay-rows 2",
            "--replay-corpus dir",
            "--replay-corpus dir --replay-corpus dir --replay-rows 1",
            "--replay-corpus=dir --replay-rows 1",
            "--replay-corpus dir --replay-rows 0",
            "--replay-corpus dir --replay-rows 4",
            "--replay-rows 1 --replay-corpus",
            "--replay-rows 1 --replay-corpus --other",
        ] {
            let args: Vec<_> = flags.split_whitespace().map(String::from).collect();
            assert!(options(&args, 4).is_err(), "{flags}");
        }
        assert!(options(&[], 4).unwrap().is_none());
        assert!(Sampler::new(3, 6, 5, 1, 1).is_err());
        assert!(Sampler::new(4, 5, 4, 2, 1).is_err());
    }

    #[test]
    fn ordinary_training_keeps_the_original_shuffle() {
        let mut sampler = Sampler::new(7, 7, 3, 0, 139).unwrap();
        for (step, expected) in [
            [2, 6, 0],
            [4, 5, 1],
            [6, 2, 1],
            [3, 5, 4],
            [5, 3, 4],
            [6, 0, 1],
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(sampler.indices(step), expected);
        }
    }

    #[test]
    fn independent_epochs_resume_at_identical_windows_and_counts() {
        let windows: Vec<_> = (0..18).map(|i| (i, 0, i as u16 + 2)).collect();
        let mut sampler = Sampler::new(7, 18, 5, 2, 139).unwrap();
        let mut solo = Sampler::new(7, 7, 3, 0, 139).unwrap();
        let mut seen = 0;
        for step in 0..17 {
            let ids = sampler.indices(step);
            assert_eq!(&ids[..3], solo.indices(step));
            assert_eq!(ids.len(), 5);
            assert!(ids[..3].iter().all(|&i| i < 7));
            assert!(ids[3..].iter().all(|&i| (7..18).contains(&i)));
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 5);
            let mut resumed = Sampler::new(7, 18, 5, 2, 139).unwrap();
            assert_eq!(resumed.indices(step), ids);
            assert_eq!(resumed.transitions_before(step, &windows, None).unwrap(), seen);
            seen += ids.iter().map(|&i| u64::from(i + 1)).sum::<u64>();
        }
    }

    #[test]
    fn training_and_development_documents_must_not_cross() {
        let make = |ids: &[u16]| Split {
            tokens: ids.iter().flat_map(|&v| [1, v, 2]).collect(),
            starts: (0..ids.len() as u64).map(|i| 3 * i).collect(),
            bytes: vec![1; ids.len()],
        };
        assert!(disjoint(&make(&[4, 5]), &make(&[6])).is_ok());
        assert!(disjoint(&make(&[4, 5]), &make(&[5])).is_err());
    }

    #[cfg(feature = "flex")]
    #[test]
    fn cpu_mixed_run_round_trips_and_resumes_across_two_epoch_boundaries() {
        use super::super::{tests::TempRun, train_with_vocab};
        use std::fs;

        fn corpus(dir: &Path, base: u16, docs: usize) {
            fs::create_dir(dir).unwrap();
            let mut manifest = String::from("split\ttok_sha256\tidx_sha256\ttokens\tdocs\n");
            for (name, first, count) in
                [("train", base, docs), ("dev", base + 10, 2), ("test", 0, 0)]
            {
                let mut tokens = Vec::new();
                let mut index = Vec::new();
                for i in 0..count {
                    index.extend_from_slice(&((tokens.len() / 2) as u64).to_le_bytes());
                    index.extend_from_slice(&2u32.to_le_bytes());
                    for id in [1, first + i as u16, 3, 2] {
                        tokens.extend_from_slice(&id.to_le_bytes());
                    }
                }
                // The test files deliberately do not exist.
                if name != "test" {
                    fs::write(dir.join(format!("{name}.tok")), &tokens).unwrap();
                    fs::write(dir.join(format!("{name}.idx")), &index).unwrap();
                }
                manifest.push_str(&format!(
                    "{name}\t{}\t{}\t{}\t{count}\n",
                    sha256_hex(&tokens),
                    sha256_hex(&index),
                    tokens.len() / 2
                ));
            }
            manifest.push_str(&format!("\ntokenizer\t{}\n", crate::tok::EXPECTED_SHA256));
            fs::write(dir.join("manifest.tsv"), manifest).unwrap();
        }

        let root = TempRun::new();
        let a = root.0.join("primary");
        let b = root.0.join("general");
        corpus(&a, 20, 5);
        corpus(&b, 50, 3);
        let run = |name: &str, pause: bool, quota: &str| {
            let mut args: Vec<_> = "train --backend cpu --init scratch --shape 8,16,1,2,1 --context 8 --steps 5 --batch 3 --seq 4 --eval-every 2"
                .split_whitespace().map(String::from).collect();
            for (opt, path) in [
                ("--run", root.0.join(name)),
                ("--corpus", a.clone()),
                ("--replay-corpus", b.clone()),
            ] {
                args.extend([opt.to_string(), path.to_str().unwrap().to_string()]);
            }
            args.extend(["--replay-rows".to_string(), quota.to_string()]);
            if pause {
                args.extend(["--pause-after".to_string(), "3".to_string()]);
            }
            train_with_vocab(&args, || Ok(vec![vec![b'x']; 512]))
        };
        run("one", false, "1").unwrap();
        run("two", true, "1").unwrap();
        let two = root.0.join("two");
        assert!(!two.join("run.json").exists());
        assert!(run("two", false, "2").is_err());
        run("two", false, "1").unwrap();
        for file in [
            "step0000002.bin",
            "step0000004.bin",
            "step0000005.bin",
            "state.t4s",
        ] {
            assert_eq!(
                fs::read(root.0.join("one").join(file)).unwrap(),
                fs::read(two.join(file)).unwrap(),
                "{file}"
            );
        }
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(two.join("run.json")).unwrap()).unwrap();
        assert_eq!(json["status"], "complete");
        assert_eq!(json["rows"][2]["tokens_as_logged"], 45);
        let verify = ["--verify".to_string(), two.to_str().unwrap().to_string()];
        crate::runs::run(&verify).unwrap();
        assert!(
            run("two", false, "1")
                .unwrap()
                .contains("completed and verified")
        );
        fs::remove_file(two.join("run.json")).unwrap();
        assert!(run("two", false, "1").unwrap_err().contains("--backfill"));
        crate::runs::run(&["--backfill".into(), verify[1].clone()]).unwrap();
        assert!(run("two", false, "1").is_ok());
        fs::remove_file(root.0.join("one/state.t4s")).unwrap();
        assert!(
            run("one", false, "1")
                .unwrap_err()
                .contains("without resumable state")
        );
        let original = fs::read(b.join("manifest.tsv")).unwrap();
        fs::write(
            b.join("manifest.tsv"),
            [original.as_slice(), b"\n"].concat(),
        )
        .unwrap();
        assert!(run("two", false, "1").is_err());
    }
}
