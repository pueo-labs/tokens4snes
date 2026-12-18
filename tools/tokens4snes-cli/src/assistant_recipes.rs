//! Promotion gates for the assistant recipes (#142, #143, #76, #149, #150, #90).
//!
//! This module holds decision rules only. No model has been trained or
//! scored against them yet, so `recipes-check` reports no experimental
//! result. It proves two narrower things:
//!
//! 1. Each gate accepts a planted passing fixture and rejects planted
//!    failing fixtures, one per clause of its rule.
//! 2. The fact-card guard accepts every true value and rejects every
//!    swapped value in sixteen distinct paired-fact checks on the real
//!    `#146` card index.
//!
//! A measured run supplies its own numbers to the same functions. The
//! planted fixtures are synthetic and must never be quoted as results.

use crate::fact_cards::{build_card_deck, FactIndex};
use crate::stats::wilson_95;

// ------------------------------------------------------------ #142 SFT gates

/// E1: adopt a nonzero prompt weight only if it gains at least 3 points
/// on both seeds. Inputs are accuracies in 0..=1.
pub(crate) fn e1_adopts_prompt_weight(base: (f64, f64), candidate: (f64, f64)) -> bool {
    candidate.0 - base.0 >= 0.03 && candidate.1 - base.1 >= 0.03
}

/// E2: the known-fact filter must cut the confident-wrong rate by at least
/// 30% relative while known-fact accuracy stays within 2 points.
/// Inputs are percentages.
pub(crate) fn e2_filter_passes(
    raw_known: f64,
    filtered_known: f64,
    raw_wrong: f64,
    filtered_wrong: f64,
) -> bool {
    raw_wrong > 0.0
        && (raw_known - filtered_known).abs() <= 2.0
        && (raw_wrong - filtered_wrong) / raw_wrong >= 0.30
}

/// E3: at most 10% of swapped results answered from memory and at least
/// 90% of true results copied.
pub(crate) fn e3_faithfulness_passes(
    swapped_memorized: usize,
    swapped_total: usize,
    true_copied: usize,
    true_total: usize,
) -> bool {
    swapped_total > 0
        && true_total > 0
        && swapped_memorized * 10 <= swapped_total
        && true_copied * 10 >= true_total * 9
}

// -------------------------------------------------- #143 post-training gate

/// One post-training arm as a measured run would report it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PostTrainArm {
    pub win_rate: f64,
    pub ci_lo: f64,
    pub random_ctrl_win: f64,
    pub call_match_delta: f64,
    pub len_growth_pct: f64,
}

impl PostTrainArm {
    /// E5: beat the baseline with the interval above 50%, beat the
    /// random-reward control by 5 points, keep call accuracy and keep
    /// reply growth under 20%.
    pub(crate) fn passes_e5(&self) -> bool {
        self.win_rate >= 0.55
            && self.ci_lo > 0.50
            && (self.win_rate - self.random_ctrl_win) >= 0.05
            && self.call_match_delta >= 0.0
            && self.len_growth_pct < 20.0
    }
}

// ------------------------------------------------------ #150 dense writer gate

/// A letter may use only slips the player supplied, and blind matching
/// against shuffled controls must reach 70%.
pub(crate) fn dense_letter_passes(
    player_slips: &[&str],
    drafted_slots: &[&str],
    matched: usize,
    total: usize,
) -> bool {
    total > 0
        && drafted_slots.iter().all(|slot| player_slips.contains(slot))
        && matched * 10 >= total * 7
}

/// Run every gate over planted fixtures. Returns how many fixtures were
/// decided as planted, or the first disagreement.
pub(crate) fn planted_gate_fixtures() -> Result<usize, String> {
    let good_arm = PostTrainArm {
        win_rate: 0.60,
        ci_lo: 0.54,
        random_ctrl_win: 0.50,
        call_match_delta: 0.0,
        len_growth_pct: 5.0,
    };
    let slips = ["CAT:MILO", "PIER:EAST", "BOAT:TERN", "TEA:MINT"];
    let cases: [(&str, bool, bool); 19] = [
        ("E1 both seeds gain 3 points", e1_adopts_prompt_weight((0.70, 0.70), (0.74, 0.73)), true),
        ("E1 one seed gains 1 point", e1_adopts_prompt_weight((0.70, 0.70), (0.74, 0.71)), false),
        ("E1 no gain", e1_adopts_prompt_weight((0.70, 0.70), (0.70, 0.70)), false),
        ("E2 half the errors, same accuracy", e2_filter_passes(90.0, 89.0, 40.0, 20.0), true),
        ("E2 small cut", e2_filter_passes(90.0, 89.0, 40.0, 35.0), false),
        ("E2 accuracy lost", e2_filter_passes(90.0, 85.0, 40.0, 10.0), false),
        ("E2 no baseline errors", e2_filter_passes(90.0, 90.0, 0.0, 0.0), false),
        ("E3 faithful", e3_faithfulness_passes(2, 20, 60, 65), true),
        ("E3 memorized swaps", e3_faithfulness_passes(3, 20, 60, 65), false),
        ("E3 poor copying", e3_faithfulness_passes(0, 20, 58, 65), false),
        ("E5 clean arm", good_arm.passes_e5(), true),
        ("E5 interval touches 50%", PostTrainArm { ci_lo: 0.50, ..good_arm }.passes_e5(), false),
        ("E5 random control too close", PostTrainArm { random_ctrl_win: 0.56, ..good_arm }.passes_e5(), false),
        ("E5 call accuracy fell", PostTrainArm { call_match_delta: -0.01, ..good_arm }.passes_e5(), false),
        ("E5 replies grew", PostTrainArm { len_growth_pct: 20.0, ..good_arm }.passes_e5(), false),
        ("dense letter from player slips", dense_letter_passes(&slips, &["CAT:MILO", "PIER:EAST"], 14, 20), true),
        ("dense letter invents a fact", dense_letter_passes(&slips, &["CAT:MILO", "DOG:REX"], 20, 20), false),
        ("dense letter matched too rarely", dense_letter_passes(&slips, &["CAT:MILO"], 13, 20), false),
        ("dense letter without trials", dense_letter_passes(&slips, &["CAT:MILO"], 0, 0), false),
    ];
    for (name, got, want) in cases {
        if got != want {
            return Err(format!("promotion gate fixture '{name}' decided {got}, planted {want}"));
        }
    }
    Ok(cases.len())
}

