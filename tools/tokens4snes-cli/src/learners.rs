//! Wave 17A (#151): Multiplication-free models and on-console learning.
//! - Bit-exact Rust + 65816 Tsetlin Machine (16 clauses x 16 literals over 8 percepts,
//!   4 actions, 256-byte TA state in SRAM, visible 16-bit Galois LFSR `$B400` as sole RNG).
//! - 200-event lesson log with context-dependent rules, reversal, unpraised no-op guard,
//!   readable rule export ("WHEN BELL AND NOT RAIN: FETCH KEY"), forget-me reset, and
//!   adaptation controls vs majority, recency, and authored baselines.
//! - Saturating n-gram counter + 4-nat clipped personal bias table (`[-2048, +2048]` Q9).
//! - Bit-sliced 16-lane Logic-Gate Network (4 layers x 16 parallel gates = 64 gates per
//!   16-bit word operation, zero multiplies) trained on the host and benchmarked against
//!   an equivalent 256-byte ROM lookup table on both Snes9x 1.63 and Mesen-S.
//!
//! 100% original Apache-2.0 Rust and 65816 code.

pub(crate) mod order;
pub(crate) mod receipt;

use crate::ref_model::crc16_ccitt;
use crate::{emu, flag_path, rombuild, sfc};
use std::path::Path;

const DATA_MARKER: &[u8] = b"T4S-LEARNERS-DATA\0";
const CANARY_VAL: u16 = 0xac35;
pub(crate) const LFSR_SEED: u16 = 0xace1;
const SRAM_8K: usize = 8 * 1024;
const BTN_SELECT: u16 = 1 << 2;

pub(crate) const PERCEPT_NAMES: [&str; 8] = [
    "BELL", "KEY", "CUP", "RAIN", "WHISTLE", "POINT_L", "POINT_R", "DUSK",
];
pub(crate) const ACTION_NAMES: [&str; 4] = ["FETCH KEY", "RING BELL", "HOP PERCH", "TILT CUP"];

/// Exact 16-clause x 16-literal (8 boolean percepts) x 4-action Tsetlin Machine (#151, #159).
/// Matches `src/bench_learners.s` and `examples/jackdaw/jackdaw.s` byte for byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TsetlinMachine {
    pub ta: [u8; 256], // 16 clauses x 16 literals in 1..=128; >= 65 included
    pub lfsr: u16,
    pub events: u16,
}

impl TsetlinMachine {
    pub(crate) fn new() -> Self {
        Self {
            ta: [64u8; 256],
            lfsr: LFSR_SEED,
            events: 0,
        }
    }

    pub(crate) fn forget_me(&mut self) {
        self.ta = [64u8; 256];
        self.lfsr = LFSR_SEED;
        self.events = 0;
    }

    pub(crate) fn next_lfsr(&mut self) -> u8 {
        let lsb = (self.lfsr & 1) != 0;
        self.lfsr >>= 1;
        if lsb {
            self.lfsr ^= 0xb400;
        }
        (self.lfsr & 0xff) as u8
    }

    pub(crate) fn unpack_lits(percepts: u8) -> [u8; 16] {
        let mut lits = [0u8; 16];
        for i in 0..8usize {
            let bit = (percepts >> i) & 1;
            lits[i] = bit;
            lits[8 + i] = 1 - bit;
        }
        lits
    }

    pub(crate) fn eval_detail(&self, percepts: u8) -> ([u8; 16], [u8; 16], [u8; 4], u8) {
        let lits = Self::unpack_lits(percepts);
        let mut fire = [0u8; 16];
        for (c, f_out) in fire.iter_mut().enumerate() {
            let mut f = 1u8;
            let base = c * 16;
            for (lit, &lv) in lits.iter().enumerate() {
                if self.ta[base + lit] >= 65 && lv == 0 {
                    f = 0;
                }
            }
            *f_out = f;
        }
        let mut votes = [0u8; 4];
        for (a, v_out) in votes.iter_mut().enumerate() {
            let b = a * 4;
            *v_out = 4u8
                .wrapping_add(fire[b])
                .wrapping_add(fire[b + 2])
                .wrapping_sub(fire[b + 1])
                .wrapping_sub(fire[b + 3]);
        }
        let mut best_v = votes[0];
        let mut best_a = 0u8;
        for (a, &v) in votes.iter().enumerate().skip(1) {
            if v > best_v {
                best_v = v;
                best_a = a as u8;
            }
        }
        (lits, fire, votes, best_a)
    }

