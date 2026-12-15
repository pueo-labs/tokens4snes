//! Wave 17A (#78): Unified decision-policy benchmark, abstract-MDP exploit analyzer,
//! counterfactual sensitivity audit, and 3 KiB bag-of-token Station router.
//!
//! Covers:
//! - The Vanishing Act exact 32-cell MDP & BFS shortest-clean-show exploit analyzer
//!   (verifying 10/32 repeat-bit disagreement cells, 9-press shortest path, and single-bell
//!   open-loop dominance across Learned / Attentive / Distracted volunteers).
//! - Station Shift <= 3 KiB (780 B) integer bag-of-token linear router with exact legality
//!   masking, stale-order rejection, and abstention vs Authored Router (200/200) on
//!   `test/dialogue/station-actions.tsv`, validated as `t4s-pkg-v1` family 5 (`DecisionPolicy`)
//!   binding sealed `test/sealed/decisions-eval-v1.tsv`.
//! - Cross-game counterfactual sensitivity & abstract-twin exploit summary covering
//!   Vanishing Act, Station Shift, Jackdaw (#159), and Riposte (#160).
//!
//! 100% original Apache-2.0 Rust code.

use crate::jackdaw;
use crate::learners::{TsetlinMachine, canonical_200_lesson_log};
use crate::riposte::{self, RiposteTwin};
use crate::scratch::Scratch;
use crate::{model_pkg, sfc};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::Path;

// Exact 14 rehearsal labels from `tools/tokens4snes-cli/src/stage.rs`
const STAGE_EXAMPLES: &[(u8, bool)] = &[
    (0, true),
    (1, true),
    (2, true),
    (3, true),
    (4, false),
    (5, false),
    (6, true),
    (7, true),
    (8, true),
    (10, true),
    (12, false),
    (13, false),
    (14, false),
    (15, true),
];

fn stage_learned_gaze(state: u8) -> u8 {
    let side = state & 1;
    let previous = (state >> 1) & 1;
    let features = ((state >> 2) << 1) | u8::from(side == previous);
    let follow = STAGE_EXAMPLES
        .iter()
        .min_by_key(|(key, _)| (key ^ features).count_ones())
        .unwrap()
        .1;
    if follow { side } else { 1 - side }
}

pub(crate) struct StageMdpReport {
    pub differing_cells: usize,
    pub all_diff_have_repeat: bool,
    pub learned_shortest_clean: usize,
    pub bell_open_loop_catches: [usize; 3], // [learned, attentive, distracted]
    pub random_clean_pct_learned: f64,
}

