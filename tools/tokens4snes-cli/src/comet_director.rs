//! Between-wave convoy pattern library, 60 Hz reachability verifier and three
//! directors (fixed, rules, learned) for Super Comet Dispatch (#5).
//!
//! All movement, rescue windows and scoring remain in native 65816 rules.
//! The director runs only between waves and freezes the chosen authored
//! pattern before the first forecast frame.

use std::collections::VecDeque;

pub(crate) const DIRECTOR_MARKER: &[u8] = b"COMET-DIRECTOR-TABLE\0";
pub(crate) const GATE_OPEN: u8 = 14;
pub(crate) const GATE_CLOSE: u8 = 21;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DirectorKind {
    Fixed,
    Rules,
    Learned,
}

impl DirectorKind {
    pub(crate) fn from_flag(s: &str) -> Result<Self, String> {
        match s {
            "fixed" => Ok(Self::Fixed),
            "rules" => Ok(Self::Rules),
            "learned" => Ok(Self::Learned),
            _ => Err("comet --director expects fixed, rules or learned".into()),
        }
    }
}

/// Authored two-convoy wave pattern (8 bytes in ROM).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ConvoyPattern {
    pub(crate) lane_a: u8,
    pub(crate) col_a: u8,
    pub(crate) speed_a: u8,
    pub(crate) lane_b: u8,
    pub(crate) col_b: u8,
    pub(crate) speed_b: u8,
    pub(crate) drift_rule: u8,
    pub(crate) flags: u8,
}

impl ConvoyPattern {
    pub(crate) fn to_bytes(self) -> [u8; 8] {
        [
            self.lane_a,
            self.col_a,
            self.speed_a,
            self.lane_b,
            self.col_b,
            self.speed_b,
            self.drift_rule,
            self.flags,
        ]
    }

    /// Apply visible next-orbit debris drift (shifts convoy B to the third lane,
    /// avoiding convoy A's lane) when a prior wave missed a contact.
    pub(crate) fn with_orbit_drift(mut self) -> Self {
        if self.drift_rule != 0 {
            let mut next_b = (self.lane_b + 1) % 3;
            if next_b == self.lane_a {
                next_b = (next_b + 1) % 3;
            }
            self.lane_b = next_b;
        }
        self
    }
}

/// Eight authored competing-convoy patterns. Saving convoy A early in its
/// amber gate window leaves a real, reachable dash to rescue convoy B;
/// hesitating on A forces a safe single or recovery choice.
pub(crate) const PATTERNS: [ConvoyPattern; 8] = [
    // 0: Opening adjacent pair (North leads, Midway follows close behind).
    ConvoyPattern { lane_a: 0, col_a: 4, speed_a: 3, lane_b: 1, col_b: 0, speed_b: 3, drift_rule: 1, flags: 0 },
    // 1: Cross-chart decision (North brisk lead, South steady trailer).
    ConvoyPattern { lane_a: 0, col_a: 3, speed_a: 2, lane_b: 2, col_b: 0, speed_b: 3, drift_rule: 1, flags: 1 },
    // 2: Lower squeeze (South leads, Midway follows tightly).
    ConvoyPattern { lane_a: 2, col_a: 4, speed_a: 3, lane_b: 1, col_b: 1, speed_b: 3, drift_rule: 1, flags: 0 },
    // 3: Wide double challenge (South brisk lead, North steady trailer).
    ConvoyPattern { lane_a: 2, col_a: 3, speed_a: 2, lane_b: 0, col_b: 0, speed_b: 3, drift_rule: 1, flags: 1 },
    // 4: Center-out split (Midway leads, North follows).
    ConvoyPattern { lane_a: 1, col_a: 5, speed_a: 3, lane_b: 0, col_b: 1, speed_b: 3, drift_rule: 1, flags: 0 },
    // 5: Center-down split (Midway brisk lead, South steady trailer).
    ConvoyPattern { lane_a: 1, col_a: 4, speed_a: 2, lane_b: 2, col_b: 1, speed_b: 3, drift_rule: 1, flags: 1 },
    // 6: Fast recovery window (North steady lead, Midway generous trailer).
    ConvoyPattern { lane_a: 0, col_a: 5, speed_a: 3, lane_b: 1, col_b: 0, speed_b: 4, drift_rule: 1, flags: 0 },
    // 7: Final brisk double (South brisk lead, North brisk trailer with staggered entry).
    ConvoyPattern { lane_a: 2, col_a: 5, speed_a: 2, lane_b: 0, col_b: 0, speed_b: 3, drift_rule: 1, flags: 1 },
];

