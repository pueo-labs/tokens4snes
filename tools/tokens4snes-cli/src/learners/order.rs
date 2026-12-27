//! Opt-in lesson order controls. No change to the canonical 200-event receipt.
use super::{
    LessonEvent as Event, TsetlinMachine, canonical_200_lesson_log, run_adaptation_controls,
};
use std::fmt::Write;
use std::path::Path;

const BLOCK: usize = 40;
const TRAIN: usize = BLOCK * 2;
const END: usize = TRAIN + BLOCK;

fn validate(source: &[Event], events: &[Event]) -> Result<(), String> {
    if source.len() != END || events.len() != END {
        return Err("expected three 40-lesson blocks".into());
    }
    let bag = |s: &[Event]| {
        let mut values: Vec<_> = s.iter().map(|e| (e.percepts, e.action, e.reward)).collect();
        values.sort_unstable();
        values
    };
    for (i, (a, b)) in source.chunks(BLOCK).zip(events.chunks(BLOCK)).enumerate() {
        if bag(a) != bag(b) {
            return Err(format!("changed lesson multiset in block {}", i + 1));
        }
    }
    Ok(())
}

fn shuffle(source: &[Event], mut seed: u32) -> Vec<Event> {
    let mut events = source.to_vec();
    for block in events.chunks_mut(BLOCK) {
        for i in (1..block.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            block.swap(i, seed as usize % (i + 1));
        }
    }
    events
}

// Keep the order within each action, including every neutral observation.
fn ranked(block: &[Event], order: &[u8; 4]) -> Vec<Event> {
    order
        .iter()
        .flat_map(|&a| block.iter().copied().filter(move |e| e.action == a))
        .collect()
}

fn alternate(blocked: &[Event]) -> Vec<Event> {
    let mut pairs = Vec::with_capacity(blocked.len());
    for pair in blocked.as_chunks::<{ BLOCK / 2 }>().0 {
        let (first, second) = pair.split_at(BLOCK / 4);
        for (a, b) in first.chunks(2).zip(second.chunks(2)) {
            pairs.extend_from_slice(a);
            pairs.extend_from_slice(b);
        }
    }
    pairs
}

fn trained(events: &[Event]) -> TsetlinMachine {
    let mut model = TsetlinMachine::new();
    for e in events {
        model.update(e.percepts, e.action, e.reward);
    }
    model
}

fn probe(model: &TsetlinMachine, questions: &[Event]) -> i32 {
    questions
        .iter()
        .filter(|e| model.predict(e.percepts) == e.action)
        .count() as i32
}

#[derive(Default)]
struct Panel {
    totals: [i32; 5],
    outcomes: [[usize; 3]; 4],
    runs: usize,
}

impl Panel {
    fn add(
        &mut self,
        source: &[Event],
        events: &[Event],
        id: &str,
        rows: &mut String,
    ) -> Result<(), String> {
        validate(source, events)?;
        // The existing receipt scorer predicts before each update. The frozen
        // scorer receives no observations beyond the first 80 during training.
        let (live, majority, last, oracle) = run_adaptation_controls(events);
        let frozen = probe(&trained(&events[..TRAIN]), &events[TRAIN..]);
        let scores = [
            live as i32,
            majority as i32,
            last as i32,
            oracle as i32,
            frozen,
        ];
        if oracle != BLOCK {
            return Err(format!("authored rule failed for {id}"));
        }
        self.runs += 1;
        for (sum, count) in self.totals.iter_mut().zip(scores) {
            *sum += count;
        }
        let _ = write!(rows, "{id},{live},{majority},{last},{oracle},{frozen}");
        for (counts, baseline) in self.outcomes.iter_mut().zip(&scores[1..]) {
            let delta = scores[0] - baseline;
            counts[(1 - delta.signum()) as usize] += 1;
            let _ = write!(rows, ",{delta}");
        }
        rows.push('\n');
        Ok(())
    }

    fn describe(&self, name: &str, out: &mut String) {
        let _ = writeln!(
            out,
            "{name}: {} schedules, correct out of {} {:?}, live W/T/L {:?}",
            self.runs,
            self.runs * BLOCK,
            self.totals,
            self.outcomes
        );
    }
}

fn orders() -> Vec<[u8; 4]> {
    let mut list = Vec::new();
    for a in 0..4u8 {
        for b in 0..4u8 {
            for c in 0..4u8 {
                if a != b && a != c && b != c {
                    list.push([a, b, c, 6 - a - b - c]);
                }
            }
        }
    }
    list
}