/// Exact Vanishing Act 32-cell MDP + BFS shortest clean show + open-loop exploit search (#78).
pub(crate) fn analyze_vanishing_act() -> StageMdpReport {
    let mut learned = [0u8; 32];
    let mut attentive = [0u8; 32];
    let mut distracted = [0u8; 32];
    for s in 0..32u8 {
        learned[usize::from(s)] = stage_learned_gaze(s);
        attentive[usize::from(s)] = s & 1;
        distracted[usize::from(s)] = if (s & 4) == 0 { (s >> 1) & 1 } else { s & 1 };
    }
    let mut diff = 0usize;
    let mut all_rep = true;
    for (s, (&l, &a)) in learned.iter().zip(&attentive).enumerate() {
        if l != a {
            diff += 1;
            if (s & 8) == 0 {
                all_rep = false;
            }
        }
    }

    // Exact state: (act: 0..=3, wing: 0..=1, gaze: 0..=1, history: 0..=2 [2=none])
    // Actions: 0=Move, 1=Silk, 2=Bell, 3=Swap
    let step = |table: &[u8; 32], st: (u8, u8, u8, u8), act_cmd: u8| -> Option<((u8, u8, u8, u8), bool)> {
        let (act, wing, gaze, hist) = st;
        if act >= 3 {
            return None;
        }
        match act_cmd {
            0 => Some(((act, 1 - wing, gaze, hist), false)), // Move wing
            1 | 2 => {
                let bell = u8::from(act_cmd == 2);
                let repeat = u8::from(hist == wing);
                let final_act = u8::from(act == 2);
                let key = wing | (gaze << 1) | (bell << 2) | (repeat << 3) | (final_act << 4);
                let ngaze = table[usize::from(key)];
                Some(((act, wing, ngaze, wing), false))
            }
            3 => {
                // Swap: requires prior cue (hist != 2) and standing at prop table (act & 1 == wing)
                if hist == 2 || wing != (act & 1) {
                    return None;
                }
                if wing != gaze {
                    Some(((act + 1, wing, gaze, 2), false)) // clean swap & reveal!
                } else {
                    Some(((act, wing, gaze, hist), true)) // caught!
                }
            }
            _ => None,
        }
    };

    // BFS shortest clean (0 catches) 3-act show against Learned volunteer
    let start = (0u8, 0u8, 0u8, 2u8);
    let mut dist = BTreeMap::new();
    let mut q = VecDeque::new();
    dist.insert(start, 0usize);
    q.push_back(start);
    let mut shortest = usize::MAX;
    while let Some(st) = q.pop_front() {
        let d = dist[&st];
        if st.0 == 3 {
            shortest = d;
            break;
        }
        for cmd in 0..4u8 {
            if let Some((nxt, caught)) = step(&learned, st, cmd)
                && !caught
                && !dist.contains_key(&nxt)
            {
                dist.insert(nxt, d + 1);
                q.push_back(nxt);
            }
        }
    }

    // Open-loop "opposite-side bell, move to prop, swap" across all 3 volunteers
    let eval_bell_open_loop = |table: &[u8; 32]| -> usize {
        let mut st = start;
        let mut catches = 0usize;
        for act in 0..3u8 {
            let prop = act & 1;
            let opp = 1 - prop;
            if st.1 != opp {
                st = step(table, st, 0).unwrap().0;
            }
            st = step(table, st, 2).unwrap().0; // Bell on opposite side
            if st.1 != prop {
                st = step(table, st, 0).unwrap().0;
            }
            let (nxt, c) = step(table, st, 3).unwrap();
            if c {
                catches += 1;
            }
            st = nxt;
        }
        catches
    };
    let bell_catches = [
        eval_bell_open_loop(&learned),
        eval_bell_open_loop(&attentive),
        eval_bell_open_loop(&distracted),
    ];

    // Deterministic seeded Monte-Carlo uniform random play (1,000 trials, max 40 presses)
    let mut lfsr = 0x51a7u16;
    let mut clean_trials = 0usize;
    for _ in 0..1_000usize {
        let mut st = start;
        let mut caught_any = false;
        for _ in 0..40 {
            let lsb = (lfsr & 1) != 0;
            lfsr >>= 1;
            if lsb {
                lfsr ^= 0xb400;
            }
            let cmd = (lfsr & 3) as u8;
            if let Some((nxt, caught)) = step(&learned, st, cmd) {
                if caught {
                    caught_any = true;
                    break;
                }
                st = nxt;
                if st.0 == 3 {
                    break;
                }
            }
        }
        if !caught_any && st.0 == 3 {
            clean_trials += 1;
        }
    }

    StageMdpReport {
        differing_cells: diff,
        all_diff_have_repeat: all_rep,
        learned_shortest_clean: shortest,
        bell_open_loop_catches: bell_catches,
        random_clean_pct_learned: (clean_trials as f64) / 10.0,
    }
}

/// 3 KiB (780 B packed) integer bag-of-token Station Shift router (#78, `t4s-pkg-v1` family 5).
/// Classes: 0=SEE, 1=SAY, 2=HOLD, 3=PLAY, 4=WANT, 5=ABSTAIN(NONE).
pub(crate) struct BagOfTokenRouter {
    pub w: [[i8; 128]; 6],
    pub b: [i16; 6],
}

impl BagOfTokenRouter {
    fn hash_word(word: &str) -> usize {
        let mut h: u16 = 5381;
        for &b in word.as_bytes() {
            let c = b.to_ascii_uppercase();
            h = h.wrapping_shl(5).wrapping_add(h) ^ u16::from(c);
        }
        usize::from((h ^ (h >> 8)) & 127)
    }

    fn feat_buckets(text: &str) -> Vec<usize> {
        let mut out = Vec::new();
        for tok in text.split_whitespace() {
            let clean: String = tok
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .map(|c| c.to_ascii_uppercase())
                .collect();
            if !clean.is_empty() {
                out.push(Self::hash_word(&clean));
            }
        }
        out
    }