    pub(crate) fn predict(&self, percepts: u8) -> u8 {
        self.eval_detail(percepts).3
    }

    fn update_one_clause(&mut self, c: usize, dir: i8, lits: &[u8; 16], fire: u8) {
        let base = c * 16;
        if dir > 0 {
            // Type I feedback
            if fire != 0 {
                for (lit, &lv) in lits.iter().enumerate() {
                    let r = self.next_lfsr();
                    if lv != 0 {
                        if r < 80 && self.ta[base + lit] < 128 {
                            self.ta[base + lit] += 1;
                        }
                    } else if r < 224 && self.ta[base + lit] > 1 {
                        self.ta[base + lit] -= 1;
                    }
                }
            } else {
                for lit in 0..16usize {
                    let r = self.next_lfsr();
                    if r < 160 && self.ta[base + lit] > 1 {
                        self.ta[base + lit] -= 1;
                    }
                }
            }
        } else if fire != 0 {
            // Type II feedback
            for (lit, &lv) in lits.iter().enumerate() {
                if lv == 0 && self.ta[base + lit] <= 64 {
                    self.ta[base + lit] += 1;
                }
            }
        }
    }

    /// Apply one deterministic update. `reward == 0` is a strict no-op
    /// (enforcing the #151 rule: never learn from unpraised output).
    pub(crate) fn update(&mut self, percepts: u8, action: u8, reward: i8) {
        if reward == 0 {
            return;
        }
        let (lits, fire, votes, _) = self.eval_detail(percepts);
        let act = usize::from(action & 3);
        if reward < 0 {
            if votes[act] > 2 {
                let base = act * 4;
                self.update_one_clause(base, -1, &lits, fire[base]);
                self.update_one_clause(base + 1, 1, &lits, fire[base + 1]);
                self.update_one_clause(base + 2, -1, &lits, fire[base + 2]);
                self.update_one_clause(base + 3, 1, &lits, fire[base + 3]);
            }
        } else {
            for (c, &cf) in fire.iter().enumerate() {
                let owner = c >> 2;
                if owner == act {
                    if votes[owner] >= 6 {
                        continue;
                    }
                } else if votes[owner] <= 2 {
                    continue;
                }
                let dir = if owner == act {
                    if (c & 1) == 0 { 1 } else { -1 }
                } else if (c & 1) == 0 {
                    -1
                } else {
                    1
                };
                self.update_one_clause(c, dir, &lits, cf);
            }
        }
        self.events = self.events.wrapping_add(1);
    }

    pub(crate) fn ta_crc16(&self) -> u16 {
        crc16_ccitt(&self.ta, 0xffff)
    }

    /// Export readable rules ("WHEN BELL AND NOT RAIN: FETCH KEY") for positive clauses (#151, #159).
    pub(crate) fn readable_rules(&self) -> Vec<String> {
        let mut rules = Vec::new();
        for (a, &act_name) in ACTION_NAMES.iter().enumerate() {
            for sub in [0usize, 2] {
                let c = a * 4 + sub;
                let base = c * 16;
                let mut terms = Vec::new();
                for lit in 0..16usize {
                    if self.ta[base + lit] >= 65 {
                        if lit < 8 {
                            terms.push(PERCEPT_NAMES[lit].to_string());
                        } else {
                            terms.push(format!("NOT {}", PERCEPT_NAMES[lit - 8]));
                        }
                    }
                }
                if !terms.is_empty() {
                    rules.push(format!("WHEN {}: {}", terms.join(" AND "), act_name));
                }
            }
        }
        rules
    }
}

/// Lesson event: `[percepts_u8, action_u8, reward_i8]`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LessonEvent {
    pub percepts: u8,
    pub action: u8,
    pub reward: i8,
}

