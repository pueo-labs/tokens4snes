use std::fs::{self, OpenOptions};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};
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