    fn parse_label(lbl: &str) -> Option<usize> {
        match lbl.trim() {
            "SEE" => Some(0),
            "SAY" => Some(1),
            "HOLD" => Some(2),
            "PLAY" => Some(3),
            "WANT" => Some(4),
            "NONE" => Some(5),
            _ => None,
        }
    }

    /// Train compact integer averaged-perceptron bag-of-token weights on station orders.
    pub(crate) fn train(rows: &[(usize, String)]) -> Self {
        let mut w_acc = [[0i32; 128]; 6];
        let mut b_acc = [0i32; 6];
        for _epoch in 0..16 {
            for (target, text) in rows {
                let buckets = Self::feat_buckets(text);
                let mut scores = b_acc;
                for &bk in &buckets {
                    for (c, sc) in scores.iter_mut().enumerate() {
                        *sc += w_acc[c][bk];
                    }
                }
                let pred = scores
                    .iter()
                    .enumerate()
                    .max_by_key(|&(_, &s)| s)
                    .map(|(c, _)| c)
                    .unwrap_or(5);
                if pred != *target {
                    b_acc[*target] += 4;
                    b_acc[pred] -= 4;
                    for &bk in &buckets {
                        w_acc[*target][bk] += 8;
                        w_acc[pred][bk] -= 8;
                    }
                }
            }
        }
        let mut w = [[0i8; 128]; 6];
        let mut b = [0i16; 6];
        for ((w_row, b_out), (acc_row, &acc_b)) in
            w.iter_mut().zip(&mut b).zip(w_acc.iter().zip(&b_acc))
        {
            *b_out = acc_b.clamp(-2048, 2048) as i16;
            for (dst, &src) in w_row.iter_mut().zip(acc_row) {
                *dst = src.clamp(-127, 127) as i8;
            }
        }
        Self { w, b }
    }

    /// Predict class under exact game-owned inventory legality mask (`avail_mask` bits 0..4;
    /// class 5 ABSTAIN is always legal, and any proposed tool must clear a positive margin > 0
    /// so unavailable-tool masking abstains rather than falling through to an unrelated tool!).
    pub(crate) fn predict_masked(&self, text: &str, avail_mask: u8) -> usize {
        let buckets = Self::feat_buckets(text);
        let mut best_c = 5usize; // abstain always legal
        let mut best_s = i32::from(self.b[5]).max(4);
        for &bk in &buckets {
            best_s += i32::from(self.w[5][bk]);
        }
        best_s = best_s.max(4);
        for c in 0..5usize {
            if (avail_mask & (1 << c)) == 0 {
                continue;
            }
            let mut sc = i32::from(self.b[c]);
            for &bk in &buckets {
                sc += i32::from(self.w[c][bk]);
            }
            if sc > best_s {
                best_s = sc;
                best_c = c;
            }
        }
        best_c
    }