/// Canonical 200-event lesson log (#151, #159):
/// - Events 0..119: teach 4 context-dependent rules with varying distractor bits:
///   (BELL & !RAIN) -> FETCH KEY (0);
///   (BELL & RAIN)  -> TILT CUP (3);
///   (!BELL & WHISTLE) -> RING BELL (1);
///   (!BELL & !WHISTLE) -> HOP PERCH (2).
///   Includes 9 unpraised probes, at every thirteenth observation.
/// - Events 120..199: mid-session reversal! Discourage FETCH KEY on (BELL & !RAIN)
///   and teach RING BELL (1) instead, verifying real online unlearning & relearning.
pub(crate) fn canonical_200_lesson_log() -> Vec<LessonEvent> {
    let mut out = Vec::with_capacity(200);
    for i in 0..200u16 {
        // Vary 5 distractor bits (KEY, CUP, POINT_L, POINT_R, DUSK) independently of kind = i % 4
        // with fast uniform mixing so every distractor bit toggles within the first few lessons!
        let q = i / 4;
        let mix = q.wrapping_mul(19).wrapping_add(7);
        let d = (((mix & 1) << 1)
            | (((mix >> 1) & 1) << 2)
            | (((mix >> 2) & 1) << 5)
            | (((mix >> 3) & 1) << 6)
            | (((mix >> 4) & 1) << 7)) as u8;
        if i < 120 {
            let kind = i % 4;
            let (base_p, act) = match kind {
                0 => (0x01u8, 0u8), // BELL=1, RAIN=0 -> FETCH KEY
                1 => (0x09u8, 3u8), // BELL=1, RAIN=1 -> TILT CUP
                2 => (0x10u8, 1u8), // BELL=0, WHISTLE=1 -> RING BELL
                _ => (0x00u8, 2u8), // BELL=0, WHISTLE=0 -> HOP PERCH
            };
            // Every 13th event is an unpraised observation (reward = 0 -> strict no-op!)
            let rew = if i % 13 == 12 { 0i8 } else { 1i8 };
            out.push(LessonEvent {
                percepts: base_p | d,
                action: act,
                reward: rew,
            });
        } else {
            // Reversal phase: (BELL & !RAIN) -> discourage FETCH KEY (0), praise RING BELL (1)
            let p = 0x01u8 | d;
            if i < 132 {
                out.push(LessonEvent {
                    percepts: p,
                    action: 0,
                    reward: -1,
                });
            } else if i.is_multiple_of(2) {
                out.push(LessonEvent {
                    percepts: p,
                    action: 1,
                    reward: 1,
                });
            } else {
                // Keep (BELL & RAIN) -> TILT CUP intact so reversal stays context-specific!
                out.push(LessonEvent {
                    percepts: 0x09u8 | d,
                    action: 3,
                    reward: 1,
                });
            }
        }
    }
    out
}

/// Saturating n-gram counter + clipped 4-nat (`[-2048, +2048]` Q9) personal bias table (#151).
pub(crate) struct PersonalBiasTable {
    pub ngram_counts: [u8; 16], // saturating 0..=15
    pub bias_q9: [i16; 16],     // strictly clamped to [-2048, +2048] (<= 4 nats)
}

impl PersonalBiasTable {
    pub(crate) const MAX_BIAS_Q9: i16 = 2048; // 4.0 nats in Q9

    pub(crate) fn new() -> Self {
        Self {
            ngram_counts: [0; 16],
            bias_q9: [0; 16],
        }
    }

    pub(crate) fn record_human_choice(&mut self, ctx: usize, delta_q9: i16, from_model: bool) {
        if from_model || ctx >= 16 {
            return; // Rule (#151): never learn from the model's own output!
        }
        self.ngram_counts[ctx] = self.ngram_counts[ctx].saturating_add(1).min(15);
        let next = i32::from(self.bias_q9[ctx]) + i32::from(delta_q9);
        self.bias_q9[ctx] = next.clamp(
            -i32::from(Self::MAX_BIAS_Q9),
            i32::from(Self::MAX_BIAS_Q9),
        ) as i16;
    }
}

/// Bit-sliced 16-lane Logic-Gate Network (4 layers x 16 parallel gates = 64 gates, #151).
/// Every layer applies ONE uniform 16-bit word operation across all 16 lanes in parallel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GateLayer {
    pub rot_b: u8,   // 0..15 cyclic left rotation
    pub gate_op: u8, // 0=AND, 1=OR, 2=XOR, 3=XNOR, 4=NAND, 5=NOR, 6=A&!B, 7=!A&B
    pub c_mask: u16, // per-lane polarity mask
}

