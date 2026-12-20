//! E5 paired smoke test. Fork an SGD trunk instead of continuing from a
//! cooled checkpoint. The scorer uses integer matrix products and float state.
use super::{
    Device, LookupMode, PackMode, RecallMode, RecurrentConfig, RoutingMode, TOY_STUDY_NOTE,
    default_backend, device, eval_integer_sequence, flag, make_name_binding_stream, paired_init,
    seq_loss, train_segment,
};
use crate::judge_eval::paired_bootstrap_ci;
use crate::train::{Schedule, schedule_lr_beta2};
use std::fmt::Write as _;

const VOCAB: usize = 24;
const RATE: f64 = 0.08;
const SCHEDULE: Schedule = Schedule::Wsd {
    decay_frac: 0.2,
    decay_beta2: 0.95,
};

fn endpoints(args: &[String]) -> Result<[usize; 3], String> {
    if args.iter().any(|a| a == "--steps")
        || args.iter().filter(|a| *a == "--cooldowns").count() != 1
    {
        return Err("use --cooldowns early,middle,late once, without --steps".into());
    }
    let values = flag(args, "--cooldowns").ok_or("expected --cooldowns early,middle,late")?;
    let parsed = values
        .split(',')
        .map(str::parse::<usize>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid cooldown endpoint")?;
    let [a, b, c] = parsed.as_slice() else {
        return Err("expected three cooldown endpoints".into());
    };
    if *a < 5 || a >= b || b >= c || !parsed.iter().all(|n| n.is_multiple_of(5)) {
        return Err("cooldown endpoints must be increasing positive multiples of 5".into());
    }
    // The first fork must reach the stable segment of the longest trunk.
    if *a / 5 * 4 < c.div_ceil(20) {
        return Err("first fork precedes the end of warmup".into());
    }
    Ok([*a, *b, *c])
}

fn config(lookup: LookupMode) -> RecurrentConfig {
    RecurrentConfig {
        vocab: VOCAB,
        dim: 12,
        hidden: 18,
        layers: 2,
        experts: 1,
        canon_taps: 0,
        recall: RecallMode::None,
        lookup,
        routing: RoutingMode::Dense,
        pack: PackMode::T3,
    }
}

fn trunk_lr(total: usize, step: usize) -> f64 {
    schedule_lr_beta2(SCHEDULE, RATE, total, step, false).0
}

fn cooled_lr(start: usize, end: usize, step: usize) -> f64 {
    schedule_lr_beta2(SCHEDULE, RATE, end - start, step - start, true).0
}

fn branches(
    cfg: &RecurrentConfig,
    seed: u64,
    train: &[Vec<usize>],
    ends: [usize; 3],
    dev: &Device,
) -> Result<Vec<Vec<Vec<f32>>>, String> {
    let mut trunk = paired_init(cfg, seed);
    let mut offset = 0;
    let mut out = Vec::new();
    for end in ends {
        let fork = end / 5 * 4;
        (trunk, _) = train_segment(
            cfg,
            trunk,
            train,
            offset..fork,
            |step| trunk_lr(ends[2], step),
            dev,
            seq_loss,
        )?;
        offset = fork;
        let (cooled, _) = train_segment(
            cfg,
            trunk.clone(),
            train,
            fork..end,
            |step| cooled_lr(fork, end, step),
            dev,
            seq_loss,
        )?;
        out.push(cooled);
    }
    Ok(out)
}

fn ratio(middle: (f64, f64, f64), late: f64) -> String {
    if middle.1 <= 0.0 && middle.2 >= 0.0 {
        "undefined (middle interval includes zero)".into()
    } else {
        format!("{:.4}", late / middle.0)
    }
}

pub(super) fn run(args: &[String]) -> Result<String, String> {
    let ends = endpoints(args)?;
    let backend = flag(args, "--backend").unwrap_or_else(|| default_backend().into());
    let dev = device(&backend)?;
    let train = make_name_binding_stream(1320, 12, VOCAB);
    let held = make_name_binding_stream(1322, 24, VOCAB);
    if held.iter().any(|seq| train.contains(seq)) {
        return Err("E5 cooldown train/dev overlap".into());
    }
    let baseline = config(LookupMode::None);
    let tables = config(LookupMode::HashedNgram);
    let mut out = format!(
        "rom-capacity-study (#132 E5, toy synthetic study, backend={backend})\n{TOY_STUDY_NOTE}. SGD, shared warmup, 20% linear cooldown. Packed projections with float state, no native parity.\nEstimated parameter payload={} / {} bytes (no tables / n-grams). {} independent dev streams, paired bootstrap over streams, 2000 draws.\n",
        baseline.estimated_rom_bytes(),
        tables.estimated_rom_bytes(),
        held.len()
    );
    for seed in [132, 134] {
        let a = branches(&baseline, seed, &train, ends, &dev)?;
        let b = branches(&tables, seed, &train, ends, &dev)?;
        let mut intervals = Vec::new();
        for ((left, right), end) in a.iter().zip(&b).zip(ends) {
            let mut sum = [0.0; 2];
            let mut diffs = Vec::new();
            for seq in &held {
                // Reset each stream and never score transitions between examples.
                let x = eval_integer_sequence(&baseline, left, seq, None)?.bpb;
                let y = eval_integer_sequence(&tables, right, seq, None)?.bpb;
                if !x.is_finite() || !y.is_finite() {
                    return Err("non-finite cooldown score".into());
                }
                sum[0] += x;
                sum[1] += y;
                diffs.push(x - y);
            }
            let (gain, lo, hi) = paired_bootstrap_ci(&diffs, 2000, 132);
            intervals.push((gain, lo, hi));
            let avg = sum.map(|x| x / held.len() as f64);
            writeln!(out, "seed={seed} updates={end} fork={} targets={} control_bpb={:.6} ngram_bpb={:.6} gain={gain:.6} paired95=[{lo:.6},{hi:.6}]",
                end/5*4, end*(train[0].len()-1),avg[0],avg[1]).unwrap();
        }
        writeln!(
            out,
            "seed={seed} late/middle={}",
            ratio(intervals[1], intervals[2].0)
        )
        .unwrap();
    }
    Ok(out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_invalid_forks_and_weak_ratio_denominators() {
        for invalid in [
            "5,5,10", "10,5,20", "1,9,11", "5,15", "0,15,30", "5,10,100", "5,10,bad",
        ] {
            assert!(endpoints(&["--cooldowns", invalid].map(String::from)).is_err());
        }
        assert!(endpoints(&["--cooldowns", "5,10,15", "--steps", "20"].map(String::from)).is_err());
        assert!(ratio((0.1, -0.1, 0.3), 0.1).starts_with("undefined"));
        assert!(ratio((-0.1, -0.2, 0.0), 0.1).starts_with("undefined"));
        assert_eq!(ratio((0.1, 0.05, 0.2), 0.05), "0.5000");
    }

    #[test]
    fn each_fork_matches_continuous_training_with_the_same_data_and_rates() {
        let cfg = config(LookupMode::HashedNgram);
        let dev = device("cpu").unwrap();
        let train = make_name_binding_stream(1320, 3, VOCAB);
        let ends = endpoints(&["--cooldowns", "5,10,15"].map(String::from)).unwrap();
        let forks = branches(&cfg, 132, &train, ends, &dev).unwrap();
        for (end, fork) in ends.into_iter().zip(forks) {
            let start = end / 5 * 4;
            let lr = |s| {
                if s < start {
                    RATE
                } else {
                    RATE * (1.0 - (s - start) as f64 / (end - start) as f64)
                }
            };
            let (full, _) = train_segment(
                &cfg,
                paired_init(&cfg, 132),
                &train,
                0..end,
                lr,
                &dev,
                seq_loss,
            )
            .unwrap();
            assert!(fork == full, "cooldown fork diverged at step {end}");
        }
    }

    #[test]
    fn paired_study_reports_both_seeds_and_all_forks() {
        let report =
            run(&["--backend", "cpu", "--cooldowns", "5,10,15"].map(String::from)).unwrap();
        for seed in [132, 134] {
            for end in [5, 10, 15] {
                assert!(report.contains(&format!(
                    "seed={seed} updates={end} fork={} targets={}",
                    end / 5 * 4,
                    end * 12
                )));
            }
            assert!(report.contains(&format!("seed={seed} late/middle=")));
        }
        assert_eq!(report.matches("paired95=").count(), 6);
    }
}