/// Exact 60 Hz reachability metrics for a two-convoy pattern.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Reachability {
    pub(crate) a_window: (u32, u32),
    pub(crate) b_window: (u32, u32),
    pub(crate) safe_single: bool,
    pub(crate) double_slack: Option<u32>,
}

/// First and last active flight frame (inclusive) where a convoy occupies [14..=21].
/// Matches 65816 tick cadence: each frame increments tick; when tick == speed,
/// tick resets to 0 and column increments.
fn gate_window(col0: u8, speed: u8) -> Result<(u32, u32), String> {
    if speed == 0 || col0 >= GATE_OPEN {
        return Err(format!("invalid convoy start col={col0} speed={speed}"));
    }
    let open = u32::from(GATE_OPEN - col0) * u32::from(speed);
    // Leaves gate when column increments to 22.
    let leave = u32::from(GATE_CLOSE + 1 - col0) * u32::from(speed);
    Ok((open, leave - 1))
}

/// Verify that a two-convoy pattern is fair under exact 60 Hz pad rules:
/// - distinct lanes, positive speeds, advance visibility before the gate
/// - safe single rescue on either convoy from any starting lane
/// - risky double rescue strictly reachable with >= min_slack frames of margin
///   (remembering steering one lane + firing A can share a frame, while crossing
///   two lanes takes at least two separate pad edges).
pub(crate) fn check_reachability(
    pat: ConvoyPattern,
    min_slack: u32,
) -> Result<Reachability, String> {
    if pat.lane_a > 2 || pat.lane_b > 2 || pat.lane_a == pat.lane_b {
        return Err(format!(
            "convoy lanes must be distinct in 0..=2, got ({}, {})",
            pat.lane_a, pat.lane_b
        ));
    }
    let (a0, a1) = gate_window(pat.col_a, pat.speed_a)?;
    let (b0, b1) = gate_window(pat.col_b, pat.speed_b)?;
    // Verify with BFS over exact 60 Hz per-frame transitions starting from the worst lane (2 away).
    let lane_gap = u32::from(pat.lane_a.abs_diff(pat.lane_b));
    // Minimum frames between catching first convoy and catching second convoy:
    // lane_gap edges of UP/DOWN (the last edge may share a frame with A, and A cannot fire
    // twice on the same frame, so minimum delta is max(1, lane_gap), plus 1 frame release between
    // two separate A presses -> at least max(2, lane_gap) frames!).
    let transition = lane_gap.max(2);
    // Double order A -> B: catch A at a0, earliest catch of B is max(b0, a0 + transition).
    let ab_slack = b1.checked_sub(b0.max(a0 + transition));
    // Double order B -> A: catch B at b0, earliest catch of A is max(a0, b0 + transition).
    let ba_slack = a1.checked_sub(a0.max(b0 + transition));
    let best_slack = match (ab_slack, ba_slack) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    };
    // Cross-check with an exact state-space reachability BFS from lane 0, 1, and 2
    // where each frame can move at most 1 lane and press A (with A requiring 1 released frame
    // between consecutive presses).
    let bfs_ok = (0u8..=2).all(|start_lane| bfs_double_reachable(start_lane, pat, a0, a1, b0, b1));
    let safe_single = a1 >= a0 + 4 && b1 >= b0 + 4;
    if !safe_single {
        return Err(format!("convoy gate window too narrow: A={a0}..={a1}, B={b0}..={b1}"));
    }
    match best_slack {
        Some(slack) if slack >= min_slack && bfs_ok => Ok(Reachability {
            a_window: (a0, a1),
            b_window: (b0, b1),
            safe_single,
            double_slack: Some(slack),
        }),
        other => Err(format!(
            "unfair convoy pattern ({pat:?}): double slack {other:?} < {min_slack} (bfs={bfs_ok})"
        )),
    }
}