#[derive(Clone, Debug)]
pub(crate) struct BitSlicedGateNet {
    pub layers: [GateLayer; 4],
}

impl BitSlicedGateNet {
    pub(crate) fn eval(&self, state: u8) -> (u8, u16) {
        let mut w = (u16::from(state) << 8) | u16::from(state);
        for l in &self.layers {
            let b = w.rotate_left(u32::from(l.rot_b & 15));
            let res = match l.gate_op & 7 {
                0 => w & b,
                1 => w | b,
                2 => w ^ b,
                3 => !(w ^ b),
                4 => !(w & b),
                5 => !(w | b),
                6 => w & !b,
                _ => !w & b,
            };
            w = res ^ l.c_mask;
        }
        let votes = [
            (w & 0x000f).count_ones() as u8,
            ((w >> 4) & 0x000f).count_ones() as u8,
            ((w >> 8) & 0x000f).count_ones() as u8,
            ((w >> 12) & 0x000f).count_ones() as u8,
        ];
        let mut best_v = votes[0];
        let mut best_a = 0u8;
        for (a, &v) in votes.iter().enumerate().skip(1) {
            if v > best_v {
                best_v = v;
                best_a = a as u8;
            }
        }
        (best_a, w)
    }

    pub(crate) fn pack_bytes(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        for (i, l) in self.layers.iter().enumerate() {
            out[i * 4] = l.rot_b & 15;
            out[i * 4 + 1] = l.gate_op & 7;
            out[i * 4 + 2..i * 4 + 4].copy_from_slice(&l.c_mask.to_le_bytes());
        }
        out
    }

    /// Host integer discrete trainer (#151): optimizes a 4-layer x 16-lane (64-gate)
    /// bit-sliced network against an 8-bit -> 4-action decision target table (`target[256]`)
    /// using deterministic coordinate descent over (rot_b, gate_op, c_mask).
    pub(crate) fn train_for_table(target: &[u8; 256]) -> (Self, usize) {
        let mut net = Self {
            layers: [
                GateLayer { rot_b: 1, gate_op: 2, c_mask: 0x0f0f },
                GateLayer { rot_b: 3, gate_op: 0, c_mask: 0x3333 },
                GateLayer { rot_b: 5, gate_op: 1, c_mask: 0x5555 },
                GateLayer { rot_b: 7, gate_op: 2, c_mask: 0xa55a },
            ],
        };
        let score = |n: &Self| -> usize {
            (0..256usize)
                .filter(|&s| n.eval(s as u8).0 == target[s])
                .count()
        };
        let mut best = score(&net);
        let masks: [u16; 8] = [
            0x0000, 0x00ff, 0x0f0f, 0x3333, 0x5555, 0xa55a, 0xf00f, 0xffff,
        ];
        for _pass in 0..2 {
            for li in 0..4usize {
                let orig = net.layers[li];
                let mut best_layer = orig;
                for rot in [1u8, 2, 3, 5, 7, 9, 11] {
                    for op in 0..8u8 {
                        for &cm in &masks {
                            net.layers[li] = GateLayer {
                                rot_b: rot,
                                gate_op: op,
                                c_mask: cm,
                            };
                            let sc = score(&net);
                            if sc > best {
                                best = sc;
                                best_layer = net.layers[li];
                            }
                        }
                    }
                }
                net.layers[li] = best_layer;
            }
        }
        (net, best)
    }
}

