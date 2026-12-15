//! Budget-aware ASHA (successive halving) hyperparameter sweep driver (#129).
//!
//! Promotes the top `ceil(n / eta)` survivors at each rung using ONLY `dev`
//! loss (`dev_bpb` or `dev_reply_bpb`), never touching sealed test sets.
//! Supports three execution lanes:
//! - Direct packed execution (`--packed`): trains all active trials of a rung
//!   together along the leading model axis `M` (`packed::run_packed_with_vocab`).
//! - Queued execution (`--queue DIR`): routes every rung job through the local
//!   FIFO queue (#124) so one heavy job runs at a time.
//! - Direct serial execution (default): runs each active trial via `train`.

use crate::ckpt::Shape;
use crate::fit::{self, Arch, Board, FitSpec, StorageFormat};
use crate::flag;
use crate::packed::{self, MemberSpec, PackedRunConfig};
use crate::queue;
use crate::train::{self, SamplerKind, Schedule};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Computes the deterministic ASHA rung step schedule:
/// `min_steps`, `min_steps * eta`, ..., capped at `max_steps`.
pub fn rung_schedule(min_steps: usize, max_steps: usize, eta: usize) -> Result<Vec<usize>, String> {
    if min_steps == 0 || max_steps == 0 {
        return Err("min_steps and max_steps must be at least 1".into());
    }
    if min_steps > max_steps {
        return Err(format!("min_steps ({min_steps}) cannot exceed max_steps ({max_steps})"));
    }
    if eta < 2 {
        return Err(format!("eta ({eta}) must be at least 2"));
    }
    let mut rungs = Vec::new();
    let mut cur = min_steps;
    loop {
        rungs.push(cur);
        if cur >= max_steps {
            break;
        }
        cur = cur.saturating_mul(eta).min(max_steps);
    }
    Ok(rungs)
}

/// Number of trials promoted from `active` candidates with reduction factor `eta`.
pub fn survivor_count(active: usize, eta: usize) -> usize {
    if active <= 1 {
        return active;
    }
    active.div_ceil(eta).max(1)
}

/// Power-law learning-rate extrapolation across widths (or horizons):
/// fits `lr(x) = lr_a * (x / x_a)^alpha` through two tuned points and predicts `lr(target)`.
pub fn extrapolate_lr(x_a: f64, lr_a: f64, x_b: f64, lr_b: f64, target: f64) -> Result<f64, String> {
    if !(x_a > 0.0 && x_b > 0.0 && target > 0.0 && lr_a > 0.0 && lr_b > 0.0) {
        return Err("extrapolate_lr requires strictly positive coordinates and learning rates".into());
    }
    if (x_a - x_b).abs() < 1e-12 {
        return Err("extrapolate_lr requires two distinct widths/horizons".into());
    }
    let alpha = (lr_b / lr_a).ln() / (x_b / x_a).ln();
    let predicted = lr_a * (target / x_a).powf(alpha);
    if !predicted.is_finite() || predicted <= 0.0 {
        return Err("extrapolated learning rate is nonfinite".into());
    }
    Ok(predicted)
}

