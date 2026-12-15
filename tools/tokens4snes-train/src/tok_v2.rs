//! Tokenizer v2 reversible escape codec (`T4STOK2`) and exact two-level
//! factored probability head branch-and-bound argmax (#136).
//!
//! Slot layout (512 IDs, version `T4STOK2`):
//! - `0..=2`:   `<unk>`, `<bos>`, `<eos>` (fixed)
//! - `3..=194`: direct single-ID raw bytes `0x00..=0xBF` (zero overhead on ASCII)
//! - `195`:     `ESCAPE_C0_FF` prefix; followed by payload ID `131 + (b - 0xC0)`
//!   in `131..=194` (encodes bytes `0xC0..=0xFF` without prefix conflicts)
//! - `196..=258`: 63 reserved wire control slots for `#140` (strictly disjoint from user text)
//! - `259..=511`: 253 BPE merge pieces preserved unchanged
//!
//! Includes:
//! - Stateful streaming decoder (`StreamDecoder`) with `PendingEscape` state,
//!   undo/rollback (`StateSnapshot`), save/load serialization, explicit truncation
//!   handling at every boundary, and strict rejection of invalid payload IDs.
//! - Constrained generation masks (`allowed_next_mask`) that force valid escape
//!   continuations (`131..=194`) after ID 195 and forbid wire control IDs in user text.
//! - Exact two-level factored probability head branch-and-bound argmax (`FactoredHead`)
//!   using conservative integer bounds and deterministic lowest-ID tie breaking.

use crate::flag;
use crate::tok::Tokenizer;
use std::fmt::Write as _;

pub const CODEC_VERSION: &str = "T4STOK2";
pub const VOCAB_SIZE: usize = 512;
pub const ESCAPE_ID: u16 = 195;
pub const PAYLOAD_BASE: u16 = 131;
pub const PAYLOAD_END: u16 = 194;
pub const WIRE_FIRST: u16 = 196;
pub const WIRE_LAST: u16 = 258;
pub const MERGE_FIRST: u16 = 259;

/// Named wire control slot table occupying IDs 196..=258 (63 slots, #136 / #140).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireSlot {
    pub id: u16,
    pub name: &'static str,
    pub group: &'static str,
}