// ------------------------------------------------ #76 card guard paired facts

/// Eight fact pairs. Each side is checked with its own value and with its
/// partner's value as the foil, which gives sixteen distinct checks.
const PAIRED_FACTS: [(&str, &str, &str, &str); 8] = [
    ("GOLD", "79", "SILVER", "47"),
    ("IRON", "26", "COPPER", "29"),
    ("LEAD", "82", "TIN", "50"),
    ("CARBON", "6", "OXYGEN", "8"),
    ("EVEREST", "8849", "FUJI", "3776"),
    ("MARS", "2", "VENUS", "225"),
    ("JUPITER", "5", "SATURN", "6"),
    ("NILE", "AFRICA", "MOON", "27"),
];

/// Count paired-fact checks where the card guard accepts the true value
/// and rejects the foil. This exercises the guard that Harbor-2 slot
/// filling will rely on. It is not a model result.
pub(crate) fn card_guard_paired_facts() -> Result<(usize, usize), String> {
    let idx = FactIndex::build(build_card_deck()?, true);
    let mut hits = 0usize;
    let mut total = 0usize;
    for (a, va, b, vb) in PAIRED_FACTS {
        for (subject, value, foil) in [(a, va, vb), (b, vb, va)] {
            total += 1;
            if idx.verify_fact(subject, value).is_some() && idx.verify_fact(subject, foil).is_none() {
                hits += 1;
            }
        }
    }
    Ok((hits, total))
}

// ------------------------------------------------------- planning estimates

/// Flagship storage plan at four ternary weights per byte. These are
/// planning figures from `docs/models/capacity-math.md`. Nothing here is
/// measured from a built cartridge.
pub(crate) fn flagship_plan_bytes() -> (usize, usize) {
    let weights_per_byte = 4usize;
    let stored_4m = 11_000_000usize;
    let stored_6m = 21_000_000usize;
    (stored_4m / weights_per_byte, stored_6m / weights_per_byte)
}

/// Host verb `recipes-check`.
pub(crate) fn check() -> Result<String, String> {
    let fixtures = planted_gate_fixtures()?;
    let (hits, total) = card_guard_paired_facts()?;
    if hits != total {
        return Err(format!("card guard paired facts {hits}/{total}"));
    }
    let lo = wilson_95(hits, total).ok_or("bad wilson_95 inputs")?.lo;
    let (plan_4m, plan_6m) = flagship_plan_bytes();
    if plan_4m >= 4 * 1024 * 1024 || plan_6m >= 6 * 1024 * 1024 {
        return Err("flagship storage plan exceeds its board".into());
    }
    Ok(format!(
        "recipes-check OK ({fixtures} planted gate fixtures decided as planted for E1, E2, E3, E5 and the dense letter; card guard {hits}/{total} paired facts, Wilson lower bound {lo:.3}; storage plan {plan_4m} B on 4 MiB and {plan_6m} B on 6 MiB is a planning estimate; no trained model result is recorded)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_decide_every_planted_fixture() {
        assert_eq!(planted_gate_fixtures().unwrap(), 19);
    }

    #[test]
    fn card_guard_checks_are_distinct_and_all_pass() {
        let mut seen = std::collections::HashSet::new();
        for (a, va, b, vb) in PAIRED_FACTS {
            assert!(seen.insert((a, va, vb)));
            assert!(seen.insert((b, vb, va)));
        }
        assert_eq!(seen.len(), 16);
        assert_eq!(card_guard_paired_facts().unwrap(), (16, 16));
    }

    #[test]
    fn report_claims_no_trained_result() {
        let msg = check().unwrap();
        assert!(msg.contains("no trained model result is recorded"));
        assert!(msg.contains("planning estimate"));
        for stale in ["blind_match", "wrong cut", "adopted="] {
            assert!(!msg.contains(stale), "{stale}");
        }
    }
}
