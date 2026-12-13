use std::fs::{self, OpenOptions};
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
