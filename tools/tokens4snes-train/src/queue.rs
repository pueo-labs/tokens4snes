//! Local FIFO for trainer jobs. The worker owns the OS lock throughout dispatch.

use crate::teach::{escape, unescape};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub(crate) mod preflight;
use preflight::Requirements;

const USAGE: &str = "usage: queue --dir PATH add [preflight flags] -- <trainer verb and args> | list [--requirements] | cancel ID | retry ID | run\n\
     preflight flags: --min-ram-mib N --min-commit-mib N --min-vram-mib N --gpu INDEX\n\
     --require-server LOOPBACK:PORT or --require-idle-server LOOPBACK:PORT";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Pending,
    Running,
    Done,
    Failed,
    Interrupted,
    Cancelled,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug)]
struct Job {
    id: usize,
    added: u64,
    cwd: String,
    args: Vec<String>,
    requirements: Requirements,
    state: State,
    result: String,
}

fn lock(dir: &Path, name: &str, wait: bool) -> Result<File, String> {
    let path = dir.join(name);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    if wait {
        file.lock()
            .map_err(|e| format!("lock {}: {e}", path.display()))?;
    } else {
        file.try_lock()
            .map_err(|e| format!("acquire {}: {e}", path.display()))?;
    }
    Ok(file)
}

/// All ledger access happens while its separate lock is held. Only complete
/// newline-terminated records are replayed. Trim a torn tail before any append.
struct Ledger {
    file: File,
    jobs: Vec<Job>,
    _lock: File,
}

impl Ledger {
    fn open(dir: &Path) -> Result<Self, String> {
        let metadata = lock(dir, "ledger.lock", true)?;
        let path = dir.join("queue.tsv");
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("open {}: {e}", path.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        let complete = bytes
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |pos| pos + 1);
        let content =
            std::str::from_utf8(&bytes[..complete]).map_err(|_| "queue.tsv needs UTF-8")?;
        let mut jobs = Vec::new();
        for (i, line) in content.split_terminator('\n').enumerate() {
            replay(&mut jobs, line).map_err(|e| format!("queue.tsv line {}: {e}", i + 1))?;
        }
        if complete != bytes.len() {
            file.set_len(complete as u64)
                .map_err(|e| format!("trim incomplete queue record: {e}"))?;
            file.sync_data()
                .map_err(|e| format!("sync queue.tsv: {e}"))?;
        }
        file.seek(SeekFrom::End(0))
            .map_err(|e| format!("seek queue.tsv: {e}"))?;
        Ok(Self {
            file,
            jobs,
            _lock: metadata,
        })
    }

    fn record(&mut self, row: &str) -> Result<(), String> {
        replay(&mut self.jobs, row)?;
        writeln!(self.file, "{row}").map_err(|e| format!("append queue.tsv: {e}"))?;
        self.file
            .sync_data()
            .map_err(|e| format!("sync queue.tsv: {e}"))
    }
}

fn replay(jobs: &mut Vec<Job>, row: &str) -> Result<(), String> {
    let fields: Vec<_> = row.split('\t').collect();
    let Some((kind, fields)) = fields.split_first() else {
        return Err("missing event".into());
    };
    let id: usize = fields
        .first()
        .ok_or("missing job ID")?
        .parse()
        .map_err(|_| "invalid job ID")?;
    if matches!(*kind, "add" | "add-v2") {
        let [_, added, cwd, args @ ..] = fields else {
            return Err("invalid add row".into());
        };
        let (requirements, args) = if *kind == "add-v2" {
            let (flags, args) = split_add(args).ok_or("missing preflight flag separator")?;
            (Requirements::parse(flags.iter().copied())?, args)
        } else {
            (Requirements::default(), args)
        };
        let cwd = unescape(cwd);
        if id != jobs.len() + 1 || !Path::new(&cwd).is_absolute() || args.is_empty() {
            return Err("invalid job ID, working directory, or arguments".into());
        }
        jobs.push(Job {
            id,
            added: added.parse().map_err(|_| "invalid enqueue time")?,
            cwd,
            args: args.iter().map(|arg| unescape(arg)).collect(),
            requirements,
            state: State::Pending,
            result: String::new(),
        });
        return Ok(());
    }
    let [_, result] = fields else {
        return Err("invalid state row".into());
    };
    let job = id
        .checked_sub(1)
        .and_then(|i| jobs.get_mut(i))
        .ok_or("unknown job ID")?;
    job.state = match (job.state, *kind) {
        (State::Pending, "running") => State::Running,
        (State::Pending, "cancelled") => State::Cancelled,
        (State::Running, "done") => State::Done,
        (State::Running, "failed") => State::Failed,
        (State::Running, "interrupted") => State::Interrupted,
        (State::Interrupted | State::Failed, "retried") => State::Pending,
        _ => {
            return Err(format!(
                "job {id} is {}, cannot record {kind}",
                job.state.name()
            ));
        }
    };
    job.result = result.to_string();
    Ok(())
}

