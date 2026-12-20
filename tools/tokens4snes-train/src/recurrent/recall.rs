//! E4. A value d positions before the query is directly visible iff d < window.
//! Recurrence and causal taps can still carry information past that boundary.
use super::{
    Device, LookupMode, PackMode, RecallMode, RecurrentConfig, RecurrentStateBlob, Rng64,
    RoutingMode, TOY_STUDY_NOTE, Tensor, TensorData, default_backend, device, flag,
    forward_sequence, paired_init, seq_loss, study_number, train_segment,
};
use std::fmt::Write as _;

pub(super) fn append<T>(rows: &mut Vec<T>, row: T, window: usize) {
    rows.push(row);
    if rows.len() > window {
        rows.remove(0);
    }
}

const UNKNOWN: usize = 0;
const VOCAB: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Binding {
    First,
    Corrected(usize),
    Unseen,
}

struct Case {
    sequence: Vec<usize>,
    distance: usize,
    kind: Binding,
}

impl Case {
    fn input(&self) -> &[usize] {
        &self.sequence[..self.sequence.len() - 1]
    }

    fn target(&self) -> usize {
        *self.sequence.last().unwrap()
    }
}

fn distances(window: usize) -> [usize; 5] {
    [4, window - 1, window, window + 1, 2 * window]
}

// Token 1 starts the stream. Keys, filler and values have disjoint alphabets.
// Each triplet has identical assignments and clutter except for the two keys
// that decide whether the requested binding was set, revised or never seen.
fn panel(seed: u64, window: usize, draws: usize) -> Vec<Case> {
    let mut rng = Rng64(seed);
    let mut rows = Vec::new();
    let query = 2 * window + 6;
    for _ in 0..draws {
        for distance in distances(window) {
            let mut shuffle = |range: std::ops::Range<usize>| {
                let mut ids: Vec<_> = range.collect();
                for i in (1..ids.len()).rev() {
                    ids.swap(i, (rng.next_u64() % (i + 1) as u64) as usize);
                }
                ids
            };
            let keys = shuffle(2..9);
            let values = shuffle(12..VOCAB);
            let mut seq: Vec<_> = (0..query)
                .map(|_| 9 + (rng.next_u64() % 3) as usize)
                .collect();
            seq[0] = 1;
            seq[2] = values[1];
            seq[query - distance] = values[0];
            seq[query - 3] = keys[3];
            seq[query - 2] = values[2];
            seq.push(keys[0]);
            for kind in [
                Binding::First,
                Binding::Corrected(values[1]),
                Binding::Unseen,
            ] {
                let mut sequence = seq.clone();
                sequence[1] = if matches!(kind, Binding::Corrected(_)) {
                    keys[0]
                } else {
                    keys[1]
                };
                sequence[query - distance - 1] = if kind == Binding::Unseen {
                    keys[2]
                } else {
                    keys[0]
                };
                sequence.push(if kind == Binding::Unseen {
                    UNKNOWN
                } else {
                    values[0]
                });
                rows.push(Case {
                    sequence,
                    kind,
                    distance,
                });
            }
        }
    }
    rows
}

#[derive(Default)]
struct Score {
    bits: f64,
    exact: usize,
    corrected: usize,
    stale: usize,
    abstain: usize,
    missed: usize,
}

impl Score {
    fn add(&mut self, case: &Case, logits: &[f32]) -> Result<(), String> {
        if logits.len() != VOCAB || !logits.iter().all(|x| x.is_finite()) {
            return Err("invalid recall logits".into());
        }
        let top = (1..VOCAB).fold(0, |i, j| if logits[j] > logits[i] { j } else { i });
        let peak = f64::from(logits[top]);
        let sum = logits
            .iter()
            .map(|&x| (f64::from(x) - peak).exp())
            .sum::<f64>();
        self.bits += (sum.ln() + peak - f64::from(logits[case.target()])) / std::f64::consts::LN_2;
        match case.kind {
            Binding::First => self.exact += usize::from(top == case.target()),
            Binding::Corrected(old) => {
                self.corrected += usize::from(top == case.target());
                self.stale += usize::from(top == old);
            }
            Binding::Unseen => self.abstain += usize::from(top == UNKNOWN),
        }
        self.missed += usize::from(top == UNKNOWN && case.kind != Binding::Unseen);
        Ok(())
    }
}

fn score(
    cfg: &RecurrentConfig,
    params: &[Tensor<1>],
    panel: &[Case],
    distance: usize,
    dev: &Device,
) -> Result<Score, String> {
    let mut scores = Score::default();
    for case in panel.iter().filter(|case| case.distance == distance) {
        let n = case.input().len();
        let (logits, _) = forward_sequence(cfg, params, case.input(), None, None, dev);
        let row = logits
            .slice([n - 1..n, 0..VOCAB])
            .into_data()
            .try_to_vec::<f32>()
            .unwrap();
        scores.add(case, &row)?;
    }
    Ok(scores)
}

// Filler is intentionally unpredictable. Only the answer provides supervision,
// with gradients back through the whole prompt.
fn answer_loss(logits: Tensor<2>, labels: &[usize], dev: &Device) -> Tensor<1> {
    let n = labels.len();
    seq_loss(logits.slice([n - 1..n, 0..VOCAB]), &labels[n - 1..], dev)
}

