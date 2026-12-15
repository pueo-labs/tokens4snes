//! Bounded concurrent task execution with per-check timing and ordered output.
use crate::scratch::Scratch;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(super) type TaskFn = Box<dyn Fn(&Path) -> Result<String, String> + Send + Sync>;

pub(super) struct CheckTask {
    pub name: String,
    pub weight: u32,
    pub run: TaskFn,
}

pub(super) struct TaskOutcome {
    pub name: String,
    pub elapsed: Duration,
    pub result: Result<String, String>,
}

pub(super) fn parse_jobs(args: &[String]) -> Result<usize, String> {
    if let Some(raw) = crate::flag_value(args, "--jobs") {
        let jobs: usize = raw
            .parse()
            .map_err(|_| format!("invalid --jobs value {raw:?}: expected integer 1..=32"))?;
        if !(1..=32).contains(&jobs) {
            return Err(format!("--jobs must be between 1 and 32, got {jobs}"));
        }
        return Ok(jobs);
    }
    if args.iter().any(|a| a == "--jobs") {
        return Err("--jobs requires an integer between 1 and 32".into());
    }
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    Ok(cpus.clamp(1, 4))
}

pub(super) fn run_cli(
    exe: &Path,
    repo: &Path,
    cwd: Option<&Path>,
    args: &[String],
) -> Result<String, String> {
    let mut cmd = Command::new(exe);
    cmd.current_dir(cwd.unwrap_or(repo));
    let mut argv = args.to_vec();
    let is_maker = argv
        .first()
        .map(|first| first == "game-maker")
        .unwrap_or(false)
        || argv
            .get(2)
            .map(|third| argv.first().map(String::as_str) == Some("--power-on") && third == "game-maker")
            .unwrap_or(false);
    if !is_maker && !argv.iter().any(|a| a == "--repo-root") {
        argv.push("--repo-root".into());
        argv.push(repo.display().to_string());
    }
    cmd.args(&argv);
    let output = cmd
        .output()
        .map_err(|e| format!("spawn {} {:?}: {e}", exe.display(), argv))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let mut detail = format!(
            "command failed ({}): {} {}",
            output.status,
            exe.display(),
            argv.join(" ")
        );
        if !stderr.is_empty() {
            detail.push_str("\nstderr:\n");
            detail.push_str(&stderr);
        }
        if !stdout.is_empty() {
            detail.push_str("\nstdout:\n");
            detail.push_str(&stdout);
        }
        return Err(detail);
    }
    Ok(stdout)
}

pub(super) fn run_tasks(stage: &str, tasks: Vec<CheckTask>, jobs: usize) -> Result<String, String> {
    let total_tasks = tasks.len();
    if total_tasks == 0 {
        return Ok(format!("ci {stage}: 0 checks passed in 0.00s (jobs={jobs})"));
    }
    let stage_start = Instant::now();
    let workers = jobs.clamp(1, total_tasks);
    let outcomes: Vec<Option<TaskOutcome>> = if workers == 1 {
        let mut out = Vec::with_capacity(total_tasks);
        let mut stop = false;
        for task in &tasks {
            if stop {
                out.push(None);
                continue;
            }
            let outcome = execute_one(task);
            if outcome.result.is_err() {
                stop = true;
            }
            out.push(Some(outcome));
        }
        out
    } else {
        // Schedule heavier checks first to avoid long straggler tails, while
        // storing and reporting outcomes in fixed original task order.
        let mut order: Vec<usize> = (0..total_tasks).collect();
        order.sort_by(|&a, &b| tasks[b].weight.cmp(&tasks[a].weight).then(a.cmp(&b)));
        let queue = Mutex::new(order.into_iter());
        let results: Vec<Mutex<Option<TaskOutcome>>> =
            (0..total_tasks).map(|_| Mutex::new(None)).collect();
        let failed = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        if failed.load(Ordering::Acquire) {
                            break;
                        }
                        let next = {
                            let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                            guard.next()
                        };
                        let Some(index) = next else {
                            break;
                        };
                        let outcome = execute_one(&tasks[index]);
                        if outcome.result.is_err() {
                            failed.store(true, Ordering::Release);
                        }
                        let mut slot = results[index].lock().unwrap_or_else(|e| e.into_inner());
                        *slot = Some(outcome);
                    }
                });
            }
        });
        results
            .into_iter()
            .map(|slot| slot.into_inner().unwrap_or_else(|e| e.into_inner()))
            .collect()
    };

    let stage_elapsed = stage_start.elapsed();
    format_summary(stage, workers, stage_elapsed, outcomes)
}

fn execute_one(task: &CheckTask) -> TaskOutcome {
    let start = Instant::now();
    let result = match Scratch::new("ci-task") {
        Ok(scratch) => (task.run)(scratch.path()),
        Err(err) => Err(err),
    };
    TaskOutcome {
        name: task.name.clone(),
        elapsed: start.elapsed(),
        result,
    }
}