fn approved(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some(
            "check"
                | "smoke"
                | "sample"
                | "score"
                | "bench"
                | "warmup-tsv"
                | "inspect"
                | "corpus"
                | "stats"
                | "train"
                | "packed-train"
                | "sweep"
                | "fit-curve"
                | "model-fit"
                | "model"
                | "runs"
                | "model-card"
                | "teach"
                | "teach-export"
                | "judge"
                | "judge-report"
                | "judge-export"
                | "judge-agree"
                | "quality-fit"
                | "quality-score"
                | "diff-score"
                | "logit-cache"
                | "assist-export"
                | "assist-teach"
                | "tool-traces"
                | "probe"
                | "heldout"
                | "heldout-compare"
                | "text-export"
                | "planner"
                | "g2p"
                | "decide"
                | "tok-train"
                | "tok-eval"
                | "tok-fallback"
                | "tok-v2"
                | "qat-check"
                | "sealed-check"
                | "overlap-scan"
        )
    )
}

fn split_add<T: AsRef<str>>(args: &[T]) -> Option<(&[T], &[T])> {
    let separator = args.iter().position(|arg| arg.as_ref() == "--")?;
    Some((&args[..separator], &args[separator + 1..]))
}

fn add(dir: &Path, cwd: &str, flags: &[String], args: &[String]) -> Result<String, String> {
    if !approved(args) {
        return Err("queue accepts registered local trainer jobs".into());
    }
    Requirements::parse(flags.iter().map(String::as_str))?;
    let mut ledger = Ledger::open(dir)?;
    let id = ledger.jobs.len() + 1;
    let added = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let kind = if flags.is_empty() { "add" } else { "add-v2" };
    let mut row = format!("{kind}\t{id}\t{added}\t{}", escape(cwd));
    if !flags.is_empty() {
        for flag in flags {
            write!(row, "\t{flag}").unwrap();
        }
        row.push_str("\t--");
    }
    for arg in args {
        write!(row, "\t{}", escape(arg)).unwrap();
    }
    ledger.record(&row)?;
    Ok(format!("queued job {id}"))
}