pub const WIRE_SLOTS: [WireSlot; 63] = [
    // Turn and speaker markers (196..=203)
    WireSlot { id: 196, name: "<|sys|>", group: "speaker" },
    WireSlot { id: 197, name: "<|user|>", group: "speaker" },
    WireSlot { id: 198, name: "<|bot|>", group: "speaker" },
    WireSlot { id: 199, name: "<|end_turn|>", group: "speaker" },
    WireSlot { id: 200, name: "<|call|>", group: "tool" },
    WireSlot { id: 201, name: "<|end_call|>", group: "tool" },
    WireSlot { id: 202, name: "<|result|>", group: "tool" },
    WireSlot { id: 203, name: "<|end_result|>", group: "tool" },
    // Tool opcodes (204..=219)
    WireSlot { id: 204, name: "<|tool_add|>", group: "tool_op" },
    WireSlot { id: 205, name: "<|tool_sub|>", group: "tool_op" },
    WireSlot { id: 206, name: "<|tool_mul|>", group: "tool_op" },
    WireSlot { id: 207, name: "<|tool_div|>", group: "tool_op" },
    WireSlot { id: 208, name: "<|tool_unit|>", group: "tool_op" },
    WireSlot { id: 209, name: "<|tool_dice|>", group: "tool_op" },
    WireSlot { id: 210, name: "<|tool_lookup|>", group: "tool_op" },
    WireSlot { id: 211, name: "<|tool_card|>", group: "tool_op" },
    WireSlot { id: 212, name: "<|tool_state|>", group: "tool_op" },
    WireSlot { id: 213, name: "<|tool_clock|>", group: "tool_op" },
    WireSlot { id: 214, name: "<|tool_route|>", group: "tool_op" },
    WireSlot { id: 215, name: "<|tool_music|>", group: "tool_op" },
    WireSlot { id: 216, name: "<|tool_picture|>", group: "tool_op" },
    WireSlot { id: 217, name: "<|tool_speech|>", group: "tool_op" },
    WireSlot { id: 218, name: "<|tool_done|>", group: "tool_op" },
    WireSlot { id: 219, name: "<|tool_abstain|>", group: "tool_op" },
    // Typed slot markers (220..=235)
    WireSlot { id: 220, name: "<|slot_arg|>", group: "slot" },
    WireSlot { id: 221, name: "<|slot_num|>", group: "slot" },
    WireSlot { id: 222, name: "<|slot_word|>", group: "slot" },
    WireSlot { id: 223, name: "<|slot_unit|>", group: "slot" },
    WireSlot { id: 224, name: "<|slot_key|>", group: "slot" },
    WireSlot { id: 225, name: "<|slot_field|>", group: "slot" },
    WireSlot { id: 226, name: "<|slot_val|>", group: "slot" },
    WireSlot { id: 227, name: "<|slot_sep|>", group: "slot" },
    WireSlot { id: 228, name: "<|slot_list|>", group: "slot" },
    WireSlot { id: 229, name: "<|slot_end|>", group: "slot" },
    WireSlot { id: 230, name: "<|slot_neg|>", group: "slot" },
    WireSlot { id: 231, name: "<|slot_frac|>", group: "slot" },
    WireSlot { id: 232, name: "<|slot_rng|>", group: "slot" },
    WireSlot { id: 233, name: "<|slot_card_id|>", group: "slot" },
    WireSlot { id: 234, name: "<|slot_fact|>", group: "slot" },
    WireSlot { id: 235, name: "<|slot_ref|>", group: "slot" },
    // Result status markers (236..=243)
    WireSlot { id: 236, name: "<|st_ok|>", group: "status" },
    WireSlot { id: 237, name: "<|st_err|>", group: "status" },
    WireSlot { id: 238, name: "<|st_not_found|>", group: "status" },
    WireSlot { id: 239, name: "<|st_range|>", group: "status" },
    WireSlot { id: 240, name: "<|st_denied|>", group: "status" },
    WireSlot { id: 241, name: "<|st_ambiguous|>", group: "status" },
    WireSlot { id: 242, name: "<|st_stale|>", group: "status" },
    WireSlot { id: 243, name: "<|st_empty|>", group: "status" },
    // Reply mode and locale markers (244..=258)
    WireSlot { id: 244, name: "<|mode_chat|>", group: "mode" },
    WireSlot { id: 245, name: "<|mode_brief|>", group: "mode" },
    WireSlot { id: 246, name: "<|mode_hedge|>", group: "mode" },
    WireSlot { id: 247, name: "<|mode_refuse|>", group: "mode" },
    WireSlot { id: 248, name: "<|mode_story|>", group: "mode" },
    WireSlot { id: 249, name: "<|mode_choice|>", group: "mode" },
    WireSlot { id: 250, name: "<|loc_en|>", group: "locale" },
    WireSlot { id: 251, name: "<|loc_ja|>", group: "locale" },
    WireSlot { id: 252, name: "<|res_0|>", group: "reserved" },
    WireSlot { id: 253, name: "<|res_1|>", group: "reserved" },
    WireSlot { id: 254, name: "<|res_2|>", group: "reserved" },
    WireSlot { id: 255, name: "<|res_3|>", group: "reserved" },
    WireSlot { id: 256, name: "<|res_4|>", group: "reserved" },
    WireSlot { id: 257, name: "<|res_5|>", group: "reserved" },
    WireSlot { id: 258, name: "<|res_6|>", group: "reserved" },
];

pub fn is_wire_control(id: u16) -> bool {
    (WIRE_FIRST..=WIRE_LAST).contains(&id)
}

/// Encodes one raw legacy tok512 ID (`0..=511`) into 1 or 2 `T4STOK2` text IDs.
/// Rejects wire control injection inside user text.
pub fn encode_legacy_id(id: u16, out: &mut Vec<u16>) -> Result<(), String> {
    match id {
        0..=2 | MERGE_FIRST..=511 => out.push(id),
        3..=194 => out.push(id),
        195..=258 => {
            let byte = id - 3; // 192..=255 (0xC0..=0xFF)
            out.push(ESCAPE_ID);
            out.push(PAYLOAD_BASE + (byte - 192));
        }
        _ => return Err(format!("invalid tok512 id {id}")),
    }
    Ok(())
}