/// Adaptation controls (#151): compare Tsetlin vs majority, recency, and authored policies
/// on the context-dependent phase before reversal (events 80..119). Host only and prequential:
/// each event is predicted, then learned from, so nothing is held out. The log cycles its four
/// actions round-robin, so the recency and majority baselines fail by construction.
pub(crate) fn run_adaptation_controls(events: &[LessonEvent]) -> (usize, usize, usize, usize) {
    let mut tm = TsetlinMachine::new();
    let mut counts = [0u32; 4];
    let mut last_act = 0u8;
    let (mut tm_ok, mut maj_ok, mut rec_ok, mut auth_ok) = (0usize, 0usize, 0usize, 0usize);

    for (idx, &ev) in events.iter().take(120).enumerate() {
        let pred_tm = tm.predict(ev.percepts);
        let pred_maj = counts
            .iter()
            .enumerate()
            .max_by_key(|&(_, &c)| c)
            .map(|(a, _)| a as u8)
            .unwrap_or(0);
        let pred_rec = last_act;
        let pred_auth = match (ev.percepts & 0x01 != 0, ev.percepts & 0x08 != 0, ev.percepts & 0x10 != 0) {
            (true, false, _) => 0,
            (true, true, _) => 3,
            (false, _, true) => 1,
            (false, _, false) => 2,
        };
        if idx >= 80 {
            if pred_tm == ev.action {
                tm_ok += 1;
            }
            if pred_maj == ev.action {
                maj_ok += 1;
            }
            if pred_rec == ev.action {
                rec_ok += 1;
            }
            if pred_auth == ev.action {
                auth_ok += 1;
            }
        }
        tm.update(ev.percepts, ev.action, ev.reward);
        if ev.reward > 0 {
            counts[usize::from(ev.action & 3)] += 1;
            last_act = ev.action;
        }
    }
    (tm_ok, maj_ok, rec_ok, auth_ok)
}