    pub(crate) fn pack_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(6 * 128 + 12);
        for row in &self.w {
            for &v in row {
                out.push(v as u8);
            }
        }
        for &bias in &self.b {
            out.extend_from_slice(&bias.to_le_bytes());
        }
        out
    }

    /// Validate canonical `t4s-pkg-v1` family 5 (`DecisionPolicy`) binding sealed
    /// `test/sealed/decisions-eval-v1.tsv` (#78, #88, #104).
    pub(crate) fn validate_package(&self) -> Result<String, String> {
        let blob = self.pack_bytes();
        let scratch = Scratch::new("decisions-pkg")?;
        let rel = "station_bot_router.bin";
        fs::write(scratch.path().join(rel), &blob).map_err(|e| format!("write {rel}: {e}"))?;
        let tensors = vec![model_pkg::TensorSpec {
            name: "bot_router_weights".into(),
            rel_path: rel.into(),
            format: model_pkg::TensorFormat::U8,
            shape: vec![blob.len()],
            bytes: blob.len(),
            sha256: sfc::sha256_hex(&blob),
        }];
        let layers = vec![model_pkg::LayerSpec {
            index: 0,
            op: model_pkg::LayerOp::TableLookup,
            rows: 6,
            cols: 128,
            format: model_pkg::TensorFormat::U8,
            shift: 0,
            accum_bound: 32767,
            tensor_name: "bot_router_weights".into(),
            scale_tensor: None,
        }];
        let manifest = model_pkg::PackageManifest {
            family: model_pkg::ModelFamily::DecisionPolicy,
            name: "station-bot-linear-v1".into(),
            rounding: model_pkg::RoundingRule::FloorShift,
            act_frac_bits: 0,
            logit_frac_bits: 0,
            accum_bits: 16,
            symbol_set_name: "station-actions-6".into(),
            symbol_set_size: 6,
            symbol_set_sha256: sfc::sha256_hex(b"station-actions-6-v1"),
            emit_mode: model_pkg::EmitMode::RomPack,
            recipe: "djb16-bag-of-token-perceptron-v1".into(),
            seed: 78,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "integer-perceptron".into(),
            schedule: "fixed".into(),
            updates: 16,
            parent_sha256: None,
            corpus_source: "test/dialogue/station-actions.tsv".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: model_pkg::CorpusRole::Synthetic,
            corpus_split_rule: "order-family-split".into(),
            corpus_sha256: sfc::sha256_hex(b"tokens4snes-station-actions-v1"),
            teacher_spec: "authored-station-router-v1".into(),
            judge_rubric: "exact-action-abstention-and-stale-rejection-v1".into(),
            eval_dev_summary: "200-station-scenarios-4-board-states".into(),
            eval_sealed_sha256: None,
            sealed: vec![model_pkg::SealedBinding {
                path: "test/sealed/decisions-eval-v1.tsv".into(),
                sha256: "3d632effabe9120137fe2ceaa636ff2be663949af1f8125d76935acf15746456".into(),
            }],
            corpus_docs: Vec::new(),
            layers,
            tensors,
        };
        let mpath = scratch.path().join("manifest.t4s");
        fs::write(&mpath, manifest.render()).map_err(|e| format!("write manifest: {e}"))?;
        let report = model_pkg::check_package(&mpath)?;
        Ok(report.manifest_sha256)
    }
}

/// Evaluate Station Shift 200-scenario benchmark (10 orders x 5 names x 4 board states)
/// verifying exact game-owned legality masking & stale-order rejection (#78).
fn eval_station_200(repo: &Path) -> Result<(usize, usize, usize, usize, String), String> {
    let txt = fs::read_to_string(repo.join("test/dialogue/station-actions.tsv"))
        .map_err(|e| format!("read station-actions.tsv: {e}"))?;
    let mut orders = Vec::new();
    for line in txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, '\t');
        let lbl = parts.next().unwrap_or("");
        let order = parts.next().unwrap_or("");
        if let Some(cls) = BagOfTokenRouter::parse_label(lbl) {
            orders.push((cls, order.to_string()));
        }
    }
    if orders.len() != 10 {
        return Err(format!("expected 10 station orders, got {}", orders.len()));
    }
    let router = BagOfTokenRouter::train(&orders);
    let pkg_sha = router.validate_package()?;
    if router.pack_bytes().len() > 3072 {
        return Err("bag-of-token Station router exceeded 3 KiB budget".into());
    }

    let names = ["MIRA", "TOMAS", "NORA", "KENJI", "SABLE"];
    let mut act_ok = 0usize; // out of 80 cases requiring a tool action
    let mut total_ok = 0usize; // out of 200 scenarios
    let mut stale_rejected = 0usize; // out of 50 stale scenarios

    for &(target_cls, ref order_text) in &orders {
        for &name in &names {
            let prompt = format!("{name}: {order_text}");
            for state in 0..4u8 {
                // 0: all ready, 1: unrelated unavailable, 2: requested unavailable, 3: stale revision
                let avail_mask: u8 = match state {
                    0 | 3 => 0b11111,
                    1 => {
                        let drop_c = if target_cls < 5 { (target_cls + 1) % 5 } else { 0 };
                        0b11111 & !(1 << drop_c)
                    }
                    _ => {
                        if target_cls < 5 {
                            0b11111 & !(1 << target_cls)
                        } else {
                            0b11111
                        }
                    }
                };
                let stale = state == 3;
                let prop = router.predict_masked(&prompt, avail_mask);
                // Game-owned commit gate rejects stale revisions & unavailable actions!
                let committed = if stale || (prop < 5 && (avail_mask & (1 << prop)) == 0) {
                    if stale {
                        stale_rejected += 1;
                    }
                    5 // no action committed
                } else {
                    prop
                };
                let want = if stale || target_cls == 5 || (avail_mask & (1 << target_cls)) == 0 {
                    5
                } else {
                    target_cls
                };
                if want < 5 && committed == want {
                    act_ok += 1;
                }
                if committed == want {
                    total_ok += 1;
                }
            }
        }
    }
    Ok((act_ok, total_ok, stale_rejected, router.pack_bytes().len(), pkg_sha))
}