fn blocked_panel(
    source: &[Event],
    ranks: &[[u8; 4]],
    rows: &mut String,
    out: &mut String,
) -> Result<(), String> {
    debug_assert!(ranks.len() >= 2 && ranks.len().is_multiple_of(2));
    let mut panel = Panel::default();
    let mut gains = Vec::new();
    let mut paired = String::from("practice,blocked,alternating,gain\n");
    // Training has two blocks. Permuting the probe order must not count
    // the same pair of trained models 24 times.
    for (i, a) in ranks.iter().enumerate() {
        for (j, b) in ranks.iter().enumerate() {
            let mut events = ranked(&source[..BLOCK], a);
            events.extend(ranked(&source[BLOCK..TRAIN], b));
            let mut other = alternate(&events);
            other.extend_from_slice(&source[TRAIN..]);
            validate(source, &other)?;
            let blocked = probe(&trained(&events), &source[TRAIN..]);
            let alternating = probe(&trained(&other[..TRAIN]), &source[TRAIN..]);
            let gain = alternating - blocked;
            gains.push(gain);
            let _ = writeln!(paired, "{i}-{j},{blocked},{alternating},{gain}");
            for (k, c) in ranks.iter().enumerate() {
                events.truncate(TRAIN);
                events.extend(ranked(&source[TRAIN..], c));
                panel.add(source, &events, &format!("block-{i}-{j}-{k}"), rows)?;
            }
        }
    }
    panel.describe("blocked", out);
    gains.sort_unstable();
    let n = gains.len();
    let twice_median = gains[n / 2 - 1] + gains[n / 2];
    let tenth = gains[n.div_ceil(10) - 1];
    let wins = gains.iter().filter(|&&g| g > 0).count();
    let ties = gains.iter().filter(|&&g| g == 0).count();
    let decision = if twice_median >= 4 && tenth >= 0 {
        "eligible for further study"
    } else {
        "keep practice unchanged"
    };
    let _ = writeln!(
        out,
        "paired practice: {n} schedules, W/T/L {wins}/{ties}/{}, median gain {:.1}, p10 {tenth}, {decision}",
        n - wins - ties,
        f64::from(twice_median) / 2.0
    );
    rows.push('\n');
    rows.push_str(&paired);
    Ok(())
}

// Fixed ranks 0 and 23. Preserve the 200-record bench format by keeping
// the last 80 percepts as neutral padding, with no reversal training.
fn practice_replay(all: &[Event], alternating: bool) -> Vec<Event> {
    let mut training = ranked(&all[..BLOCK], &[0, 1, 2, 3]);
    training.extend(ranked(&all[BLOCK..TRAIN], &[3, 2, 1, 0]));
    if alternating {
        training = alternate(&training);
    }
    training.extend(all[TRAIN..].iter().map(|e| Event { reward: 0, ..*e }));
    training
}

