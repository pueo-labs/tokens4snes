//! Wave 17A (#78): Unified decision-policy benchmark, abstract-MDP exploit analyzer,
//! counterfactual sensitivity audit, and 3 KiB bag-of-token Station router.
//!
//! Covers:
//! - The Vanishing Act exact 32-cell MDP & BFS shortest-clean-show exploit analyzer
//!   (verifying 10/32 repeat-bit disagreement cells, 9-press shortest path, and single-bell
//!   open-loop dominance across Learned / Attentive / Distracted volunteers).
//! - Station Shift <= 3 KiB (780 B) integer bag-of-token linear router with exact legality
//!   masking and abstention, validated as `t4s-pkg-v1` family 5 (`DecisionPolicy`). Three
//!   separate measurements are reported and never merged:
//!   1. Training-set fit: the router is fitted on the 10 orders in
//!      `test/dialogue/station-actions.tsv` and replayed on those same 10 orders behind five
//!      name prefixes. This is a regression guard on the fit, not held-out accuracy.
//!   2. Leave-one-order-out cross-validation over the same 10 orders.
//!   3. The 60 `station_desk` rows of sealed `test/sealed/decisions-eval-v1.tsv`, which the
//!      router never trains on. Reported as measured, with no pass threshold.
//!
//!   Stale-order rejection is enforced by the harness commit guard. The router has no
//!   revision input, so staleness is not learned and is not counted as a router result.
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

/// The six router classes in index order. Index 5 (`NONE`) is abstention.
pub(crate) const STATION_CLASSES: [&str; 6] = ["SEE", "SAY", "HOLD", "PLAY", "WANT", "NONE"];
const ABSTAIN: usize = 5;
const ALL_TOOLS: u8 = 0b11111;
const STATION_ORDERS_PATH: &str = "test/dialogue/station-actions.tsv";
const SEALED_EVAL_PATH: &str = "test/sealed/decisions-eval-v1.tsv";
/// SHA-256 of the packed router scored on the sealed rows on 2026-12-18.
const SEALED_RUN_CANDIDATE: &str = "bce1b2faad81cd924b26e59381454f62150614cbdce4da9d3940a4738fe8d095";
const SEALED_EVAL_SHA256: &str = "3d632effabe9120137fe2ceaa636ff2be663949af1f8125d76935acf15746456";

/// Canonical bytes of the class set: one `index<TAB>name<LF>` line per class in index order.
pub(crate) fn station_symbol_set_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    for (i, name) in STATION_CLASSES.iter().enumerate() {
        out.extend_from_slice(format!("{i}\t{name}\n").as_bytes());
    }
    out
}