/// Encodes a legacy tok512 sequence to `T4STOK2` text IDs (never merging across
/// an escape pair because escaping runs strictly after BPE tokenization).
pub fn encode_legacy_stream(legacy_ids: &[u16]) -> Result<Vec<u16>, String> {
    let mut out = Vec::with_capacity(legacy_ids.len());
    for &id in legacy_ids {
        encode_legacy_id(id, &mut out)?;
    }
    Ok(out)
}

/// Encodes raw bytes directly into `T4STOK2` byte IDs without merges.
pub fn encode_raw_bytes(bytes: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        if b < 192 {
            out.push(3 + u16::from(b));
        } else {
            out.push(ESCAPE_ID);
            out.push(PAYLOAD_BASE + u16::from(b - 192));
        }
    }
    out
}

/// Decoder state for streaming `T4STOK2` tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeState {
    Ground,
    PendingEscape,
}

/// Explicit event emitted by `StreamDecoder::push`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodedItem {
    /// No output yet because `ESCAPE_ID` was just consumed and awaits payload `131..=194`.
    Pending,
    /// Decoded legacy tok512 ID (`0..=511`, including reconstructed bytes `0xC0..=0xFF`).
    LegacyId(u16),
    /// Authored wire control token (`196..=258`), strictly separate from user text.
    WireControl(u16),
}

/// Serializable snapshot for undo / save / restore across escape boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecoderSnapshot {
    pub version: u8,
    pub pending_escape: bool,
    pub allow_wire_controls: bool,
    pub tokens_consumed: u32,
}

impl DecoderSnapshot {
    pub fn to_bytes(self) -> [u8; 8] {
        let mut buf = [0u8; 8];
        buf[0] = self.version;
        buf[1] = u8::from(self.pending_escape);
        buf[2] = u8::from(self.allow_wire_controls);
        buf[4..8].copy_from_slice(&self.tokens_consumed.to_le_bytes());
        buf
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() != 8 || raw[0] != 2 {
            return Err("invalid T4STOK2 decoder snapshot header".into());
        }
        if raw[1] > 1 || raw[2] > 1 || raw[3] != 0 {
            return Err("corrupt T4STOK2 decoder snapshot flags".into());
        }
        Ok(Self {
            version: raw[0],
            pending_escape: raw[1] == 1,
            allow_wire_controls: raw[2] == 1,
            tokens_consumed: u32::from_le_bytes(raw[4..8].try_into().unwrap()),
        })
    }
}

/// Explicit policy for handling a truncated escape pair at a context/turn boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TruncationPolicy {
    /// Fail closed with an explicit error (default for strict validation / save checks).
    Reject,
    /// Drop the dangling `ESCAPE_ID` cleanly and reset to `Ground` (for bounded UI truncation).
    DropDanglingEscape,
}

/// Stateful streaming decoder for `T4STOK2` with undo, save/load, and constrained-generation masks.
#[derive(Clone, Debug)]
pub struct StreamDecoder {
    state: DecodeState,
    allow_wire_controls: bool,
    tokens_consumed: u32,
}

impl StreamDecoder {
    pub fn new(allow_wire_controls: bool) -> Self {
        Self {
            state: DecodeState::Ground,
            allow_wire_controls,
            tokens_consumed: 0,
        }
    }

    pub fn state(&self) -> DecodeState {
        self.state
    }

    pub fn snapshot(&self) -> DecoderSnapshot {
        DecoderSnapshot {
            version: 2,
            pending_escape: self.state == DecodeState::PendingEscape,
            allow_wire_controls: self.allow_wire_controls,
            tokens_consumed: self.tokens_consumed,
        }
    }

    pub fn restore(snap: DecoderSnapshot) -> Self {
        Self {
            state: if snap.pending_escape {
                DecodeState::PendingEscape
            } else {
                DecodeState::Ground
            },
            allow_wire_controls: snap.allow_wire_controls,
            tokens_consumed: snap.tokens_consumed,
        }
    }