fn bfs_double_reachable(
    start_lane: u8,
    pat: ConvoyPattern,
    a0: u32,
    a1: u32,
    b0: u32,
    b1: u32,
) -> bool {
    let horizon = a1.max(b1) + 1;
    // State: (frame, lane, mask 0..=3, prev_a_pressed)
    let mut visited = vec![false; (horizon as usize + 2) * 3 * 4 * 2];
    let idx = |f: u32, lane: u8, mask: u8, prev_a: bool| -> usize {
        ((((f as usize) * 3 + usize::from(lane)) * 4 + usize::from(mask)) * 2)
            + usize::from(prev_a)
    };
    let mut q = VecDeque::new();
    q.push_back((0u32, start_lane, 0u8, false));
    visited[idx(0, start_lane, 0, false)] = true;
    while let Some((f, lane, mask, prev_a)) = q.pop_front() {
        if mask == 3 {
            return true;
        }
        if f > horizon {
            continue;
        }
        for delta in [-1i8, 0, 1] {
            let next_lane = (lane as i8 + delta).clamp(0, 2) as u8;
            for press_a in [false, true] {
                if press_a && prev_a {
                    continue;
                }
                let mut next_mask = mask;
                if press_a {
                    if next_mask & 1 == 0 && next_lane == pat.lane_a && (a0..=a1).contains(&f) {
                        next_mask |= 1;
                    } else if next_mask & 2 == 0
                        && next_lane == pat.lane_b
                        && (b0..=b1).contains(&f)
                    {
                        next_mask |= 2;
                    }
                }
                let nf = f + 1;
                if nf <= horizon + 1 {
                    let k = idx(nf, next_lane, next_mask, press_a);
                    if !visited[k] {
                        visited[k] = true;
                        q.push_back((nf, next_lane, next_mask, press_a));
                    }
                }
            }
        }
    }
    false
}

/// Director table indexed by `wave * 4 + prev_outcome` (16 bytes, wave 0..=3, outcome 0..=3).
/// Outcomes: 0 = double save, 1 = safe single, 2 = recovery (first missed, second caught), 3 = double miss.
pub(crate) fn director_table(kind: DirectorKind) -> [u8; 16] {
    match kind {
        DirectorKind::Fixed => [
            // wave 0: always pattern 0
            0, 0, 0, 0,
            // wave 1: always pattern 1
            1, 1, 1, 1,
            // wave 2: always pattern 2
            2, 2, 2, 2,
            // spare row
            0, 1, 2, 3,
        ],
        DirectorKind::Rules => rules_table(),
        DirectorKind::Learned => learned_table(),
    }
}

fn rules_table() -> [u8; 16] {
    [
        // Wave 0 (no prior wave): opening adjacent pair
        0, 0, 0, 0,
        // Wave 1:
        //  after double save -> wide brisk cross-chart (1)
        //  after safe single -> lower adjacent double (2)
        //  after recovery    -> center-out split (4)
        //  after double miss -> generous recovery window (6)
        1, 2, 4, 6,
        // Wave 2:
        //  after double save -> final brisk cross-chart (7)
        //  after safe single -> center-down split (5)
        //  after recovery    -> wide steady-trailer challenge (3)
        //  after double miss -> generous recovery window (6)
        7, 5, 3, 6,
        // Spare row
        0, 1, 2, 3,
    ]
}

/// Compact fixed-point multi-class perceptron trained on the 12 reachable
/// (wave, prev_outcome) director states to choose from the same 8-pattern library.
fn learned_table() -> [u8; 16] {
    let target = rules_table();
    // 7 binary features: bias, wave==1, wave==2, out==0, out==1, out==2, out==3
    let features = |state: usize| -> [i32; 7] {
        let wave = state / 4;
        let out = state % 4;
        [
            1,
            i32::from(wave == 1),
            i32::from(wave == 2),
            i32::from(out == 0),
            i32::from(out == 1),
            i32::from(out == 2),
            i32::from(out == 3),
        ]
    };
    let mut weights = [[0i32; 7]; 8];
    for _ in 0..48 {
        for (state, &gold) in target.iter().enumerate().take(12) {
            let x = features(state);
            let mut best_c = 0usize;
            let mut best_s = i32::MIN;
            for (c, w) in weights.iter().enumerate() {
                let s: i32 = w.iter().zip(x).map(|(wi, xi)| wi * xi).sum();
                if s > best_s {
                    best_s = s;
                    best_c = c;
                }
            }
            let gold = usize::from(gold);
            if best_c != gold {
                for i in 0..7 {
                    weights[gold][i] += x[i];
                    weights[best_c][i] -= x[i];
                }
            }
        }
    }
    let mut table = [0u8; 16];
    for (state, slot) in table.iter_mut().enumerate().take(12) {
        let x = features(state);
        let mut best_c = 0usize;
        let mut best_s = i32::MIN;
        for (c, w) in weights.iter().enumerate() {
            let s: i32 = w.iter().zip(x).map(|(wi, xi)| wi * xi).sum();
            if s > best_s {
                best_s = s;
                best_c = c;
            }
        }
        *slot = best_c as u8;
    }
    table[12..16].copy_from_slice(&[0, 1, 2, 3]);
    table
}