#[derive(Clone, Debug)]
pub struct Trial {
    pub id: usize,
    pub run_dir: PathBuf,
    pub seed: u64,
    pub lr: f64,
    pub wd: f64,
    pub active: bool,
    pub last_step: usize,
    pub last_dev_score: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct SweepConfig {
    pub dir: PathBuf,
    pub corpus: PathBuf,
    pub shape: Shape,
    pub init: String,
    pub parent: Option<PathBuf>,
    pub lrs: Vec<f64>,
    pub seeds: Vec<u64>,
    pub wds: Vec<f64>,
    pub min_steps: usize,
    pub max_steps: usize,
    pub eta: usize,
    pub batch: usize,
    pub seq: usize,
    pub eval_docs: usize,
    pub replies: bool,
    pub sampler: SamplerKind,
    pub schedule: Schedule,
    pub readback_every: usize,
    pub loader_memory: bool,
    pub backend: String,
    pub packed: bool,
    pub queue_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct SweepOutcome {
    #[cfg_attr(not(test), allow(dead_code))]
    pub rungs: Vec<usize>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub winner_id: usize,
    pub report: String,
}

fn reject_sealed_corpus(corpus: &Path) -> Result<(), String> {
    let norm = corpus.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    if norm.contains("/sealed") || norm.ends_with("sealed") || norm.contains("test/sealed") {
        return Err(format!(
            "refused --corpus {}: sweep decisions may never use sealed sets",
            corpus.display()
        ));
    }
    Ok(())
}

/// Reads the last `dev_bpb` (or `dev_reply_bpb` when `replies` is true) from `log.tsv`.
fn read_last_dev_score(run_dir: &Path, replies: bool) -> Result<(usize, f64), String> {
    let path = run_dir.join("log.tsv");
    let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().ok_or_else(|| format!("{}: empty log.tsv", path.display()))?;
    let cols: Vec<&str> = header.split('\t').collect();
    let target_col = if replies { "dev_reply_bpb" } else { "dev_bpb" };
    let col_idx = cols
        .iter()
        .position(|&c| c == target_col)
        .ok_or_else(|| format!("{}: missing {target_col} column", path.display()))?;
    let last = lines
        .rfind(|l| !l.trim().is_empty())
        .ok_or_else(|| format!("{}: no evaluation rows in log.tsv", path.display()))?;
    let fields: Vec<&str> = last.split('\t').collect();
    let step: usize = fields
        .first()
        .ok_or("missing step column")?
        .parse()
        .map_err(|_| "invalid step in log.tsv")?;
    let score: f64 = fields
        .get(col_idx)
        .ok_or("missing score column")?
        .parse()
        .map_err(|_| format!("invalid {target_col} in log.tsv"))?;
    if !score.is_finite() {
        return Err(format!("{}: nonfinite {target_col}", path.display()));
    }
    Ok((step, score))
}

fn build_train_args(cfg: &SweepConfig, trial: &Trial, pause_after: Option<usize>, eval_every: usize) -> Vec<String> {
    let mut args = vec![
        "train".into(),
        "--corpus".into(),
        cfg.corpus.to_string_lossy().into_owned(),
        "--run".into(),
        trial.run_dir.to_string_lossy().into_owned(),
        "--init".into(),
        cfg.init.clone(),
        "--seed".into(),
        trial.seed.to_string(),
        "--lr".into(),
        trial.lr.to_string(),
        "--wd".into(),
        trial.wd.to_string(),
        "--steps".into(),
        cfg.max_steps.to_string(),
        "--batch".into(),
        cfg.batch.to_string(),
        "--seq".into(),
        cfg.seq.to_string(),
        "--eval-every".into(),
        eval_every.to_string(),
        "--eval-docs".into(),
        cfg.eval_docs.to_string(),
        "--readback-every".into(),
        cfg.readback_every.to_string(),
        "--backend".into(),
        cfg.backend.clone(),
    ];
    if cfg.init == "scratch" {
        args.extend([
            "--shape".into(),
            format!(
                "{},{},{},{},{}",
                cfg.shape.dim, cfg.shape.hidden, cfg.shape.layers, cfg.shape.heads, cfg.shape.kv_heads
            ),
            "--context".into(),
            cfg.shape.context.to_string(),
        ]);
    } else if let Some(ref p) = cfg.parent {
        args.extend(["--parent".into(), p.to_string_lossy().into_owned()]);
    }
    if let Some(p) = pause_after {
        args.extend(["--pause-after".into(), p.to_string()]);
    }
    if cfg.replies {
        args.extend(["--loss-on".into(), "replies".into()]);
    }
    if cfg.sampler == SamplerKind::Feistel {
        args.extend(["--sampler".into(), "feistel".into()]);
    }
    if let Schedule::Wsd { decay_frac, decay_beta2 } = cfg.schedule {
        args.extend([
            "--schedule".into(),
            "wsd".into(),
            "--decay-frac".into(),
            decay_frac.to_string(),
            "--decay-beta2".into(),
            decay_beta2.to_string(),
        ]);
    }
    if cfg.loader_memory {
        args.extend(["--corpus-loader".into(), "memory".into()]);
    }
    args
}

/// Executes an ASHA sweep over the cartesian grid of `(lr, wd, seed)`, using
/// `vocab` for offline testing or the pinned tokenizer when called via CLI.
pub fn run_sweep_with_vocab(cfg: &SweepConfig, vocab: &[Vec<u8>]) -> Result<SweepOutcome, String> {
    reject_sealed_corpus(&cfg.corpus)?;
    let rungs = rung_schedule(cfg.min_steps, cfg.max_steps, cfg.eta)?;
    if cfg.lrs.is_empty() || cfg.seeds.is_empty() || cfg.wds.is_empty() {
        return Err("sweep requires at least one lr, seed, and wd".into());
    }
    fs::create_dir_all(&cfg.dir).map_err(|e| format!("create {}: {e}", cfg.dir.display()))?;

    let mut trials = Vec::new();
    let mut next_id = 1usize;
    for &lr in &cfg.lrs {
        for &wd in &cfg.wds {
            for &seed in &cfg.seeds {
                trials.push(Trial {
                    id: next_id,
                    run_dir: cfg.dir.join(format!("trial-{next_id:03}")),
                    seed,
                    lr,
                    wd,
                    active: true,
                    last_step: 0,
                    last_dev_score: None,
                });
                next_id += 1;
            }
        }
    }

    // Choose eval_every = min_steps so every rung boundary lands on an evaluation step
    // (when rungs are multiples of min_steps, or max_steps on the final rung).
    let eval_every = cfg.min_steps;
    let mut ledger = String::from("rung\tsteps\ttrial\tlr\twd\tseed\tdev_score\tstatus\telapsed_s\n");
    let start_all = Instant::now();

    for (rung_idx, &rung_steps) in rungs.iter().enumerate() {
        let is_final = rung_idx + 1 == rungs.len();
        let pause = if is_final { None } else { Some(rung_steps) };
        let active_indices: Vec<usize> = trials
            .iter()
            .enumerate()
            .filter(|(_, t)| t.active)
            .map(|(i, _)| i)
            .collect();
        if active_indices.is_empty() {
            break;
        }
        let rung_clock = Instant::now();

        if let Some(ref queue_dir) = cfg.queue_dir {
            let qdir = queue_dir.to_string_lossy().into_owned();
            if cfg.packed && active_indices.len() > 1 {
                let runs_csv = active_indices
                    .iter()
                    .map(|&i| trials[i].run_dir.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(",");
                let lrs_csv = active_indices
                    .iter()
                    .map(|&i| trials[i].lr.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let wds_csv = active_indices
                    .iter()
                    .map(|&i| trials[i].wd.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let seeds_csv = active_indices
                    .iter()
                    .map(|&i| trials[i].seed.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let mut q_args = vec![
                    "--dir".into(),
                    qdir.clone(),
                    "add".into(),
                    "--".into(),
                    "packed-train".into(),
                    "--corpus".into(),
                    cfg.corpus.to_string_lossy().into_owned(),
                    "--runs".into(),
                    runs_csv,
                    "--lrs".into(),
                    lrs_csv,
                    "--wds".into(),
                    wds_csv,
                    "--seeds".into(),
                    seeds_csv,
                    "--init".into(),
                    cfg.init.clone(),
                    "--shape".into(),
                    format!(
                        "{},{},{},{},{}",
                        cfg.shape.dim, cfg.shape.hidden, cfg.shape.layers, cfg.shape.heads, cfg.shape.kv_heads
                    ),
                    "--context".into(),
                    cfg.shape.context.to_string(),
                    "--steps".into(),
                    cfg.max_steps.to_string(),
                    "--batch".into(),
                    cfg.batch.to_string(),
                    "--seq".into(),
                    cfg.seq.to_string(),
                    "--eval-every".into(),
                    eval_every.to_string(),
                    "--eval-docs".into(),
                    cfg.eval_docs.to_string(),
                    "--readback-every".into(),
                    cfg.readback_every.to_string(),
                    "--backend".into(),
                    cfg.backend.clone(),
                ];
                if let Some(p) = pause {
                    q_args.extend(["--pause-after".into(), p.to_string()]);
                }
                if cfg.replies {
                    q_args.extend(["--loss-on".into(), "replies".into()]);
                }
                queue::run(&q_args)?;
            } else {
                for &ti in &active_indices {
                    let mut q_args = vec!["--dir".into(), qdir.clone(), "add".into(), "--".into()];
                    q_args.extend(build_train_args(cfg, &trials[ti], pause, eval_every));
                    queue::run(&q_args)?;
                }
            }
            queue::run(&["--dir".into(), qdir, "run".into()])?;
        } else if cfg.packed && active_indices.len() > 1 {
            let packed_cfg = PackedRunConfig {
                corpus: cfg.corpus.clone(),
                shape: cfg.shape,
                init: cfg.init.clone(),
                parent: cfg.parent.clone(),
                steps: cfg.max_steps,
                pause_after: pause,
                batch: cfg.batch,
                seq: cfg.seq,
                eval_every,
                eval_docs: cfg.eval_docs,
                replies: cfg.replies,
                sampler: cfg.sampler,
                schedule: cfg.schedule,
                readback_every: cfg.readback_every,
                loader_memory: cfg.loader_memory,
                backend: cfg.backend.clone(),
            };
            let specs: Vec<MemberSpec> = active_indices
                .iter()
                .map(|&i| MemberSpec {
                    run_dir: trials[i].run_dir.clone(),
                    seed: trials[i].seed,
                    lr: trials[i].lr,
                    wd: trials[i].wd,
                })
                .collect();
            packed::run_packed_with_vocab(&packed_cfg, &specs, vocab)?;
        } else {
            for &ti in &active_indices {
                let args = build_train_args(cfg, &trials[ti], pause, eval_every);
                train::train_with_vocab_pub(&args, vocab)?;
            }
        }

        let rung_secs = rung_clock.elapsed().as_secs_f64();
        let mut ranked: Vec<(usize, f64)> = Vec::with_capacity(active_indices.len());
        for &ti in &active_indices {
            let (step, score) = read_last_dev_score(&trials[ti].run_dir, cfg.replies)?;
            trials[ti].last_step = step;
            trials[ti].last_dev_score = Some(score);
            ranked.push((ti, score));
        }
        // Lower dev bpb is better; tie-break deterministically by trial ID.
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| trials[a.0].id.cmp(&trials[b.0].id)));

        let keep = if is_final {
            1
        } else {
            survivor_count(ranked.len(), cfg.eta)
        };
        for (rank, &(ti, score)) in ranked.iter().enumerate() {
            let status = if is_final {
                if rank == 0 { "winner" } else { "finished" }
            } else if rank < keep {
                "promoted"
            } else {
                trials[ti].active = false;
                "pruned"
            };
            writeln!(
                ledger,
                "{}\t{rung_steps}\t{}\t{:e}\t{}\t{}\t{score:.6}\t{status}\t{rung_secs:.2}",
                rung_idx + 1,
                trials[ti].id,
                trials[ti].lr,
                trials[ti].wd,
                trials[ti].seed
            )
            .unwrap();
        }
    }

    fs::write(cfg.dir.join("sweep.tsv"), &ledger)
        .map_err(|e| format!("write sweep.tsv: {e}"))?;

    // Pick winner among trials that reached the highest step, lowest dev score.
    let max_reached = trials.iter().map(|t| t.last_step).max().unwrap_or(0);
    let winner = trials
        .iter()
        .filter(|t| t.last_step == max_reached && t.last_dev_score.is_some())
        .min_by(|a, b| {
            a.last_dev_score
                .unwrap()
                .total_cmp(&b.last_dev_score.unwrap())
                .then_with(|| a.id.cmp(&b.id))
        })
        .ok_or("sweep produced no scored trials")?;

    let elapsed_all = start_all.elapsed().as_secs_f64();
    let mode = if cfg.packed { "packed" } else { "serial" };
    let report = format!(
        "sweep complete ({} trials, rungs {:?}, eta={}, mode={mode}, {:.2}s host training time)\n\
         winner: trial-{:03} (lr={:e}, wd={}, seed={}, step={}, dev_bpb={:.6})\n\
         ledger: {}",
        trials.len(),
        rungs,
        cfg.eta,
        elapsed_all,
        winner.id,
        winner.lr,
        winner.wd,
        winner.seed,
        winner.last_step,
        winner.last_dev_score.unwrap(),
        cfg.dir.join("sweep.tsv").display()
    );
    let winner_id = winner.id;
    Ok(SweepOutcome {
        rungs,
        winner_id,
        report,
    })
}

fn parse_csv_f64(raw: &str, name: &str) -> Result<Vec<f64>, String> {
    raw.split(',')
        .map(|s| s.trim().parse::<f64>().map_err(|_| format!("invalid {name} entry {s:?}")))
        .collect()
}

fn parse_csv_u64(raw: &str, name: &str) -> Result<Vec<u64>, String> {
    raw.split(',')
        .map(|s| s.trim().parse::<u64>().map_err(|_| format!("invalid {name} entry {s:?}")))
        .collect()
}

/// CLI verb:
/// `sweep --dir PATH --corpus DIR [--shape D,H,L,QH,KVH] [--context N]
/// [--lrs 3e-4,1e-3,3e-3] [--seeds 1] [--wds 0.01] [--min-steps N] [--max-steps N]
/// [--eta 3] [--batch N] [--seq N] [--eval-docs N] [--loss-on all|replies]
/// [--sampler legacy|feistel] [--schedule cosine|wsd] [--packed] [--queue DIR]
/// [--check-budget --board lorom-512k|hirom-4m|exhirom-6m --format int8|t3|t4|t5|q2 --arch transformer|recurrent]`
pub fn run(args: &[String]) -> Result<String, String> {
    if let Some(spec) = flag(args, "--extrapolate-lr") {
        let vals = parse_csv_f64(&spec, "--extrapolate-lr")?;
        let [x_a, lr_a, x_b, lr_b, target] = vals[..] else {
            return Err("expected --extrapolate-lr X1,LR1,X2,LR2,TARGET".into());
        };
        let pred = extrapolate_lr(x_a, lr_a, x_b, lr_b, target)?;
        return Ok(format!(
            "extrapolated lr at {target}: {pred:.6e} (from ({x_a}, {lr_a:.6e}) and ({x_b}, {lr_b:.6e}))"
        ));
    }
    let dir = PathBuf::from(flag(args, "--dir").ok_or("missing --dir PATH")?);
    let corpus = PathBuf::from(flag(args, "--corpus").ok_or("missing --corpus DIR")?);
    let context: usize = flag(args, "--context")
        .map(|v| v.parse().map_err(|_| "invalid --context"))
        .transpose()?
        .unwrap_or(512);
    let shape = match flag(args, "--shape") {
        Some(raw) => Shape::parse(&raw, context)?,
        None => Shape::STOCK,
    };

    if args.iter().any(|a| a == "--check-budget") {
        let board = Board::parse(&flag(args, "--board").unwrap_or_else(|| "hirom-4m".into()))?;
        let format = StorageFormat::parse(&flag(args, "--format").unwrap_or_else(|| "t3".into()))?;
        let arch = Arch::parse(&flag(args, "--arch").unwrap_or_else(|| "transformer".into()))?;
        let positions: usize = flag(args, "--positions")
            .map(|v| v.parse().map_err(|_| "invalid --positions"))
            .transpose()?
            .unwrap_or(256);
        let fit_report = fit::check_fit(&FitSpec {
            shape,
            board,
            format,
            arch,
            positions,
            ngram_rom_bytes: 0,
            untied_head: false,
            experts: 1,
        });
        if !fit_report.feasible {
            return Err(format!(
                "sweep rejected infeasible shape {} for {} {} {}:\n  - {}",
                shape.label(),
                board.name(),
                format.name(),
                arch.name(),
                fit_report.violations.join("\n  - ")
            ));
        }
    }

    let lrs = match flag(args, "--lrs") {
        Some(raw) => parse_csv_f64(&raw, "--lrs")?,
        None => vec![3e-4, 1e-3, 3e-3],
    };
    let seeds = match flag(args, "--seeds") {
        Some(raw) => parse_csv_u64(&raw, "--seeds")?,
        None => vec![1],
    };
    let wds = match flag(args, "--wds") {
        Some(raw) => parse_csv_f64(&raw, "--wds")?,
        None => vec![0.01],
    };
    let min_steps: usize = flag(args, "--min-steps")
        .map(|v| v.parse().map_err(|_| "invalid --min-steps"))
        .transpose()?
        .unwrap_or(50);
    let max_steps: usize = flag(args, "--max-steps")
        .map(|v| v.parse().map_err(|_| "invalid --max-steps"))
        .transpose()?
        .unwrap_or(450);
    let eta: usize = flag(args, "--eta")
        .map(|v| v.parse().map_err(|_| "invalid --eta"))
        .transpose()?
        .unwrap_or(3);
    let batch: usize = flag(args, "--batch")
        .map(|v| v.parse().map_err(|_| "invalid --batch"))
        .transpose()?
        .unwrap_or(16);
    let seq: usize = flag(args, "--seq")
        .map(|v| v.parse().map_err(|_| "invalid --seq"))
        .transpose()?
        .unwrap_or(64);
    let eval_docs: usize = flag(args, "--eval-docs")
        .map(|v| v.parse().map_err(|_| "invalid --eval-docs"))
        .transpose()?
        .unwrap_or(200);
    let readback_every: usize = flag(args, "--readback-every")
        .map(|v| v.parse().map_err(|_| "invalid --readback-every"))
        .transpose()?
        .unwrap_or(1);
    let init = flag(args, "--init").unwrap_or_else(|| "scratch".into());
    let replies = match flag(args, "--loss-on").as_deref() {
        None | Some("all") => false,
        Some("replies") => true,
        Some(o) => return Err(format!("--loss-on {o}: expected all or replies")),
    };
    let sampler = match flag(args, "--sampler").as_deref() {
        None | Some("legacy") => SamplerKind::Legacy,
        Some("feistel") => SamplerKind::Feistel,
        Some(o) => return Err(format!("--sampler {o}: expected legacy or feistel")),
    };
    let schedule = match flag(args, "--schedule").as_deref() {
        None | Some("cosine") => Schedule::Cosine,
        Some("wsd") => Schedule::Wsd {
            decay_frac: flag(args, "--decay-frac")
                .map(|v| v.parse().map_err(|_| "invalid --decay-frac"))
                .transpose()?
                .unwrap_or(0.2),
            decay_beta2: flag(args, "--decay-beta2")
                .map(|v| v.parse().map_err(|_| "invalid --decay-beta2"))
                .transpose()?
                .unwrap_or(0.99),
        },
        Some(o) => return Err(format!("--schedule {o}: expected cosine or wsd")),
    };
    let loader_memory = match flag(args, "--corpus-loader").as_deref() {
        None | Some("mmap") => false,
        Some("memory") => true,
        Some(o) => return Err(format!("--corpus-loader {o}: expected mmap or memory")),
    };
    let backend = flag(args, "--backend").unwrap_or_else(|| crate::default_backend().into());

    let cfg = SweepConfig {
        dir,
        corpus,
        shape,
        init,
        parent: flag(args, "--parent").map(PathBuf::from),
        lrs,
        seeds,
        wds,
        min_steps,
        max_steps,
        eta,
        batch,
        seq,
        eval_docs,
        replies,
        sampler,
        schedule,
        readback_every,
        loader_memory,
        backend,
        packed: args.iter().any(|a| a == "--packed"),
        queue_dir: flag(args, "--queue").map(PathBuf::from),
    };
    let vocab = crate::corpus::tokenizer(args)?.vocab;
    let outcome = run_sweep_with_vocab(&cfg, &vocab)?;
    Ok(outcome.report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-sweep-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rung_schedule_survivors_and_lr_extrapolation() {
        assert_eq!(rung_schedule(10, 90, 3).unwrap(), vec![10, 30, 90]);
        assert_eq!(rung_schedule(10, 50, 3).unwrap(), vec![10, 30, 50]);
        assert_eq!(survivor_count(9, 3), 3);
        assert_eq!(survivor_count(3, 3), 1);
        assert_eq!(survivor_count(4, 2), 2);
        // 1/width scaling: lr(64)=4e-3, lr(128)=2e-3 -> lr(256)=1e-3.
        let pred = extrapolate_lr(64.0, 4e-3, 128.0, 2e-3, 256.0).unwrap();
        assert!((pred - 1e-3).abs() < 1e-9, "got {pred}");
    }

    #[test]
    fn sealed_corpus_is_refused() {
        let err = reject_sealed_corpus(Path::new("test/sealed/harbor")).unwrap_err();
        assert!(err.contains("sealed"), "{err}");
    }

    #[test]
    fn asha_packed_sweep_agrees_with_full_horizon_ranking() {
        let root = temp_dir("asha");
        let corpus = root.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        let tok = crate::assist::tests::synthetic();
        crate::train::tests::write_tiny_corpus(&corpus, &tok);

        let shape = Shape::parse("16,32,2,4,2", 64).unwrap();
        // Distinct learning rates where 1e-2 clearly beats smaller LRs across all rungs.
        let lrs = vec![1e-5, 1e-4, 1e-3, 1e-2];

        let cfg = SweepConfig {
            dir: root.join("asha-run"),
            corpus: corpus.clone(),
            shape,
            init: "scratch".into(),
            parent: None,
            lrs: lrs.clone(),
            seeds: vec![7],
            wds: vec![0.01],
            min_steps: 2,
            max_steps: 8,
            eta: 2,
            batch: 2,
            seq: 24,
            eval_docs: 10,
            replies: false,
            sampler: SamplerKind::Legacy,
            schedule: Schedule::Cosine,
            readback_every: 1,
            loader_memory: false,
            backend: "cpu".into(),
            packed: true,
            queue_dir: None,
        };
        let asha = run_sweep_with_vocab(&cfg, &tok.vocab).unwrap();
        assert_eq!(asha.rungs, vec![2, 4, 8]);
        assert!(cfg.dir.join("sweep.tsv").is_file());

        // Compare against running every config for the full 8 steps without pruning.
        let mut full_scores = Vec::new();
        for (i, &lr) in lrs.iter().enumerate() {
            let full_dir = root.join(format!("full-{i}"));
            let args = vec![
                "train".into(),
                "--corpus".into(),
                corpus.to_string_lossy().into_owned(),
                "--run".into(),
                full_dir.to_string_lossy().into_owned(),
                "--init".into(),
                "scratch".into(),
                "--shape".into(),
                "16,32,2,4,2".into(),
                "--context".into(),
                "64".into(),
                "--seed".into(),
                "7".into(),
                "--lr".into(),
                lr.to_string(),
                "--wd".into(),
                "0.01".into(),
                "--steps".into(),
                "8".into(),
                "--batch".into(),
                "2".into(),
                "--seq".into(),
                "24".into(),
                "--eval-every".into(),
                "8".into(),
                "--eval-docs".into(),
                "10".into(),
                "--backend".into(),
                "cpu".into(),
            ];
            train::train_with_vocab_pub(&args, &tok.vocab).unwrap();
            let (_, score) = read_last_dev_score(&full_dir, false).unwrap();
            full_scores.push((i + 1, score));
        }
        full_scores.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(
            asha.winner_id, full_scores[0].0,
            "ASHA winner (trial {}) must agree with full-horizon winner (trial {}): full={full_scores:?}",
            asha.winner_id, full_scores[0].0
        );

        let _ = fs::remove_dir_all(&root);
    }
}