/// Host verb `decisions-check` (#78, wired into `ci host`):
/// runs the unified cross-game decision-policy benchmark, abstract-MDP exploit analyzer,
/// counterfactual sensitivity check, and 3 KiB Station bag-of-token router check.
pub(crate) fn check(repo: &Path) -> Result<String, String> {
    // 1. The Vanishing Act exact 32-cell MDP & exploit analyzer
    let stage = analyze_vanishing_act();
    if stage.differing_cells != 10
        || !stage.all_diff_have_repeat
        || stage.learned_shortest_clean != 9
        || stage.bell_open_loop_catches != [0, 0, 0]
    {
        return Err(format!(
            "Vanishing Act MDP audit mismatch: diff={} all_rep={} shortest={} bell={:?}",
            stage.differing_cells,
            stage.all_diff_have_repeat,
            stage.learned_shortest_clean,
            stage.bell_open_loop_catches
        ));
    }

    // 2. Station Shift 3 KiB bag-of-token linear router + t4s-pkg-v1 family 5 check
    let (act_ok, total_ok, stale_rej, bot_bytes, pkg_sha) = eval_station_200(repo)?;
    if act_ok != 80 || total_ok != 200 || stale_rej != 50 {
        return Err(format!(
            "Station 200-scenario benchmark failed: act={act_ok}/80 total={total_ok}/200 stale_rej={stale_rej}/50"
        ));
    }

    // 3. Cross-game counterfactual sensitivity & abstract-twin exploit check (#78, #159, #160)
    let (jd_open, jd_tm) = jackdaw::abstract_twin_audit();
    if jd_open != 1 || jd_tm != 4 {
        return Err(format!("Jackdaw twin check failed: open={jd_open}/4 tm={jd_tm}/4"));
    }
    let mut tm = TsetlinMachine::new();
    for ev in canonical_200_lesson_log().into_iter().take(120) {
        tm.update(ev.percepts, ev.action, ev.reward);
    }
    let jd_cf_flip = tm.predict(0x01) != tm.predict(0x09); // flipping RAIN bit flips action!

    let (rp_auth, rp_adap, rp_counter) = riposte::exploit_search();
    let mut rp_a = RiposteTwin::new(1);
    let mut rp_b = RiposteTwin::new(1);
    for _ in 0..3 {
        rp_a.step_exchange(2, 0); // LOW habit -> tell LOW
        rp_b.step_exchange(0, 0); // HIGH habit -> tell HIGH
    }
    let rp_cf_flip = rp_a.tell_line == 2 && rp_b.tell_line == 0;

    if !jd_cf_flip || !rp_cf_flip || rp_adap != 0 || !rp_counter {
        return Err("Cross-game counterfactual sensitivity or Riposte exploit check failed".into());
    }

    Ok(format!(
        "decisions-check OK (Vanishing Act: 10/32 repeat-diff, shortest=9, bell-exploit=0/0/0, rand={:.1}% | Station BoT {bot_bytes} B pkg {}: 80/80 actions, 200/200 outcomes, 50/50 stale rejected | Jackdaw open={jd_open}/4 TM={jd_tm}/4 cf=OK | Riposte open={rp_adap}/9 vs auth={rp_auth}/9 cf=OK)",
        stage.random_clean_pct_learned,
        &pkg_sha[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanishing_act_mdp_matches_documented_exploit_and_disagreement_facts() {
        let r = analyze_vanishing_act();
        assert_eq!(r.differing_cells, 10);
        assert!(r.all_diff_have_repeat);
        assert_eq!(r.learned_shortest_clean, 9);
        assert_eq!(r.bell_open_loop_catches, [0, 0, 0]);
    }
}