fn build_learners_rom(
    repo: &Path,
    events: &[LessonEvent],
    gate_net: &BitSlicedGateNet,
    probes: &[u8; 16],
    rom_table: &[u8; 256],
) -> Result<Vec<u8>, String> {
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_learners.s",
        &[],
        DATA_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(DATA_MARKER.len())
        .position(|w| w == DATA_MARKER)
        .ok_or("missing T4S-LEARNERS-DATA marker")?;
    let mut off = at + DATA_MARKER.len();
    rom[off..off + 2].copy_from_slice(&(events.len() as u16).to_le_bytes());
    off += 2;
    for ev in events {
        rom[off] = ev.percepts;
        rom[off + 1] = ev.action;
        rom[off + 2] = ev.reward as u8;
        off += 3;
    }
    off = at + DATA_MARKER.len() + 2 + 600;
    rom[off..off + 16].copy_from_slice(&gate_net.pack_bytes());
    off += 16;
    rom[off..off + 16].copy_from_slice(probes);
    off += 16;
    rom[off..off + 256].copy_from_slice(rom_table);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Dual-core check `learners-check --core <libretro.so>` (#151):
/// verifies byte-exact 200-event Tsetlin SRAM training parity, readable rules,
/// adaptation controls, forget-me reset, 4-nat bias clipping, and bit-sliced
/// 64-gate logic-gate network vs 256-byte ROM table on Snes9x 1.63 and Mesen-S.
/// Train the gate network, pick the probes and build the cartridge
/// `learners-check` replays.
fn build_check_rom(
    repo: &Path,
    events: &[LessonEvent],
) -> Result<(Vec<u8>, BitSlicedGateNet, usize, [u8; 16]), String> {
    // Train bit-sliced 16-lane Logic-Gate Network (64 gates) and build matching 256-byte ROM table!
    let mut target_table = [0u8; 256];
    for (s, slot) in target_table.iter_mut().enumerate() {
        let p = s as u8;
        *slot = match (p & 1 != 0, p & 8 != 0, p & 16 != 0) {
            (true, false, _) => 0,
            (true, true, _) => 3,
            (false, _, true) => 1,
            (false, _, false) => 2,
        };
    }
    let (gate_net, gate_train_acc) = BitSlicedGateNet::train_for_table(&target_table);
    let mut exact_gate_table = [0u8; 256];
    for (s, slot) in exact_gate_table.iter_mut().enumerate() {
        *slot = gate_net.eval(s as u8).0;
    }
    let probes: [u8; 16] = [
        0x00, 0x01, 0x09, 0x10, 0x11, 0x19, 0x21, 0x49, 0x50, 0x81, 0x89, 0x90, 0xa5, 0xc3, 0xe1,
        0xff,
    ];

    let rom = build_learners_rom(repo, events, &gate_net, &probes, &exact_gate_table)?;
    Ok((rom, gate_net, gate_train_acc, probes))
}

/// Labelled SHA-256 digest of the cartridge `learners-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let (rom, ..) = build_check_rom(repo, &canonical_200_lesson_log())?;
    Ok(vec![("bench_learners".to_string(), sfc::sha256_hex(&rom))])
}

fn verify_trace(w: &[u8], sram: &[u8], tm_ref: &TsetlinMachine, want_trace: [u8; 200]) -> Result<u16, String> {
    if u16::from_le_bytes([w[0x01b0], w[0x01b1]]) != CANARY_VAL || w[0x0200] != 1 {
        return Err(format!(
            "learners-check did not finish cleanly: done={} canary=${:04x}",
            w[0x0200],
            u16::from_le_bytes([w[0x01b0], w[0x01b1]])
        ));
    }
    receipt::verify(sram, tm_ref)?;
    let got_lfsr = u16::from_le_bytes([w[0x0204], w[0x0205]]);
    let got_crc = u16::from_le_bytes([w[0x0206], w[0x0207]]);
    let want_crc = tm_ref.ta_crc16();
    if got_lfsr != tm_ref.lfsr
        || got_crc != want_crc
        || w[0x0300..0x0400] != tm_ref.ta
        || w[0x0400..0x0400 + 200] != want_trace
    {
        return Err(format!(
            "Tsetlin 200-event training parity mismatch: lfsr=${got_lfsr:04x} (want ${:04x}) crc=${got_crc:04x} (want ${want_crc:04x})",
            tm_ref.lfsr
        ));
    }
    Ok(want_crc)
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("learners-check requires --core <libretro.so>")?;

    let events = canonical_200_lesson_log();
    let (tm_ok, maj_ok, rec_ok, auth_ok) = run_adaptation_controls(&events);
    if tm_ok < 36 || tm_ok <= maj_ok || tm_ok <= rec_ok || auth_ok != 40 {
        return Err(format!(
            "Tsetlin adaptation control failed: tm={tm_ok}/40 maj={maj_ok}/40 rec={rec_ok}/40 auth={auth_ok}/40"
        ));
    }

    // Run Rust reference on all 200 events and capture pre-reversal readable rule + final SRAM bytes!
    let mut tm_ref = TsetlinMachine::new();
    let mut want_trace = [0u8; 200];
    let mut pre_rev_rules = Vec::new();
    for (i, &ev) in events.iter().enumerate() {
        want_trace[i] = tm_ref.predict(ev.percepts);
        tm_ref.update(ev.percepts, ev.action, ev.reward);
        if i == 119 {
            pre_rev_rules = tm_ref.readable_rules();
            if tm_ref.predict(0x01) != 0 || tm_ref.predict(0x09) != 3 {
                return Err("Tsetlin failed to learn BELL&!RAIN->FETCH KEY and BELL&RAIN->TILT CUP".into());
            }
        }
    }
    if !pre_rev_rules
        .iter()
        .any(|r| r.contains("BELL") && r.contains("NOT RAIN") && r.ends_with("FETCH KEY"))
    {
        return Err(format!("readable rule export missing BELL & NOT RAIN: {pre_rev_rules:?}"));
    }
    // Verify reversal actually flipped (BELL & !RAIN) from FETCH KEY (0) -> RING BELL (1) while keeping (BELL & RAIN) -> TILT CUP (3)!
    if tm_ref.predict(0x01) != 1 || tm_ref.predict(0x09) != 3 {
        return Err(format!(
            "Tsetlin mid-session reversal failed: p=0x01->{} p=0x09->{}",
            tm_ref.predict(0x01),
            tm_ref.predict(0x09)
        ));
    }

    // Verify 4-nat personal bias clip & never-learn-from-model-output rule (#151)
    let mut pb = PersonalBiasTable::new();
    pb.record_human_choice(0, 500, true); // model output -> MUST be ignored!
    if pb.ngram_counts[0] != 0 || pb.bias_q9[0] != 0 {
        return Err("PersonalBiasTable violated never-learn-from-model-output rule".into());
    }
    for _ in 0..20 {
        pb.record_human_choice(0, 500, false);
    }
    if pb.ngram_counts[0] != 15 || pb.bias_q9[0] != PersonalBiasTable::MAX_BIAS_Q9 {
        return Err("PersonalBiasTable failed 4-nat clip or saturating count bound".into());
    }

    let (rom, gate_net, gate_train_acc, probes) = build_check_rom(repo, &events)?;

    // 1. Live 65816 200-event training parity run into 8 KiB battery SRAM!
    let mut sram = vec![0xffu8; SRAM_8K];
    let run = emu::drive_battery(&core, &rom, 240, |_| 0, &mut sram)?;
    let w = run.wram_prefix(0x0500)?;
    let want_crc = verify_trace(w, &sram, &tm_ref, want_trace)?;

    // Verify Bit-Sliced Gate Network T0 exact output + scanline budget vs ROM table!
    let g_sl0 = u16::from_le_bytes([w[0x0208], w[0x0209]]);
    let g_sl1 = u16::from_le_bytes([w[0x020a], w[0x020b]]);
    let t_sl0 = u16::from_le_bytes([w[0x020c], w[0x020d]]);
    let t_sl1 = u16::from_le_bytes([w[0x020e], w[0x020f]]);
    let gate_lines = (g_sl1 + 262 - g_sl0) % 262;
    let tab_lines = (t_sl1 + 262 - t_sl0) % 262;
    if w[0x0210] != 16 || gate_lines > 120 {
        return Err(format!(
            "GateNet parity/budget failed: match={}/16 gate_lines={gate_lines} tab_lines={tab_lines}",
            w[0x0210]
        ));
    }
    for (pi, &st) in probes.iter().enumerate() {
        let (want_a, want_w) = gate_net.eval(st);
        let got_a = w[0x0240 + pi];
        let got_w = u16::from_le_bytes([w[0x0260 + pi * 2], w[0x0261 + pi * 2]]);
        if got_a != want_a || got_w != want_w || w[0x0250 + pi] != want_a {
            return Err(format!(
                "GateNet probe {pi} (state ${st:02x}) mismatch: got a={got_a} w=${got_w:04x} vs want a={want_a} w=${want_w:04x}"
            ));
        }
    }

    // 2. Forget-me reset run (hold SELECT at boot) -> exact clean-slate TA=64 & LFSR=$ACE1 in SRAM!
    let mut sram_fg = sram.clone();
    let run_fg = emu::drive_battery(&core, &rom, 240, |_| BTN_SELECT, &mut sram_fg)?;
    let w_fg = run_fg.wram_prefix(0x0400)?;
    let mut clean_tm = TsetlinMachine::new();
    clean_tm.forget_me();
    if w_fg[0x0201] != 1
        || u16::from_le_bytes([w_fg[0x0204], w_fg[0x0205]]) != LFSR_SEED
        || sram_fg[0..256] != clean_tm.ta
    {
        return Err("Tsetlin forget-me reset did not restore clean-slate SRAM".into());
    }

    Ok(format!(
        "learners-check {} OK (200-event Tsetlin training parity T0 exact in SRAM, CRC ${want_crc:04x}, LFSR ${:04x}, host, prequential, round-robin schedule; baselines fail by construction: tm={tm_ok}/40 vs maj={maj_ok}/40 rec={rec_ok}/40, reversal OK, forget-me OK, 64-gate bit-sliced net 16/16 T0 exact in {gate_lines} scanlines vs {tab_lines} table, train={gate_train_acc}/256)",
        &sfc::sha256_hex(&rom)[..12],
        tm_ref.lfsr
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsetlin_learns_context_reverses_exports_rules_and_beats_baselines() {
        let events = canonical_200_lesson_log();
        let (tm_ok, maj_ok, rec_ok, auth_ok) = run_adaptation_controls(&events);
        assert_eq!(auth_ok, 40);
        assert!(tm_ok >= 36, "tm_ok={tm_ok}");
        assert!(tm_ok > maj_ok && tm_ok > rec_ok);

        let mut tm = TsetlinMachine::new();
        for (i, &ev) in events.iter().enumerate() {
            tm.update(ev.percepts, ev.action, ev.reward);
            if i == 119 {
                let rules = tm.readable_rules();
                assert!(
                    rules
                        .iter()
                        .any(|r| r.contains("BELL") && r.contains("NOT RAIN") && r.ends_with("FETCH KEY")),
                    "rules={rules:?}"
                );
            }
        }
        assert_eq!(tm.predict(0x01), 1); // reversed to RING BELL
        assert_eq!(tm.predict(0x09), 3); // preserved TILT CUP
        tm.forget_me();
        assert_eq!(tm.ta, [64u8; 256]);
        assert_eq!(tm.lfsr, LFSR_SEED);
    }
}
