use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn queue(cwd: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tokens4snes-train"))
        .current_dir(cwd)
        .args(["queue", "--dir"])
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn preflight_blocks_fifo_without_claiming_job_then_allows_retry() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "tokens4snes-queue-preflight-{}-{unique}",
        std::process::id()
    ));
    let dir = root.join("queue");
    fs::create_dir_all(root.join("data")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let guarded = queue(
        &root,
        &dir,
        &[
            "add",
            "--require-idle-server",
            &addr,
            "--",
            "stats",
            "--input",
            "data",
        ],
    );
    assert!(guarded.status.success(), "{:?}", guarded);
    assert!(
        queue(&root, &dir, &["add", "--", "stats", "--input", "data"])
            .status
            .success()
    );
    let listing = queue(&root, &dir, &["list"]);
    assert!(listing.status.success());
    let listing = String::from_utf8(listing.stdout).unwrap();
    assert!(listing.starts_with("id\tstate\tadded_epoch\tresult\tcwd\targv\n"));
    assert!(
        listing
            .lines()
            .nth(1)
            .unwrap()
            .ends_with("\tstats\t--input\tdata")
    );
    assert!(!listing.contains(&addr));

    let requirements = queue(&root, &dir, &["list", "--requirements"]);
    assert!(requirements.status.success());
    let requirements = String::from_utf8(requirements.stdout).unwrap();
    assert_eq!(
        requirements.trim_end(),
        format!(
            "id\tstate\tmin_ram_mib\tmin_commit_mib\tmin_vram_mib\tgpu\tserver_state\tendpoint\n\
             1\tpending\t-\t-\t-\t-\trefused\t{addr}\n\
             2\tpending\t-\t-\t-\t-\t-\t-"
        )
    );
    assert!(!queue(&root, &dir, &["list", "--unknown"]).status.success());
    let ledger = dir.join("queue.tsv");
    let before = fs::read_to_string(&ledger).unwrap();
    let blocked = queue(&root, &dir, &["run"]);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("job 1 remains pending"));
    assert_eq!(fs::read_to_string(&ledger).unwrap(), before);
    assert!(
        fs::read_to_string(dir.join("jobs/1.log"))
            .unwrap()
            .contains(&addr)
    );
    assert!(!dir.join("jobs/2.log").exists());
    drop(listener);
    let retry = queue(&root, &dir, &["run"]);
    assert!(retry.status.success(), "{:?}", retry);
    let ledger = fs::read_to_string(&ledger).unwrap();
    assert!(ledger.find("done\t1\t").unwrap() < ledger.find("running\t2\t").unwrap());
    fs::remove_dir_all(root).unwrap();
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn preflight_reads_platform_memory_and_checks_ram_and_commit_independently() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "tokens4snes-queue-memory-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&root).unwrap();
    for (flag, metric) in [
        ("--min-ram-mib", "available RAM"),
        ("--min-commit-mib", "commit headroom"),
    ] {
        let dir = root.join(flag);
        let added = queue(
            &root,
            &dir,
            &["add", flag, &u64::MAX.to_string(), "--", "stats"],
        );
        assert!(added.status.success(), "{added:?}");
        let blocked = queue(&root, &dir, &["run"]);
        assert!(!blocked.status.success(), "{blocked:?}");
        let log = fs::read_to_string(dir.join("jobs/1.log")).unwrap();
        assert!(
            log.contains(&format!("preflight blocked: {metric} ")),
            "{log}"
        );
        assert!(
            !fs::read_to_string(dir.join("queue.tsv"))
                .unwrap()
                .contains("running\t")
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn queue_serializes_workers_and_recovers_only_abandoned_records() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("tokens4snes-queue-{}-{unique}", std::process::id()));
    let cwd = root.join("job cwd");
    let dir = root.join("queue");
    fs::create_dir_all(cwd.join("data set")).unwrap();
    for _ in 0..4 {
        let added = queue(&cwd, &dir, &["add", "--", "stats", "--input", "data set"]);
        assert!(
            added.status.success(),
            "{}",
            String::from_utf8_lossy(&added.stderr)
        );
    }
    assert!(queue(&cwd, &dir, &["cancel", "2"]).status.success());
    assert!(
        !queue(&cwd, &dir, &["add", "--", "queue", "run"])
            .status
            .success()
    );

    let ledger = dir.join("queue.tsv");
    // Simulate an abandoned running row followed by a torn completion event.
    let before = fs::read_to_string(&ledger).unwrap();
    fs::write(&ledger, format!("{before}running\t1\tpid=0\ndone\t1\t")).unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(dir.join("worker.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert!(!queue(&root, &dir, &["run"]).status.success());
    assert!(fs::read_to_string(&ledger).unwrap().ends_with("done\t1\t"));
    drop(lock);

    // Job 1 stays interrupted, job 2 stays cancelled, and jobs 3 and 4 run
    // serially from their saved working directory, not the coordinator's.
    let drained = queue(&root, &dir, &["run"]);
    assert!(!drained.status.success());
    assert!(String::from_utf8_lossy(&drained.stderr).contains("2 done, 0 failed, 1 interrupted"));
    let after = fs::read_to_string(&ledger).unwrap();
    let events: Vec<_> = after
        .lines()
        .skip(4)
        .map(|line| line.splitn(3, '\t').take(2).collect::<Vec<_>>())
        .collect();
    assert_eq!(
        events,
        [
            ["cancelled", "2"],
            ["running", "1"],
            ["interrupted", "1"],
            ["running", "3"],
            ["done", "3"],
            ["running", "4"],
            ["done", "4"]
        ]
    );
    assert!(!dir.join("jobs/1.log").exists());
    assert!(!dir.join("jobs/2.log").exists());
    for id in [3, 4] {
        assert!(
            fs::read_to_string(dir.join(format!("jobs/{id}.log")))
                .unwrap()
                .contains("0 files")
        );
    }
    assert!(!queue(&root, &dir, &["cancel", "3"]).status.success());
    assert!(queue(&root, &dir, &["run"]).status.success());
    fs::remove_dir_all(root).unwrap();
}

/// Helper invoked as a separate OS child process by `surviving_child_lock_blocks_recovery_until_release`.
#[test]
#[ignore]
fn hold_lock_child() {
    let lock_path = std::env::var("T4S_HOLD_LOCK_PATH").expect("T4S_HOLD_LOCK_PATH");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    file.try_lock().unwrap();
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "LOCKED").unwrap();
    stdout.flush().unwrap();
    // Hold the OS file lock until parent closes stdin.
    let mut buf = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut buf);
    drop(file);
}