/// Canonical bytes of the training rows: one `LABEL<TAB>order<LF>` line per row in file
/// order. For an LF checkout of `test/dialogue/station-actions.tsv` these are the file's
/// own bytes, so the digest equals the one recorded in `test/sealed-manifest.tsv`.
pub(crate) fn station_corpus_bytes(rows: &[(usize, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (cls, text) in rows {
        out.extend_from_slice(format!("{}\t{}\n", STATION_CLASSES[*cls], text).as_bytes());
    }
    out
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
        let lbl = lbl.trim();
        STATION_CLASSES.iter().position(|&name| name == lbl)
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
    /// `test/sealed/decisions-eval-v1.tsv` (#78, #88, #104). `rows` are the training rows
    /// the weights were fitted on and `eval_summary` is the measured evaluation text, so
    /// the manifest digests and summary are bound to data and not to label strings.
    pub(crate) fn validate_package(
        &self,
        rows: &[(usize, String)],
        eval_summary: &str,
    ) -> Result<String, String> {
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
            symbol_set_size: STATION_CLASSES.len(),
            symbol_set_sha256: sfc::sha256_hex(&station_symbol_set_bytes()),
            emit_mode: model_pkg::EmitMode::RomPack,
            recipe: "djb16-bag-of-token-perceptron-v1".into(),
            seed: 78,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "integer-perceptron".into(),
            schedule: "fixed".into(),
            updates: 16,
            parent_sha256: None,
            corpus_source: STATION_ORDERS_PATH.into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: model_pkg::CorpusRole::Synthetic,
            corpus_split_rule: "fit-all-10-orders;loo-order-cv;sealed-station-desk-60-held-out".into(),
            corpus_sha256: sfc::sha256_hex(&station_corpus_bytes(rows)),
            teacher_spec: "authored-station-router-v1".into(),
            judge_rubric: "exact-action-and-abstention-v1;stale-guard-is-harness-not-model".into(),
            eval_dev_summary: eval_summary.into(),
            eval_sealed_sha256: None,
            sealed: vec![model_pkg::SealedBinding {
                path: SEALED_EVAL_PATH.into(),
                sha256: SEALED_EVAL_SHA256.into(),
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

/// Harness commit guard. This is authored game-side logic, not part of the router: it
/// refuses a proposal when the order revision is stale or the proposed tool is not in the
/// inventory mask. The router has no revision input, so staleness can only be enforced here.
pub(crate) fn commit_guard(proposal: usize, avail_mask: u8, stale: bool) -> usize {
    if stale || proposal >= ABSTAIN || (avail_mask & (1 << proposal)) == 0 {
        ABSTAIN
    } else {
        proposal
    }
}

/// Measured Station router results. Each pair is `(correct, total)`.
pub(crate) struct StationReport {
    /// Training-set fit: tool actions committed correctly on the fitted orders.
    pub fit_actions: (usize, usize),
    /// Training-set fit: final outcomes on the non-stale scenarios of the fitted orders.
    pub fit_outcomes: (usize, usize),
    /// Stale scenarios the harness commit guard held back.
    pub guard_held: (usize, usize),
    /// Planted control: stale scenarios held back when the guard is not told about staleness.
    pub planted_guardless_held: usize,
    /// Stale scenarios on which the router itself still proposes a tool.
    pub stale_router_proposes: usize,
    /// Leave-one-order-out cross-validation over the training orders.
    pub loo: (usize, usize),
    pub loo_tool: (usize, usize),
    pub loo_abstain: (usize, usize),
    /// Sealed `station_desk` rows, never used for fitting.
    pub sealed: (usize, usize),
    pub sealed_tool: (usize, usize),
    pub sealed_abstain: (usize, usize),
    pub bot_bytes: usize,
    pub pkg_sha: String,
}

impl StationReport {
    /// One-line measured summary used by the verb output and the package manifest.
    pub(crate) fn summary(&self) -> String {
        format!(
            "train-set fit {}/{} actions, {}/{} non-stale outcomes (the same 10 orders it was fitted on, not held-out); leave-one-order-out {}/{} ({}/{} tool orders, {}/{} abstain orders); sealed station_desk held-out {}/{} ({}/{} tool rows, {}/{} abstain rows; always-abstain baseline {}/{}); stale revisions are rejected by the harness commit guard ({}/{}), not by the router, which has no revision input and proposes a tool on {}/{} stale prompts",
            self.fit_actions.0,
            self.fit_actions.1,
            self.fit_outcomes.0,
            self.fit_outcomes.1,
            self.loo.0,
            self.loo.1,
            self.loo_tool.0,
            self.loo_tool.1,
            self.loo_abstain.0,
            self.loo_abstain.1,
            self.sealed.0,
            self.sealed.1,
            self.sealed_tool.0,
            self.sealed_tool.1,
            self.sealed_abstain.0,
            self.sealed_abstain.1,
            self.sealed_abstain.1,
            self.sealed.1,
            self.guard_held.0,
            self.guard_held.1,
            self.stale_router_proposes,
            self.guard_held.1
        )
    }
}

/// Parse `LABEL<TAB>order` training rows.
fn parse_station_orders(txt: &str) -> Vec<(usize, String)> {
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
    orders
}

/// Load the `station_desk` rows of the sealed decisions set after checking the file against
/// the digest the package binds. Returns `(expected class, input text)`.
fn load_sealed_station_rows(repo: &Path) -> Result<Vec<(usize, String)>, String> {
    let bytes = fs::read(repo.join(SEALED_EVAL_PATH))
        .map_err(|e| format!("read {SEALED_EVAL_PATH}: {e}"))?;
    let got = sfc::sha256_hex(&bytes);
    if got != SEALED_EVAL_SHA256 {
        return Err(format!(
            "{SEALED_EVAL_PATH} digest {got} does not match bound digest {SEALED_EVAL_SHA256}"
        ));
    }
    let text = String::from_utf8(bytes).map_err(|e| format!("{SEALED_EVAL_PATH}: {e}"))?;
    let mut rows = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 || cols[1] != "station_desk" {
            continue;
        }
        let cls = if cols[4] == "ABSTAIN" {
            ABSTAIN
        } else {
            BagOfTokenRouter::parse_label(cols[4])
                .filter(|&c| c < ABSTAIN)
                .ok_or_else(|| format!("{SEALED_EVAL_PATH}: unknown action {:?}", cols[4]))?
        };
        rows.push((cls, cols[3].to_string()));
    }
    Ok(rows)
}

/// Score `(correct, total)` overall, on tool rows and on abstain rows, with every tool
/// available and no name prefix.
fn score_rows(
    rows: &[(usize, String)],
    mut predict: impl FnMut(usize, &str) -> usize,
) -> [(usize, usize); 3] {
    let mut out = [(0usize, 0usize); 3];
    for (i, (want, text)) in rows.iter().enumerate() {
        let hit = usize::from(predict(i, text) == *want);
        let part = if *want < ABSTAIN { 1 } else { 2 };
        out[0].0 += hit;
        out[0].1 += 1;
        out[part].0 += hit;
        out[part].1 += 1;
    }
    out
}

/// Leave-one-order-out cross-validation: each order is scored by a router fitted on the
/// other orders only.
fn leave_one_order_out(orders: &[(usize, String)]) -> [(usize, usize); 3] {
    score_rows(orders, |held, text| {
        let fold: Vec<(usize, String)> = orders
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != held)
            .map(|(_, row)| row.clone())
            .collect();
        BagOfTokenRouter::train(&fold).predict_masked(text, ALL_TOOLS)
    })
}

/// Evaluate the Station Shift router (#78). Three measurements are kept apart:
/// the training-set fit (10 fitted orders x 5 name prefixes x 3 non-stale board states),
/// leave-one-order-out cross-validation, and the sealed `station_desk` rows. The 50 stale
/// scenarios (10 orders x 5 names) exercise the harness commit guard and are not router
/// results.
fn eval_station(repo: &Path) -> Result<StationReport, String> {
    let txt = fs::read_to_string(repo.join(STATION_ORDERS_PATH))
        .map_err(|e| format!("read {STATION_ORDERS_PATH}: {e}"))?;
    let orders = parse_station_orders(&txt);
    if orders.len() != 10 {
        return Err(format!("expected 10 station orders, got {}", orders.len()));
    }
    let router = BagOfTokenRouter::train(&orders);
    let bot_bytes = router.pack_bytes().len();
    if bot_bytes > 3072 {
        return Err("bag-of-token Station router exceeded 3 KiB budget".into());
    }

    let names = ["MIRA", "TOMAS", "NORA", "KENJI", "SABLE"];
    let mut fit_actions = (0usize, 0usize);
    let mut fit_outcomes = (0usize, 0usize);
    let mut guard_held = (0usize, 0usize);
    let mut planted_guardless_held = 0usize;
    let mut stale_router_proposes = 0usize;

    for &(target_cls, ref order_text) in &orders {
        for &name in &names {
            let prompt = format!("{name}: {order_text}");
            for state in 0..4u8 {
                // 0: all ready, 1: unrelated unavailable, 2: requested unavailable, 3: stale revision
                let avail_mask: u8 = match state {
                    0 | 3 => ALL_TOOLS,
                    1 => {
                        let drop_c = if target_cls < ABSTAIN { (target_cls + 1) % 5 } else { 0 };
                        ALL_TOOLS & !(1 << drop_c)
                    }
                    _ => {
                        if target_cls < ABSTAIN {
                            ALL_TOOLS & !(1 << target_cls)
                        } else {
                            ALL_TOOLS
                        }
                    }
                };
                let stale = state == 3;
                let prop = router.predict_masked(&prompt, avail_mask);
                let committed = commit_guard(prop, avail_mask, stale);
                if stale {
                    // The prompt is identical to its current counterpart, so nothing here
                    // measures the router. Count what the guard does, what the router alone
                    // proposes, and what a guard without the staleness bit would let through.
                    guard_held.1 += 1;
                    guard_held.0 += usize::from(committed == ABSTAIN);
                    stale_router_proposes += usize::from(prop != ABSTAIN);
                    planted_guardless_held +=
                        usize::from(commit_guard(prop, avail_mask, false) == ABSTAIN);
                    continue;
                }
                let want = if target_cls == ABSTAIN || (avail_mask & (1 << target_cls)) == 0 {
                    ABSTAIN
                } else {
                    target_cls
                };
                if want < ABSTAIN {
                    fit_actions.1 += 1;
                    fit_actions.0 += usize::from(committed == want);
                }
                fit_outcomes.1 += 1;
                fit_outcomes.0 += usize::from(committed == want);
            }
        }
    }

    let loo = leave_one_order_out(&orders);
    // A sealed set is scored once per candidate. This score belongs to one
    // packed router. A changed router is a new candidate and needs a
    // deliberate new sealed run, never a silent rescore here.
    let candidate = crate::sfc::sha256_hex(&router.pack_bytes());
    if candidate != SEALED_RUN_CANDIDATE {
        return Err(format!(
            "Station router changed to {candidate}. Its sealed score belongs to {SEALED_RUN_CANDIDATE}. Record a new sealed run on purpose before changing the pin"
        ));
    }
    let sealed_rows = load_sealed_station_rows(repo)?;
    let sealed = score_rows(&sealed_rows, |_, text| router.predict_masked(text, ALL_TOOLS));

    let mut report = StationReport {
        fit_actions,
        fit_outcomes,
        guard_held,
        planted_guardless_held,
        stale_router_proposes,
        loo: loo[0],
        loo_tool: loo[1],
        loo_abstain: loo[2],
        sealed: sealed[0],
        sealed_tool: sealed[1],
        sealed_abstain: sealed[2],
        bot_bytes,
        pkg_sha: String::new(),
    };
    report.pkg_sha = router.validate_package(&orders, &report.summary())?;
    Ok(report)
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
    //    Only the training-set fit and the harness guard are gated: both are regression
    //    guards. The leave-one-out and sealed numbers are reported as measured.
    let station = eval_station(repo)?;
    if station.fit_actions != (80, 80) || station.fit_outcomes != (150, 150) {
        return Err(format!(
            "Station training-set fit regressed: actions={}/{} non-stale outcomes={}/{}",
            station.fit_actions.0,
            station.fit_actions.1,
            station.fit_outcomes.0,
            station.fit_outcomes.1
        ));
    }
    if station.guard_held != (50, 50) || station.planted_guardless_held >= 50 {
        return Err(format!(
            "Station harness stale guard failed: held={}/{} planted guardless control held={}/50",
            station.guard_held.0, station.guard_held.1, station.planted_guardless_held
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
        "decisions-check OK (Vanishing Act: 10/32 repeat-diff, shortest=9, bell-exploit=0/0/0, rand={:.1}% | Station BoT {} B pkg {}: {} | Jackdaw open={jd_open}/4 TM={jd_tm}/4 cf=OK | Riposte open={rp_adap}/9 vs auth={rp_auth}/9 cf=OK)",
        stage.random_clean_pct_learned,
        station.bot_bytes,
        &station.pkg_sha[..12],
        station.summary()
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

    fn station_orders() -> Vec<(usize, String)> {
        let repo = crate::rombuild::repo_root_from_manifest();
        let txt = fs::read_to_string(repo.join(STATION_ORDERS_PATH)).unwrap();
        parse_station_orders(&txt)
    }

    #[test]
    fn station_manifest_digests_are_bound_to_the_real_classes_and_rows() {
        // The class set digest covers the six names in index order.
        assert_eq!(
            station_symbol_set_bytes(),
            b"0\tSEE\n1\tSAY\n2\tHOLD\n3\tPLAY\n4\tWANT\n5\tNONE\n"
        );
        let orders = station_orders();
        assert_eq!(orders.len(), 10);
        let corpus = sfc::sha256_hex(&station_corpus_bytes(&orders));
        // Neither digest is the hash of a label string any more.
        assert_ne!(
            sfc::sha256_hex(&station_symbol_set_bytes()),
            sfc::sha256_hex(b"station-actions-6-v1")
        );
        assert_ne!(corpus, sfc::sha256_hex(b"tokens4snes-station-actions-v1"));

        // The corpus digest is the one test/sealed-manifest.tsv records for the fixture.
        let repo = crate::rombuild::repo_root_from_manifest();
        let manifest = fs::read_to_string(repo.join("test/sealed-manifest.tsv")).unwrap();
        let recorded = manifest
            .lines()
            .map(|l| l.split('\t').collect::<Vec<_>>())
            .find(|c| c[0] == STATION_ORDERS_PATH)
            .map(|c| c[5].to_string())
            .unwrap();
        assert_eq!(corpus, recorded);

        // Changing one word, one label or the row order changes the corpus digest, and the
        // package manifest digest follows it.
        let mut word = orders.clone();
        word[0].1 = "inspect the lamps".into();
        let mut label = orders.clone();
        label[0].0 = 1;
        let mut order = orders.clone();
        order.swap(0, 1);
        let router = BagOfTokenRouter::train(&orders);
        let base_pkg = router.validate_package(&orders, "unit-test").unwrap();
        assert_eq!(base_pkg, router.validate_package(&orders, "unit-test").unwrap());
        for changed in [&word, &label, &order] {
            assert_ne!(sfc::sha256_hex(&station_corpus_bytes(changed)), corpus);
            assert_ne!(router.validate_package(changed, "unit-test").unwrap(), base_pkg);
        }
        // The measured summary is bound too.
        assert_ne!(router.validate_package(&orders, "other").unwrap(), base_pkg);
    }

    #[test]
    fn commit_guard_is_a_harness_guard_and_holds_every_stale_or_unavailable_proposal() {
        for mask in 0..32u8 {
            for prop in 0..=ABSTAIN {
                // Stale revisions never commit, whatever the router proposed.
                assert_eq!(commit_guard(prop, mask, true), ABSTAIN);
                let legal = prop < ABSTAIN && (mask & (1 << prop)) != 0;
                let want = if legal { prop } else { ABSTAIN };
                assert_eq!(commit_guard(prop, mask, false), want);
            }
        }
    }

    #[test]
    fn station_report_separates_fit_guard_and_held_out_measurements() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let r = eval_station(&repo).unwrap();
        println!("station report: pkg {} | {}", r.pkg_sha, r.summary());

        // Regression guards on the training-set fit.
        assert_eq!(r.fit_actions, (80, 80));
        assert_eq!(r.fit_outcomes, (150, 150));
        // The guard, not the router, holds the stale scenarios. The planted guardless
        // control lets through exactly the stale prompts the router proposes a tool on.
        assert_eq!(r.guard_held, (50, 50));
        assert_eq!(r.planted_guardless_held + r.stale_router_proposes, 50);
        assert!(r.stale_router_proposes > 0);

        // Held-out measurements are structurally sound. Their values are reported, not gated.
        assert_eq!(r.loo.1, 10);
        assert_eq!(r.loo_tool.1 + r.loo_abstain.1, 10);
        assert_eq!(r.loo_tool.0 + r.loo_abstain.0, r.loo.0);
        assert_eq!(r.sealed.1, 60);
        assert_eq!(r.sealed_tool.1 + r.sealed_abstain.1, 60);
        assert_eq!(r.sealed_tool.0 + r.sealed_abstain.0, r.sealed.0);
        assert!(r.summary().contains("not held-out"));
        assert!(!r.summary().contains('\t'));
    }

    #[test]
    fn held_out_rows_are_disjoint_from_the_training_rows() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let orders = station_orders();
        let sealed = load_sealed_station_rows(&repo).unwrap();
        for (_, text) in &sealed {
            assert!(orders.iter().all(|(_, o)| o != text), "sealed row {text:?} is a training row");
        }
    }
}