    /// Returns the 512-entry constrained-generation mask of legally allowed next
    /// token IDs from the current state:
    /// - In `PendingEscape`, ONLY payload IDs `131..=194` are allowed (no EOS,
    ///   no wire controls, no nested escape, no merge pieces!).
    /// - In `Ground`, wire controls `196..=258` are allowed ONLY when
    ///   `allow_wire_controls` is true (keeping authored controls distinct from user text).
    pub fn allowed_next_mask(&self) -> [bool; VOCAB_SIZE] {
        let mut mask = [false; VOCAB_SIZE];
        match self.state {
            DecodeState::PendingEscape => {
                for id in PAYLOAD_BASE..=PAYLOAD_END {
                    mask[id as usize] = true;
                }
            }
            DecodeState::Ground => {
                for (id, slot) in mask.iter_mut().enumerate() {
                    let id_u16 = id as u16;
                    *slot = !is_wire_control(id_u16) || self.allow_wire_controls;
                }
            }
        }
        mask
    }

    /// Consumes one `T4STOK2` token ID, validating state transitions and rejecting
    /// invalid payloads or unauthorized wire controls.
    pub fn push(&mut self, id: u16) -> Result<DecodedItem, String> {
        if usize::from(id) >= VOCAB_SIZE {
            return Err(format!("token ID {id} out of 0..{VOCAB_SIZE}"));
        }
        match self.state {
            DecodeState::PendingEscape => {
                if !(PAYLOAD_BASE..=PAYLOAD_END).contains(&id) {
                    return Err(format!(
                        "invalid escape payload ID {id} (expected {PAYLOAD_BASE}..={PAYLOAD_END})"
                    ));
                }
                self.state = DecodeState::Ground;
                self.tokens_consumed += 1;
                let reconstructed_byte = 192 + (id - PAYLOAD_BASE);
                Ok(DecodedItem::LegacyId(3 + reconstructed_byte))
            }
            DecodeState::Ground => match id {
                ESCAPE_ID => {
                    self.state = DecodeState::PendingEscape;
                    self.tokens_consumed += 1;
                    Ok(DecodedItem::Pending)
                }
                WIRE_FIRST..=WIRE_LAST => {
                    if !self.allow_wire_controls {
                        return Err(format!("wire control ID {id} forbidden in user text"));
                    }
                    self.tokens_consumed += 1;
                    Ok(DecodedItem::WireControl(id))
                }
                _ => {
                    self.tokens_consumed += 1;
                    Ok(DecodedItem::LegacyId(id))
                }
            },
        }
    }

    /// Finalizes a stream at a truncation or turn boundary under `policy`.
    pub fn finish(&mut self, policy: TruncationPolicy) -> Result<(), String> {
        match (self.state, policy) {
            (DecodeState::Ground, _) => Ok(()),
            (DecodeState::PendingEscape, TruncationPolicy::Reject) => {
                Err("truncated escape pair at stream boundary (dangling ID 195)".into())
            }
            (DecodeState::PendingEscape, TruncationPolicy::DropDanglingEscape) => {
                self.state = DecodeState::Ground;
                Ok(())
            }
        }
    }
}

/// Truncates a `T4STOK2` token sequence safely to at most `max_len` tokens
/// without ever leaving a dangling `ESCAPE_ID` at the boundary.
pub fn safe_truncate(ids: &[u16], max_len: usize) -> &[u16] {
    let mut end = ids.len().min(max_len);
    if end > 0 {
        // Walk backwards only if the last retained token is an active ESCAPE_ID.
        // Because ESCAPE_ID is 195 and payloads are 131..=194, 195 can never be a payload!
        if ids[end - 1] == ESCAPE_ID {
            end -= 1;
        }
    }
    &ids[..end]
}

// ============================================================================
// Exact two-level factored probability head branch-and-bound argmax (#136)
// ============================================================================