struct LockHolder {
    child: std::process::Child,
    _stdout: BufReader<std::process::ChildStdout>,
}

impl LockHolder {
    fn spawn(lock_path: &Path) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "hold_lock_child", "--ignored", "--nocapture"])
            .env("T4S_HOLD_LOCK_PATH", lock_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).unwrap();
            assert!(n > 0, "lock holder child exited before acquiring lock");
            if line.trim() == "LOCKED" {
                break;
            }
        }
        Self {
            child,
            _stdout: reader,
        }
    }

    fn release(mut self) {
        drop(self.child.stdin.take());
        let mut drain = String::new();
        let _ = self._stdout.read_to_string(&mut drain);
        assert!(self.child.wait().unwrap().success(), "{drain}");
    }
}

#[test]
fn surviving_child_lock_blocks_recovery_until_release_then_explicit_retry_completes() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "tokens4snes-queue-retry-{}-{unique}",
        std::process::id()
    ));
    let dir = root.join("queue");
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();

    // Queue two jobs: job 1 (simulated interrupted) and job 2 (pending behind it).
    assert!(
        queue(&root, &dir, &["add", "--", "stats", "--input", "data"])
            .status
            .success()
    );
    assert!(
        queue(&root, &dir, &["add", "--", "stats", "--input", "data"])
            .status
            .success()
    );
    let ledger = dir.join("queue.tsv");
    let before = fs::read_to_string(&ledger).unwrap();
    // Simulate a killed coordinator whose worker left job 1 in `running` state
    // plus a torn trailing completion record.
    fs::write(&ledger, format!("{before}running\t1\tpid=99999\ndone\t1\t")).unwrap();

    // Spawn a real separate OS child process holding `worker.lock`.
    let child = LockHolder::spawn(&dir.join("worker.lock"));

    // While the surviving child holds `worker.lock`, neither `run` nor `retry` may proceed or mutate `queue.tsv`.
    let blocked_run = queue(&root, &dir, &["run"]);
    assert!(!blocked_run.status.success());
    let blocked_retry = queue(&root, &dir, &["retry", "1"]);
    assert!(!blocked_retry.status.success());
    assert!(fs::read_to_string(&ledger).unwrap().ends_with("done\t1\t"));

    // Release the surviving child cleanly and wait for OS lock release.
    child.release();

    // Holding `runner.lock` from another coordinator also blocks `run` and `retry`.
    let runner_child = LockHolder::spawn(&dir.join("runner.lock"));
    assert!(!queue(&root, &dir, &["run"]).status.success());
    assert!(!queue(&root, &dir, &["retry", "1"]).status.success());
    runner_child.release();

    // Now that both locks are free, explicit `retry 1` reconciles the abandoned
    // running job (trimming the torn tail, recording `interrupted`, then `retried`)
    // without running automatically.
    let retried = queue(&root, &dir, &["retry", "1"]);
    assert!(
        retried.status.success(),
        "{}",
        String::from_utf8_lossy(&retried.stderr)
    );
    assert!(String::from_utf8_lossy(&retried.stdout).contains("retried job 1"));
    // Retrying an already pending job is refused.
    assert!(!queue(&root, &dir, &["retry", "1"]).status.success());

    // Draining now executes retried job 1 first, then job 2, both cleanly to `done`.
    let drained = queue(&root, &dir, &["run"]);
    assert!(
        drained.status.success(),
        "{}",
        String::from_utf8_lossy(&drained.stderr)
    );
    assert!(String::from_utf8_lossy(&drained.stdout).contains("2 done, 0 failed, 0 interrupted"));
    let final_ledger = fs::read_to_string(&ledger).unwrap();
    let pos_int = final_ledger.find("interrupted\t1\t").unwrap();
    let pos_retry = final_ledger.find("retried\t1\t").unwrap();
    let pos_done1 = final_ledger.find("done\t1\t").unwrap();
    let pos_run2 = final_ledger.find("running\t2\t").unwrap();
    let pos_done2 = final_ledger.find("done\t2\t").unwrap();
    assert!(pos_int < pos_retry && pos_retry < pos_done1 && pos_done1 < pos_run2 && pos_run2 < pos_done2);
    // Retrying a completed job is refused.
    assert!(!queue(&root, &dir, &["retry", "1"]).status.success());

    // Train-specific retry guard: a surviving process holding `train.lock` in
    // `--run DIR` blocks `queue retry`, and `eval.pending` is surfaced cleanly.
    let train_run = root.join("run-dir");
    fs::create_dir_all(&train_run).unwrap();
    fs::write(train_run.join("eval.pending"), "pending").unwrap();
    let added_train = queue(
        &root,
        &dir,
        &["add", "--", "train", "--run", "run-dir", "--corpus", "data"],
    );
    assert!(added_train.status.success());
    let mut led = fs::read_to_string(&ledger).unwrap();
    led.push_str("running\t3\tpid=777\ninterrupted\t3\tworker exited\n");
    fs::write(&ledger, led).unwrap();

    let train_lock_child = LockHolder::spawn(&train_run.join("train.lock"));
    let blocked_train_retry = queue(&root, &dir, &["retry", "3"]);
    assert!(!blocked_train_retry.status.success());
    assert!(
        String::from_utf8_lossy(&blocked_train_retry.stderr).contains("run lock still held"),
        "{}",
        String::from_utf8_lossy(&blocked_train_retry.stderr)
    );
    train_lock_child.release();

    let ok_train_retry = queue(&root, &dir, &["retry", "3"]);
    assert!(
        ok_train_retry.status.success(),
        "{}",
        String::from_utf8_lossy(&ok_train_retry.stderr)
    );
    assert!(
        String::from_utf8_lossy(&ok_train_retry.stdout).contains("pending evaluation journal"),
        "{}",
        String::from_utf8_lossy(&ok_train_retry.stdout)
    );

    fs::remove_dir_all(root).unwrap();
}