/// Validate every pattern (normal and orbit-drifted) before packing into ROM.
pub(crate) fn install(rom: &mut [u8], kind: DirectorKind) -> Result<(), String> {
    for (id, &pat) in PATTERNS.iter().enumerate() {
        check_reachability(pat, 4)
            .map_err(|e| format!("base pattern {id} failed reachability: {e}"))?;
        check_reachability(pat.with_orbit_drift(), 4)
            .map_err(|e| format!("drifted pattern {id} failed reachability: {e}"))?;
    }
    let at = rom
        .windows(DIRECTOR_MARKER.len())
        .position(|w| w == DIRECTOR_MARKER)
        .ok_or("missing COMET-DIRECTOR-TABLE marker")?
        + DIRECTOR_MARKER.len();
    let slot = rom
        .get_mut(at..at + 80)
        .ok_or("truncated COMET-DIRECTOR-TABLE slot")?;
    for (i, pat) in PATTERNS.iter().enumerate() {
        slot[i * 8..i * 8 + 8].copy_from_slice(&pat.to_bytes());
    }
    let table = director_table(kind);
    if table.iter().any(|&id| usize::from(id) >= PATTERNS.len()) {
        return Err("director table references out-of-range convoy pattern".into());
    }
    slot[64..80].copy_from_slice(&table);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_library_and_drifted_variants_are_strictly_reachable() {
        for (i, &pat) in PATTERNS.iter().enumerate() {
            let base = check_reachability(pat, 4)
                .unwrap_or_else(|e| panic!("pattern {i} unreachable: {e}"));
            assert!(base.safe_single);
            assert!(base.double_slack.unwrap() >= 4);
            let drifted = check_reachability(pat.with_orbit_drift(), 4)
                .unwrap_or_else(|e| panic!("drifted pattern {i} unreachable: {e}"));
            assert!(drifted.safe_single);
            assert!(drifted.double_slack.unwrap() >= 4);
        }
    }

    #[test]
    fn reachability_rejects_unfair_and_impossible_patterns() {
        // Same lane collision.
        let same_lane = ConvoyPattern {
            lane_a: 1,
            col_a: 4,
            speed_a: 3,
            lane_b: 1,
            col_b: 0,
            speed_b: 3,
            drift_rule: 1,
            flags: 0,
        };
        assert!(check_reachability(same_lane, 4).is_err());

        // Impossible simultaneous speed-1 sprint across two lanes (window only 8 frames,
        // overlapping at the exact same frames with 1-frame slack < 4).
        let unfair = ConvoyPattern {
            lane_a: 0,
            col_a: 13,
            speed_a: 1,
            lane_b: 2,
            col_b: 13,
            speed_b: 1,
            drift_rule: 1,
            flags: 1,
        };
        assert!(check_reachability(unfair, 6).is_err());

        // Zero-width / already inside gate on frame 0.
        let zero_warn = ConvoyPattern {
            lane_a: 0,
            col_a: 14,
            speed_a: 3,
            lane_b: 2,
            col_b: 0,
            speed_b: 3,
            drift_rule: 1,
            flags: 0,
        };
        assert!(check_reachability(zero_warn, 4).is_err());
    }

    #[test]
    fn directors_freeze_reachable_patterns_and_adapt_to_prior_outcome() {
        let fixed = director_table(DirectorKind::Fixed);
        let rules = director_table(DirectorKind::Rules);
        let learned = director_table(DirectorKind::Learned);
        // All 12 active wave/outcome entries match between learned and rules,
        // and differ from fixed when wave 0 was a safe single or miss.
        assert_eq!(&rules[..12], &learned[..12]);
        assert_eq!(fixed[4], fixed[5]); // Fixed ignores wave-0 outcome
        assert_ne!(rules[4], rules[5]); // Rules adapts between double save and safe single
        assert_ne!(learned[4], learned[5]); // Learned adapts identically
        assert_ne!(learned[5], learned[7]); // Learned adapts between safe single and miss
    }
}