pub fn run(args: &[String]) -> Result<String, String> {
    let [dir_flag, dir, verb, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    if dir_flag != "--dir" {
        return Err(USAGE.into());
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let dir = cwd.join(dir);
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let dir = fs::canonicalize(dir).map_err(|e| format!("resolve queue directory: {e}"))?;
    match (verb.as_str(), rest) {
        ("add", args) => {
            let (flags, job_args) = split_add(args).ok_or(USAGE)?;
            add(
                &dir,
                cwd.to_str().ok_or("working directory needs UTF-8")?,
                flags,
                job_args,
            )
        }
        ("list", []) => {
            let ledger = Ledger::open(&dir)?;
            let mut out = String::from("id\tstate\tadded_epoch\tresult\tcwd\targv\n");
            for job in ledger.jobs {
                write!(
                    out,
                    "{}\t{}\t{}\t{}\t{}",
                    job.id,
                    job.state.name(),
                    job.added,
                    job.result,
                    escape(&job.cwd)
                )
                .unwrap();
                for arg in job.args {
                    write!(out, "\t{}", escape(&arg)).unwrap();
                }
                out.push('\n');
            }
            Ok(out)
        }
        ("list", [flag]) if flag == "--requirements" => {
            let ledger = Ledger::open(&dir)?;
            let mut out = String::from(
                "id\tstate\tmin_ram_mib\tmin_commit_mib\tmin_vram_mib\tgpu\tserver_state\tendpoint\n",
            );
            for job in ledger.jobs {
                writeln!(
                    out,
                    "{}\t{}\t{}",
                    job.id,
                    job.state.name(),
                    job.requirements
                )
                .unwrap();
            }
            Ok(out)
        }
        ("cancel", [id]) => {
            let id: usize = id.parse().map_err(|_| "invalid job ID")?;
            Ledger::open(&dir)?.record(&format!("cancelled\t{id}\t"))?;
            Ok(format!("cancelled job {id}"))
        }
        ("retry", [id]) => {
            let id: usize = id.parse().map_err(|_| "invalid job ID")?;
            retry(&dir, id)
        }
        ("run", []) => drain(&dir),
        _ => Err(USAGE.into()),
    }
}

/// Explicitly re-queues an interrupted or failed job after verifying that no
/// coordinator or surviving child worker owns the queue or run lock.
fn retry(dir: &Path, id: usize) -> Result<String, String> {
    let _coordinator = lock(dir, "runner.lock", false)?;
    let _execution = lock(dir, "worker.lock", false)?;
    let mut ledger = Ledger::open(dir)?;
    let abandoned: Vec<_> = ledger
        .jobs
        .iter()
        .filter(|j| j.state == State::Running)
        .map(|j| j.id)
        .collect();
    for running_id in abandoned {
        ledger.record(&format!(
            "interrupted\t{running_id}\tworker exited without a result"
        ))?;
    }
    let Some(job) = id.checked_sub(1).and_then(|i| ledger.jobs.get(i)) else {
        return Err(format!("unknown job ID {id}"));
    };
    if !matches!(job.state, State::Interrupted | State::Failed) {
        return Err(format!(
            "job {id} is {}, only interrupted or failed jobs can be retried",
            job.state.name()
        ));
    }
    let mut note = String::new();
    if job.args.first().map(String::as_str) == Some("train")
        && let Some(run_arg) = crate::flag(&job.args, "--run")
    {
        let run_dir = Path::new(&job.cwd).join(&run_arg);
        let train_lock = run_dir.join("train.lock");
        if train_lock.is_file() {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&train_lock)
                .map_err(|e| format!("open {}: {e}", train_lock.display()))?;
            file.try_lock()
                .map_err(|e| format!("run lock still held in {}: {e}", run_dir.display()))?;
        }
        if run_dir.join("eval.pending").is_file() {
            note.push_str(" (pending evaluation journal will reconcile on next run)");
        }
    }
    ledger.record(&format!("retried\t{id}\texplicit retry"))?;
    Ok(format!("retried job {id}{note}"))
}

fn next_job(dir: &Path) -> Result<(Option<usize>, usize), String> {
    // A former coordinator may have died while its worker survived. Running
    // rows can only be marked interrupted while no worker owns this lock.
    let _execution = lock(dir, "worker.lock", false)?;
    let mut ledger = Ledger::open(dir)?;
    let interrupted: Vec<_> = ledger
        .jobs
        .iter()
        .filter(|j| j.state == State::Running)
        .map(|j| j.id)
        .collect();
    for id in &interrupted {
        ledger.record(&format!(
            "interrupted\t{id}\tworker exited without a result"
        ))?;
    }
    Ok((
        ledger
            .jobs
            .iter()
            .find(|j| j.state == State::Pending)
            .map(|j| j.id),
        interrupted.len(),
    ))
}

fn drain(dir: &Path) -> Result<String, String> {
    let _coordinator = lock(dir, "runner.lock", false)?;
    let logs = dir.join("jobs");
    fs::create_dir_all(&logs).map_err(|e| format!("create {}: {e}", logs.display()))?;
    let exe = std::env::current_exe().map_err(|e| format!("find trainer executable: {e}"))?;
    let (mut done, mut failed, mut interrupted) = (0, 0, 0);
    loop {
        let (id, abandoned) = next_job(dir)?;
        interrupted += abandoned;
        let Some(id) = id else { break };
        let path = logs.join(format!("{id}.log"));
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("open {}: {e}", path.display()))?;
        let stderr = log.try_clone().map_err(|e| format!("clone log: {e}"))?;
        let status = Command::new(&exe)
            .arg("__queue-worker")
            .arg(dir)
            .arg(id.to_string())
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(stderr)
            .status()
            .map_err(|e| format!("start job {id}: {e}"))?;
        match Ledger::open(dir)?.jobs[id - 1].state {
            State::Done if status.success() => done += 1,
            State::Done | State::Failed => failed += 1,
            State::Running | State::Cancelled | State::Interrupted => {}
            State::Pending => {
                return Err(format!("job {id} remains pending; see {}", path.display()));
            }
        }
    }
    let summary =
        format!("queue finished: {done} done, {failed} failed, {interrupted} interrupted");
    if failed + interrupted == 0 {
        Ok(summary)
    } else {
        Err(summary)
    }
}