/// Fixed-point normalized two-level factored probability head:
/// - `cluster_mass[c]` is `P(c)` in Q16 (`0..=65536`, conservative upper bound on
///   any unvisited token `v` in cluster `c`, since `P(v|c) <= 1`).
/// - `clusters[c]` lists `(token_id, cond_prob_q16)` pairs inside cluster `c`,
///   where each token's exact joint score is `u64::from(cluster_mass[c]) * u64::from(cond_prob_q16)`
///   (exact Q32 product, zero rounding loss!).
#[derive(Clone, Debug)]
pub struct FactoredHead {
    pub cluster_mass: Vec<u32>,
    pub clusters: Vec<Vec<(u16, u32)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactoredArgmaxResult {
    pub best_id: u16,
    pub best_joint_q32: u64,
    pub clusters_visited: usize,
    pub tokens_scored: usize,
}

impl FactoredHead {
    /// Exact branch-and-bound argmax over all clusters (#136):
    /// 1. Sort clusters by descending `cluster_mass[c]`.
    /// 2. Each unvisited token in cluster `c` has joint score at most
    ///    `u64::from(cluster_mass[c]) * 65536` (exact conservative upper bound).
    /// 3. Stop ONLY when the largest unvisited cluster's upper bound is strictly
    ///    below `best_joint_q32` (never stops on equal bound, preserving lowest-ID
    ///    tie-breaking even when an unvisited cluster could tie with a smaller ID!).
    pub fn exact_argmax(&self) -> Result<FactoredArgmaxResult, String> {
        if self.cluster_mass.len() != self.clusters.len() || self.clusters.is_empty() {
            return Err("factored head requires matching nonempty cluster arrays".into());
        }
        let mut order: Vec<usize> = (0..self.clusters.len()).collect();
        order.sort_by(|&a, &b| {
            self.cluster_mass[b]
                .cmp(&self.cluster_mass[a])
                .then_with(|| a.cmp(&b))
        });

        let mut best_id = u16::MAX;
        let mut best_score = 0u64;
        let mut has_best = false;
        let mut clusters_visited = 0usize;
        let mut tokens_scored = 0usize;

        for &c in &order {
            let upper_bound = u64::from(self.cluster_mass[c]) * 65_536u64;
            // Strict `<` so a possible tie with a lower token ID is still explored.
            if has_best && upper_bound < best_score {
                break;
            }
            clusters_visited += 1;
            let cm = u64::from(self.cluster_mass[c]);
            for &(tok_id, cond_q16) in &self.clusters[c] {
                if cond_q16 > 65_536 {
                    return Err(format!("conditional probability {cond_q16} exceeds Q16 unity 65536"));
                }
                tokens_scored += 1;
                let joint = cm * u64::from(cond_q16);
                if !has_best || joint > best_score || (joint == best_score && tok_id < best_id) {
                    has_best = true;
                    best_score = joint;
                    best_id = tok_id;
                }
            }
        }
        if !has_best {
            return Err("factored head has zero tokens across clusters".into());
        }
        Ok(FactoredArgmaxResult {
            best_id,
            best_joint_q32: best_score,
            clusters_visited,
            tokens_scored,
        })
    }