fn format_summary(
    stage: &str,
    jobs: usize,
    stage_elapsed: Duration,
    outcomes: Vec<Option<TaskOutcome>>,
) -> Result<String, String> {
    let total = outcomes.len();
    let mut failures = Vec::new();
    let mut completed = Vec::new();
    let mut sum = Duration::ZERO;
    for outcome in outcomes.into_iter().flatten() {
        sum += outcome.elapsed;
        if let Err(err) = &outcome.result {
            failures.push((outcome.name.clone(), outcome.elapsed, err.clone()));
        }
        completed.push(outcome);
    }

    if !failures.is_empty() {
        let mut msg = format!(
            "ci {stage}: {} of {total} checks failed after {:.2}s (jobs={jobs}, completed={})\n",
            failures.len(),
            stage_elapsed.as_secs_f64(),
            completed.len()
        );
        for (name, elapsed, err) in &failures {
            msg.push_str(&format!(
                "\n--- FAIL [{:.2}s] {name} ---\n{err}\n",
                elapsed.as_secs_f64()
            ));
        }
        return Err(msg.trim_end().to_string());
    }

    let mut lines = Vec::with_capacity(completed.len() + 8);
    lines.push(format!(
        "ci {stage}: {total} checks passed in {:.2}s (jobs={jobs}, cpu-sum={:.2}s)",
        stage_elapsed.as_secs_f64(),
        sum.as_secs_f64()
    ));
    for item in &completed {
        lines.push(format!(
            "  [{:6.2}s] {}",
            item.elapsed.as_secs_f64(),
            item.name
        ));
    }
    let mut slowest: Vec<&TaskOutcome> = completed.iter().collect();
    slowest.sort_by(|a, b| b.elapsed.cmp(&a.elapsed).then(a.name.cmp(&b.name)));
    let top = slowest.len().min(5);
    if top > 0 {
        lines.push(format!("slowest {top} checks in {stage}:"));
        for item in &slowest[..top] {
            lines.push(format!(
                "  [{:6.2}s] {}",
                item.elapsed.as_secs_f64(),
                item.name
            ));
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn parse_jobs_validates_bounds() {
        let args = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_jobs(&args(&["ci", "snes9x", "--jobs", "1"])).unwrap(), 1);
        assert_eq!(parse_jobs(&args(&["ci", "snes9x", "--jobs", "4"])).unwrap(), 4);
        assert!(parse_jobs(&args(&["ci", "snes9x", "--jobs", "0"])).is_err());
        assert!(parse_jobs(&args(&["ci", "snes9x", "--jobs", "33"])).is_err());
        assert!(parse_jobs(&args(&["ci", "snes9x", "--jobs", "abc"])).is_err());
        assert!(parse_jobs(&args(&["ci", "snes9x", "--jobs"])).is_err());
    }

    #[test]
    fn concurrent_runner_preserves_fixed_output_order_and_isolated_dirs() {
        let seen = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let mut tasks = Vec::new();
        for (i, (name, weight, sleep_ms)) in [
            ("first", 10, 40),
            ("second", 90, 5),
            ("third", 50, 20),
            ("fourth", 20, 10),
        ]
        .into_iter()
        .enumerate()
        {
            let seen = Arc::clone(&seen);
            tasks.push(CheckTask {
                name: name.into(),
                weight,
                run: Box::new(move |dir| {
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                    let marker = dir.join(format!("task-{i}.txt"));
                    std::fs::write(&marker, name).map_err(|e| e.to_string())?;
                    seen.lock().unwrap().push(dir.to_path_buf());
                    Ok(name.into())
                }),
            });
        }
        let report = run_tasks("unit", tasks, 4).unwrap();
        let pos = |name: &str| report.find(&format!("] {name}")).unwrap();
        assert!(pos("first") < pos("second"));
        assert!(pos("second") < pos("third"));
        assert!(pos("third") < pos("fourth"));
        let dirs = seen.lock().unwrap();
        assert_eq!(dirs.len(), 4);
        for i in 0..dirs.len() {
            for j in (i + 1)..dirs.len() {
                assert_ne!(dirs[i], dirs[j], "tasks must get distinct scratch dirs");
            }
        }
    }

    #[test]
    fn failure_stops_unstarted_tasks_and_names_the_failing_check() {
        let ran = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for i in 0..6 {
            let ran = Arc::clone(&ran);
            tasks.push(CheckTask {
                name: format!("step-{i}"),
                weight: 100 - i as u32,
                run: Box::new(move |_| {
                    ran.fetch_add(1, Ordering::SeqCst);
                    if i == 0 {
                        return Err("planted check failure".into());
                    }
                    Ok("ok".into())
                }),
            });
        }
        let err = run_tasks("unit-fail", tasks, 1).unwrap_err();
        assert!(err.contains("step-0"), "{err}");
        assert!(err.contains("planted check failure"), "{err}");
        assert_eq!(ran.load(Ordering::SeqCst), 1);
    }
}