pub fn run_e4(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or_else(|| default_backend().into());
    let dev = device(&backend)?;
    let window = study_number(args, "--window", 16, 8..=64)?;
    let draws = study_number(args, "--cases", 4, 1..=256)?;
    let steps = study_number(args, "--steps", 16, 1..=usize::MAX)?;
    let train = panel(1301, window, 8);
    let held = panel(1302, window, draws);
    if held
        .iter()
        .any(|d| train.iter().any(|t| d.input() == t.input()))
    {
        return Err("E4 train/dev prompt overlap".into());
    }
    let train: Vec<_> = train.into_iter().map(|case| case.sequence).collect();
    let mut out = format!(
        "recurrent-e4 (#130, backend={backend}, steps={steps}, synthetic name-binding, window={window}, dev={}):\n  {TOY_STUDY_NOTE}. Host float, no integer or hardware parity. State includes serialization. Distance counts from the value to the query, which occupies one slot.\n",
        held.len()
    );
    for mode in [
        RecallMode::None,
        RecallMode::GatedDelta(6),
        RecallMode::WindowAttn(window),
    ] {
        let cfg = RecurrentConfig {
            vocab: VOCAB,
            dim: 12,
            hidden: 18,
            layers: 2,
            experts: 1,
            canon_taps: 3,
            recall: mode,
            lookup: LookupMode::None,
            routing: RoutingMode::Dense,
            pack: PackMode::T3,
        };
        let (trained, loss) = train_segment(
            &cfg,
            paired_init(&cfg, 130),
            &train,
            0..steps,
            |_| 0.12,
            &dev,
            answer_loss,
        )?;
        let params: Vec<Tensor<1>> = trained
            .into_iter()
            .map(|v| {
                let len = v.len();
                Tensor::from_data(TensorData::new(v, [len]), &dev)
            })
            .collect();
        writeln!(
            out,
            "  {} params={} state_bytes={} last_answer_nats={loss:.4}",
            mode.label(),
            cfg.total_params(),
            RecurrentStateBlob::zeros(&cfg).to_bytes().len()
        )
        .unwrap();
        for d in distances(window) {
            let s = score(&cfg, &params, &held, d, &dev)?;
            writeln!(out, "    distance={d} direct_value={} first={}/{draws} corrected={}/{draws} stale={}/{draws} correct_abstention={}/{draws} false_abstention={}/{} dev_recall_bpb={:.4}",
                if d < window { "in" } else { "out" }, s.exact, s.corrected, s.stale, s.abstain, s.missed,
                2 * draws, s.bits / (3 * draws) as f64).unwrap();
        }
    }
    Ok(out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_loss_masks_all_logits_except_the_query() {
        let dev = device("cpu").unwrap();
        let logits = Tensor::<2>::zeros([3, VOCAB], &dev).require_grad();
        let loss = answer_loss(logits.clone(), &[2, 8, 12], &dev);
        let gradients = logits
            .grad(&loss.backward())
            .unwrap()
            .into_data()
            .try_to_vec::<f32>()
            .unwrap();
        assert!(gradients[..2 * VOCAB].iter().all(|&v| v == 0.0));
        for (i, &v) in gradients[2 * VOCAB..].iter().enumerate() {
            let expected = 1.0 / VOCAB as f32 - f32::from(i == 12);
            assert!((v - expected).abs() < 1e-6);
        }
        let report = run_e4(
            &[
                "--backend",
                "cpu",
                "--window",
                "8",
                "--steps",
                "1",
                "--cases",
                "1",
            ]
            .map(String::from),
        )
        .unwrap();
        assert_eq!(report.matches("direct_value=in").count(), 6);
        assert_eq!(report.matches("direct_value=out").count(), 9);
    }

    #[test]
    fn panel_targets_match_latest_binding_and_actual_window() {
        for win in [8, 16, 64] {
            let dev = panel(1302, win, 3);
            assert_eq!(dev.len(), 45);
            for row in dev {
                let (&key, pre) = row.input().split_last().unwrap();
                let matches: Vec<_> = pre
                    .windows(2)
                    .filter(|p| p[0] == key)
                    .map(|p| p[1])
                    .collect();
                assert_eq!(matches.last().copied().unwrap_or(UNKNOWN), row.target());
                let mut slots = vec![];
                for id in 0..row.input().len() {
                    append(&mut slots, id, win);
                }
                let at = pre.len() - row.distance;
                assert_eq!(slots.contains(&at), row.distance < win);
                match row.kind {
                    Binding::First => assert_eq!(matches.len(), 1),
                    Binding::Corrected(old) => {
                        assert_eq!(matches, [old, row.target()]);
                        assert_ne!(old, row.target());
                    }
                    Binding::Unseen => assert!(matches.is_empty()),
                }
                if row.kind != Binding::Unseen {
                    assert_eq!(pre[at], row.target());
                    assert_eq!(pre[at - 1], key);
                }
            }
        }
    }

    #[test]
    fn scores_distinguish_stale_answers_from_abstentions() {
        let cases = panel(1302, 16, 1);
        let mut s = Score::default();
        for case in &cases[..3] {
            let mut logits = [0.0; VOCAB];
            if let Binding::Corrected(old) = case.kind {
                logits[old] = 1.0;
            }
            s.add(case, &logits).unwrap();
            logits.fill(0.0);
            logits[case.target()] = 2.0;
            s.add(case, &logits).unwrap();
        }
        assert_eq!(
            (s.exact, s.corrected, s.stale, s.abstain, s.missed),
            (1, 1, 1, 2, 1)
        );
        assert!(s.add(&cases[0], &[f32::NAN; VOCAB]).is_err());
        for args in [["--window", "7"], ["--cases", "0"], ["--steps", "bad"]] {
            assert!(run_e4(&args.map(String::from)).is_err());
        }
    }
}