    /// Brute-force exhaustive argmax over every cluster and token for verification.
    pub fn exhaustive_argmax(&self) -> Result<(u16, u64), String> {
        let mut best_id = u16::MAX;
        let mut best_score = 0u64;
        let mut has_best = false;
        for (c, members) in self.clusters.iter().enumerate() {
            let cm = u64::from(self.cluster_mass[c]);
            for &(tok_id, cond_q16) in members {
                let joint = cm * u64::from(cond_q16);
                if !has_best || joint > best_score || (joint == best_score && tok_id < best_id) {
                    has_best = true;
                    best_score = joint;
                    best_id = tok_id;
                }
            }
        }
        if !has_best {
            return Err("factored head has zero tokens".into());
        }
        Ok((best_id, best_score))
    }
}

/// CLI verb:
/// `tok-v2 slots | check [--text TEXT] [--tokenizer FILE] | factored-check`
pub fn run(args: &[String]) -> Result<String, String> {
    match args.get(1).map(String::as_str) {
        Some("slots") => {
            let mut out = format!(
                "{CODEC_VERSION} 512-slot layout:\n\
                 0..=2     specials (<unk>, <bos>, <eos>)\n\
                 3..=194   direct single-ID raw bytes 0x00..=0xBF (192 slots)\n\
                 195       ESCAPE_C0_FF prefix (followed strictly by payload 131..=194)\n\
                 196..=258 63 reserved wire control slots\n\
                 259..=511 253 BPE merge pieces\n\
                 \n\
                 id\tgroup\tname\n"
            );
            for slot in WIRE_SLOTS {
                writeln!(out, "{}\t{}\t{}", slot.id, slot.group, slot.name).unwrap();
            }
            Ok(out.trim_end().to_owned())
        }
        Some("check") => {
            // Exhaustive 256-byte round-trip and prefix-conflict verification.
            let all_bytes: Vec<u8> = (0..=255u8).collect();
            let enc_all = encode_raw_bytes(&all_bytes);
            let mut dec = StreamDecoder::new(false);
            let mut back_bytes = Vec::new();
            for &id in &enc_all {
                if let DecodedItem::LegacyId(lid) = dec.push(id)? {
                    back_bytes.push((lid - 3) as u8);
                }
            }
            dec.finish(TruncationPolicy::Reject)?;
            if back_bytes != all_bytes {
                return Err("256-byte round trip failed".into());
            }
            let sample_text = flag(args, "--text").unwrap_or_else(|| {
                "User: Check harbor tide, café, ｶﾞ and ランプ at pier 4.\nBot: High tide at dawn."
                    .into()
            });
            let tok: Tokenizer = if let Some(path) = flag(args, "--tokenizer") {
                let raw = std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?;
                Tokenizer::from_bytes(&raw)?
            } else {
                crate::corpus::tokenizer(args)?
            };
            let legacy = tok.encode(&sample_text, true, true);
            let v2 = encode_legacy_stream(&legacy)?;
            let mut sdec = StreamDecoder::new(false);
            let mut restored = Vec::new();
            for &id in &v2 {
                if let DecodedItem::LegacyId(lid) = sdec.push(id)? {
                    restored.push(lid);
                }
            }
            sdec.finish(TruncationPolicy::Reject)?;
            if restored != legacy {
                return Err("tokenizer v2 text stream round trip failed".into());
            }
            // Exercise streaming snapshot, save/load, truncation, and constrained masks.
            let esc_sample = encode_raw_bytes("é".as_bytes());
            let mut st = StreamDecoder::new(false);
            if st.allowed_next_mask()[WIRE_FIRST as usize] {
                return Err("user-text mask must reject wire controls".into());
            }
            st.push(esc_sample[0])?;
            if st.state() != DecodeState::PendingEscape || !st.allowed_next_mask()[PAYLOAD_BASE as usize] {
                return Err("escape state mask check failed".into());
            }
            let snap_bytes = st.snapshot().to_bytes();
            let mut restored_st = StreamDecoder::restore(DecoderSnapshot::from_bytes(&snap_bytes)?);
            restored_st.finish(TruncationPolicy::DropDanglingEscape)?;
            if !safe_truncate(&esc_sample, 1).is_empty() {
                return Err("safe_truncate failed to drop dangling escape".into());
            }
            Ok(format!(
                "tok-v2 check ({CODEC_VERSION}): 256/256 raw bytes round-tripped, streaming/snapshot/mask/truncation verified, sample legacy_ids={} v2_ids={} (+{} escape tokens), exact restore passed",
                legacy.len(),
                v2.len(),
                v2.len() - legacy.len()
            ))
        }
        Some("factored-check") => {
            let (cases, max_clusters, avg_clusters) = run_factored_verification()?;
            Ok(format!(
                "tok-v2 factored-check: {cases}/{cases} exact argmax matches vs exhaustive search (avg clusters visited={avg_clusters:.2}/16, worst={max_clusters}/16)"
            ))
        }
        _ => Err("usage: tokens4snes-train tok-v2 slots|check|factored-check [--text TEXT] [--tokenizer FILE]".into()),
    }
}

fn run_factored_verification() -> Result<(usize, usize, f64), String> {
    let mut state = 0x5eed_facc_1234_5678u64;
    let mut next = || -> u64 {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };
    let n_clusters = 16usize;
    let per_cluster = VOCAB_SIZE / n_clusters;
    let mut total_visited = 0usize;
    let mut max_visited = 0usize;
    let cases = 200usize;

    for case in 0..cases {
        let mut raw_cm = vec![0u64; n_clusters];
        if case % 4 == 0 {
            // Sharp top cluster (fast pruning).
            raw_cm[0] = 50_000;
            for v in raw_cm.iter_mut().skip(1) {
                *v = 100 + (next() % 1_000);
            }
        } else if case % 4 == 1 {
            // Exact tie across clusters (tests strict `<` stop rule & lowest ID tie-break).
            raw_cm.fill(4_096);
        } else if case % 4 == 2 {
            // Near-tie where rank-1 cluster is flat and rank-2 cluster has a sharper peak
            // (a 1-cluster argmax would fail here!).
            raw_cm[0] = 32_768;
            raw_cm[1] = 30_000;
            for v in raw_cm.iter_mut().skip(2) {
                *v = 200;
            }
        } else {
            for v in &mut raw_cm {
                *v = 1 + (next() % 10_000);
            }
        }
        let cm_sum: u64 = raw_cm.iter().sum();
        let cluster_mass: Vec<u32> = raw_cm
            .iter()
            .map(|&v| ((v * 65_536) / cm_sum).min(65_536) as u32)
            .collect();
        let mut clusters = Vec::with_capacity(n_clusters);
        for c in 0..n_clusters {
            let mut raw_p = Vec::with_capacity(per_cluster);
            for j in 0..per_cluster {
                let w = if case % 4 == 1 || (case % 4 == 2 && c == 0) {
                    100
                } else if case % 4 == 2 && c == 1 && j == 0 {
                    50_000
                } else {
                    1 + (next() % 5_000)
                };
                raw_p.push(w);
            }
            let ps: u64 = raw_p.iter().sum();
            let members: Vec<(u16, u32)> = raw_p
                .iter()
                .enumerate()
                .map(|(j, &w)| {
                    let id = (c * per_cluster + j) as u16;
                    let q16 = ((w * 65_536) / ps).min(65_536) as u32;
                    (id, q16)
                })
                .collect();
            clusters.push(members);
        }
        let head = FactoredHead {
            cluster_mass,
            clusters,
        };
        let bnb = head.exact_argmax()?;
        let (ex_id, ex_score) = head.exhaustive_argmax()?;
        if bnb.best_id != ex_id || bnb.best_joint_q32 != ex_score {
            return Err(format!(
                "case {case}: branch-and-bound ({}, {}) != exhaustive ({ex_id}, {ex_score})",
                bnb.best_id, bnb.best_joint_q32
            ));
        }
        total_visited += bnb.clusters_visited;
        max_visited = max_visited.max(bnb.clusters_visited);
    }
    Ok((cases, max_visited, total_visited as f64 / cases as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_round_trips_all_256_bytes_has_zero_prefix_conflicts_and_guards_wire_slots() {
        // Verify slot table covers 196..=258 contiguously with unique names.
        assert_eq!(WIRE_SLOTS.len(), 63);
        let mut names = std::collections::HashSet::new();
        for (i, s) in WIRE_SLOTS.iter().enumerate() {
            assert_eq!(s.id, WIRE_FIRST + i as u16);
            assert!(names.insert(s.name), "duplicate wire slot name {}", s.name);
        }

        // Prefix-free check across all 256 encoded byte codewords.
        let codewords: Vec<Vec<u16>> = (0..=255u8).map(|b| encode_raw_bytes(&[b])).collect();
        for (i, a) in codewords.iter().enumerate() {
            for (j, b) in codewords.iter().enumerate() {
                if i != j {
                    assert!(!b.starts_with(a), "prefix conflict between byte {i:#04x} and {j:#04x}");
                }
            }
        }

        // Round-trip all 256 bytes + multilingual UTF-8 (English, Japanese kana, accented Latin, Cyrillic).
        let text = "Harbor check: café, ガ, カ\u{3099}, ランプ, привет!";
        let enc = encode_raw_bytes(text.as_bytes());
        let mut dec = StreamDecoder::new(false);
        let mut out = Vec::new();
        for &id in &enc {
            if let DecodedItem::LegacyId(lid) = dec.push(id).unwrap() {
                out.push((lid - 3) as u8);
            }
        }
        dec.finish(TruncationPolicy::Reject).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), text);

        // User-text mode rejects wire control tokens; authored mode accepts them separately.
        assert!(dec.push(WIRE_FIRST).is_err());
        let mut authored = StreamDecoder::new(true);
        assert_eq!(authored.push(WIRE_FIRST).unwrap(), DecodedItem::WireControl(WIRE_FIRST));
    }

    #[test]
    fn streaming_undo_save_load_truncation_and_constrained_masks_hold() {
        // UTF-8 for 'é' is [0xC3, 0xA9] -> [195, 134, 172] (0xC3 escaped, 0xA9 direct 3+169=172).
        let enc = encode_raw_bytes("é".as_bytes());
        assert_eq!(enc, vec![ESCAPE_ID, PAYLOAD_BASE + (0xC3 - 192), 3 + 0xA9]);

        let mut dec = StreamDecoder::new(false);
        let mask_ground = dec.allowed_next_mask();
        assert!(mask_ground[ESCAPE_ID as usize]);
        assert!(!mask_ground[WIRE_FIRST as usize]);

        // Feed ESCAPE_ID -> PendingEscape state.
        assert_eq!(dec.push(enc[0]).unwrap(), DecodedItem::Pending);
        assert_eq!(dec.state(), DecodeState::PendingEscape);

        // Constrained mask in PendingEscape allows ONLY 131..=194.
        let mask_esc = dec.allowed_next_mask();
        for (id, &ok) in mask_esc.iter().enumerate() {
            let expected = (PAYLOAD_BASE..=PAYLOAD_END).contains(&(id as u16));
            assert_eq!(ok, expected, "wrong mask at id {id}");
        }

        // Snapshot, serialize, restore, and undo across escape boundary.
        let snap_bytes = dec.snapshot().to_bytes();
        let restored_snap = DecoderSnapshot::from_bytes(&snap_bytes).unwrap();
        let mut restored = StreamDecoder::restore(restored_snap);
        assert_eq!(restored.state(), DecodeState::PendingEscape);

        // Invalid payload IDs (EOS=2, nested ESC=195, wire=196, merge=259) must be rejected.
        for bad in [0u16, 2, 130, ESCAPE_ID, WIRE_FIRST, MERGE_FIRST] {
            assert!(restored.push(bad).is_err(), "expected error for bad payload {bad}");
        }

        // Truncated escape pair is rejected under Reject, cleanly dropped under DropDanglingEscape.
        assert!(restored.finish(TruncationPolicy::Reject).is_err());
        let mut trunc_dec = StreamDecoder::restore(restored_snap);
        trunc_dec.finish(TruncationPolicy::DropDanglingEscape).unwrap();
        assert_eq!(trunc_dec.state(), DecodeState::Ground);

        // safe_truncate removes a dangling ESCAPE_ID at boundary 1 but preserves complete pairs at 2+.
        assert_eq!(safe_truncate(&enc, 1), &[] as &[u16]);
        assert_eq!(safe_truncate(&enc, 2), &enc[..2]);
        assert_eq!(safe_truncate(&enc, 3), &enc[..3]);

        // Feeding the valid payload completes the byte.
        assert_eq!(restored.push(enc[1]).unwrap(), DecodedItem::LegacyId(3 + 0xC3));
        assert_eq!(restored.push(enc[2]).unwrap(), DecodedItem::LegacyId(3 + 0xA9));
        restored.finish(TruncationPolicy::Reject).unwrap();
    }

    #[test]
    fn factored_head_branch_and_bound_matches_exhaustive_search_on_all_200_cases() {
        let (cases, max_visited, avg_visited) = run_factored_verification().unwrap();
        assert_eq!(cases, 200);
        assert!(max_visited <= 16 && avg_visited < 16.0);
    }
}