pub fn worker(args: &[String]) -> Result<String, String> {
    let [dir, id] = args else {
        return Err("invalid worker invocation".into());
    };
    let dir = PathBuf::from(dir);
    if !dir.is_absolute() {
        return Err("worker needs an absolute queue directory".into());
    }
    let id: usize = id.parse().map_err(|_| "invalid job ID")?;
    let _execution = lock(&dir, "worker.lock", false)?;
    let (cwd, args) = {
        let mut ledger = Ledger::open(&dir)?;
        let Some(job) = ledger.jobs.iter().find(|j| j.state == State::Pending) else {
            return Err("no pending job".into());
        };
        if job.id != id
            || !approved(&job.args)
            || ledger.jobs.iter().any(|j| j.state == State::Running)
        {
            return Err("worker job is no longer the oldest pending approved job".into());
        }
        job.requirements
            .check()
            .map_err(|e| format!("job {id} preflight blocked: {e}"))?;
        let config = (job.cwd.clone(), job.args.clone());
        ledger.record(&format!("running\t{id}\tpid={}", std::process::id()))?;
        config
    };
    let start = Instant::now();
    let result = std::env::set_current_dir(&cwd)
        .map_err(|e| format!("enter job directory {cwd}: {e}"))
        .and_then(|()| crate::dispatch(&args));
    // Flush the receipt before recording a completed job. This is the only
    // process that runs trainer code, so a coordinator can safely go away.
    let (state, exit) = match &result {
        Ok(report) => {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{report}")
                .and_then(|()| out.flush())
                .map_err(|e| format!("write job {id} log: {e}"))?;
            ("done", 0)
        }
        Err(error) => {
            let mut out = std::io::stderr().lock();
            writeln!(out, "{error}")
                .and_then(|()| out.flush())
                .map_err(|e| format!("write job {id} log: {e}"))?;
            ("failed", 1)
        }
    };
    let millis = start.elapsed().as_millis();
    Ledger::open(&dir)?.record(&format!("{state}\t{id}\texit={exit} elapsed_ms={millis}"))?;
    result
        .map(|_| format!("job {id} complete"))
        .map_err(|_| format!("job {id} failed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_round_trips_arguments_and_cancels_pending_only() {
        let cwd = std::env::current_dir().unwrap();
        let weird_arg = "unicode café\tline\nback\\slash";
        let mut jobs = Vec::new();
        let row = format!(
            "add\t1\t123\t{}\tstats\t\t{}",
            escape(cwd.to_str().unwrap()),
            escape(weird_arg)
        );
        replay(&mut jobs, &row).unwrap();
        assert_eq!(jobs[0].args, ["stats", "", weird_arg]);
        assert_eq!(jobs[0].cwd, cwd.to_str().unwrap());
        replay(&mut jobs, "cancelled\t1\t").unwrap();
        assert_eq!(jobs[0].state, State::Cancelled);
        assert!(replay(&mut jobs, "running\t1\tpid=8").is_err());
        replay(&mut jobs, &row.replacen("add\t1", "add\t2", 1)).unwrap();
        replay(&mut jobs, "running\t2\tpid=9").unwrap();
        assert!(replay(&mut jobs, "cancelled\t2\t").is_err());
    }
}