fn replay(repo: &Path, core: &Path, events: &[Event]) -> Result<u16, String> {
    let mut model = TsetlinMachine::new();
    let predictions = std::array::from_fn(|i| {
        let e = events[i];
        let answer = model.predict(e.percepts);
        model.update(e.percepts, e.action, e.reward);
        answer
    });
    let (rom, ..) = super::build_check_rom(repo, events)?;
    let mut sram = vec![0xff; super::SRAM_8K];
    let run = super::emu::drive_battery(core, &rom, 240, |_| 0, &mut sram)?;
    super::verify_trace(run.wram_prefix(0x0500)?, &sram, &model, predictions)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut full = false;
    let mut details = false;
    let mut core = None;
    let mut flags = args.iter().skip(1);
    while let Some(arg) = flags.next() {
        match arg.as_str() {
            "--full" if !full => full = true,
            "--rows" if !details => details = true,
            "--json" => {}
            "--repo" if flags.next().is_some() => {}
            "--core" if core.is_none() => {
                core = Some(Path::new(flags.next().ok_or("missing core path")?))
            }
            _ => return Err("expected lesson-order [--full] [--rows] [--core <path>]".into()),
        }
    }
    let all = canonical_200_lesson_log();
    let source = &all[..END];
    let mut rows = String::from(
        "schedule,live,majority,last,oracle,frozen,d_majority,d_last,d_oracle,d_frozen\n",
    );
    let mut out = String::from(
        "Host lesson order. Scores: live, majority, last praised, oracle, frozen. W/T/L follows baseline order.\n",
    );
    let mut panel = Panel::default();
    panel.add(source, source, "canonical", &mut rows)?;
    if panel.totals[..4] != [37, 1, 0, 40] {
        return Err(format!("canonical control changed: {:?}", panel.totals));
    }
    panel.describe("canonical", &mut out);
    let mut panel = Panel::default();
    for seed in 1..=100 {
        panel.add(
            source,
            &shuffle(source, seed),
            &format!("shuffle-{seed}"),
            &mut rows,
        )?;
    }
    panel.describe("shuffled", &mut out);
    if full {
        blocked_panel(source, &orders(), &mut rows, &mut out)?;
    }
    if let Some(path) = core {
        let mut shuffled = shuffle(source, 1);
        shuffled.extend_from_slice(&all[END..]);
        for (name, events) in [
            ("shuffle-1", shuffled),
            ("blocked-0-23", practice_replay(&all, false)),
            ("pairs-0-23", practice_replay(&all, true)),
        ] {
            let crc = replay(repo, path, &events)?;
            let _ = writeln!(
                out,
                "{name}: T0 exact predictions and learner state, CRC {crc:04x}"
            );
        }
    }
    if details {
        out.push_str(&rows);
    }
    Ok(out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_and_shuffles_reproduce_the_pilot_without_the_full_panel() {
        let report = run(Path::new("."), &["lesson-order".into(), "--rows".into()]).unwrap();
        assert!(report.contains("[37, 1, 0, 40, 37]"));
        assert!(report.contains("[3477, 639, 915, 4000, 3402]"));
        assert_eq!(
            report.lines().filter(|l| l.starts_with("shuffle-")).count(),
            100
        );
        assert!(report.contains("shuffle-1,38,6,8,40,39,32,30,-2,-1"));
        assert!(!report.contains("block-"));
        for bad in ["--core", "--repo", "--ful"] {
            assert!(run(Path::new("."), &["lesson-order".into(), bad.into()]).is_err());
        }
    }

    #[test]
    fn reject_changed_rewards_duplicates_and_cross_block_moves() {
        let all = canonical_200_lesson_log();
        let source = &all[..END];
        let mut events = shuffle(source, 17);
        validate(source, &events).unwrap();
        assert!(validate(source, &all).is_err());
        events.swap(0, BLOCK);
        assert!(validate(source, &events).is_err());
        events.swap(0, BLOCK);
        events[0].reward = -1;
        assert!(validate(source, &events).is_err());
        events[0] = events[1];
        assert!(validate(source, &events).is_err());
    }

    #[test]
    fn every_scored_prediction_is_fixed_before_its_label_and_reward() {
        let all = canonical_200_lesson_log();
        let events = shuffle(&all[..END], 1);
        for i in TRAIN..END {
            let model = trained(&events[..i]);
            let prediction = model.predict(events[i].percepts);
            let before = run_adaptation_controls(&events[..i]).0;
            for action in 0..4 {
                let mut prefix = events[..=i].to_vec();
                prefix[i].action = action;
                for reward in [0, 1] {
                    prefix[i].reward = reward;
                    assert_eq!(
                        run_adaptation_controls(&prefix).0,
                        before + usize::from(action == prediction)
                    );
                }
            }
        }
    }

    #[test]
    fn practice_pairs_use_identical_questions_and_never_train_on_probes() {
        let all = canonical_200_lesson_log();
        let ranks = orders();
        assert_eq!(ranks.len(), 24);
        assert!(ranks.windows(2).all(|p| p[0] < p[1]));
        let mut out = String::new();
        let mut rows = String::new();
        blocked_panel(&all[..END], &[ranks[0], ranks[23]], &mut rows, &mut out).unwrap();
        assert!(out.contains("blocked: 8 schedules"));
        assert!(out.contains("paired practice: 4 schedules"));
        // In this two-rank subset, rank 23 is the second entry.
        assert!(rows.contains("0-1,17,20,3"));
        for (pairs, score, first) in [(false, 17, [0, 0, 0, 0]), (true, 20, [0, 0, 1, 1])] {
            let events = practice_replay(&all, pairs);
            assert_eq!(
                events.iter().take(4).map(|e| e.action).collect::<Vec<_>>(),
                first
            );
            let model = trained(&events[..TRAIN]);
            assert_eq!(model, trained(&events));
            assert_eq!(probe(&model, &all[TRAIN..END]), score);
            for (event, original) in events[TRAIN..].iter().zip(&all[TRAIN..]) {
                assert_eq!(
                    (event.percepts, event.action, event.reward),
                    (original.percepts, original.action, 0)
                );
            }
        }
    }
}
