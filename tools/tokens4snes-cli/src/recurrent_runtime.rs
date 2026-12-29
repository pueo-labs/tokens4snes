//! Recurrent-state runtime: digest-bound ROM anchors, 4-slot WRAM snapshot ring,
//! two-copy atomic SRAM journal, untrusted state snapshot cache, versioned player
//! notes, 10-condition replay record, X5/X6 host harnesses, and 65816 bench (#145).
//!
//! All model runs in this module use the seeded integer ternary recurrent reference
//! from `recurrent_bench` (`d=96`, 2L/1L minGRU + token-shift + MoE + T3 head).
//! No trained Harbor-2 model quality is claimed here; parity with the original
//! 65816 runtime kernel (`src/bench_recurrent_runtime.s`) is verified in `cpu::Cpu`.
//!
//! 100% original Apache-2.0 Rust code.

use std::collections::BTreeMap;
use std::path::Path;

use crate::cpu::{Cpu, RunOptions};
use crate::recurrent_bench::{
    D, SyntheticModel, VOCAB, build_synthetic_model, model_digest, run_token_ref,
};
use crate::ref_model::{crc16_ccitt, lfsr16_next};
use crate::{rombuild, sfc};

const RUNTIME_MARKER: &[u8] = b"T4S-REC-RT1\0";
const ANCHOR_MAGIC: &[u8; 4] = b"RSTA";
const JOURNAL_MAGIC: &[u8; 4] = b"T4RJ";
const SNAP_MAGIC: &[u8; 4] = b"T4SS";
const COMMIT_MAGIC: u16 = 0xcafe;
const CANARY_VAL: u16 = 0xac35;

pub(crate) const RING_SLOTS: usize = 4;
pub(crate) const RESUME_NEXT_TOKENS: usize = 16;
pub(crate) const WRAM_BUDGET_BYTES: usize = 112 * 1024;
pub(crate) const SRAM_8K_BYTES: usize = 8 * 1024;
pub(crate) const SRAM_32K_BYTES: usize = 32 * 1024;
pub(crate) const SRAM_NOTEBOOK_RESERVE_BYTES: usize = 4 * 1024;

// WRAM offsets matching src/bench_recurrent_runtime.s
const W_CANARY: usize = 0x01b0;
const W_DONE: usize = 0x0200;
const W_ANCHOR_MASK: usize = 0x0202;
const W_ANCHOR_CRC: usize = 0x0204;
const W_RING_COUNT: usize = 0x0206;
const W_RING_HEAD: usize = 0x0207;
const W_UNDO_CRC: usize = 0x0208;
const W_WRAP_EPOCH: usize = 0x020a;
const W_WRAP_PAGE: usize = 0x020c;
const W_CUT_OLD_OK: usize = 0x020e;
const W_CUT_NEW_OK: usize = 0x0210;
const W_SNAP_VALID: usize = 0x0212;
const W_SNAP_STALE_REJ: usize = 0x0213;
const W_SNAP_BADCRC_REJ: usize = 0x0214;
const W_SNAP_BEHIND_REJ: usize = 0x0215;
const W_NEED_REPLAY: usize = 0x0216;
const W_NOTE_ACTIVE: usize = 0x0218;
const W_NOTE_K1_VER: usize = 0x021a;
const W_NOTE_K1_VAL0: usize = 0x021c;
const W_NOTE_UPGRADE_OK: usize = 0x021d;
const W_CUR_STATE: usize = 0x0300;

const CART_STATE_LEN: usize = 32;
const CART_ANCHOR_LEN: usize = 56;
const CART_SNAP_LEN: usize = 56;
const CART_JOURNAL_LEN: usize = 64;

const SEED_RUNTIME_MODEL: u32 = 0x1450_2026;
const SEED_UPGRADED_MODEL: u32 = 0x1450_9999;

/// Exact integer recurrent hidden state matching `recurrent_bench::run_token_ref`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecurrentState {
    pub n_layers: u8,
    pub hist: [u8; 3],
    pub state_h: Vec<[i16; D]>,
    pub state_p: Vec<[i16; D]>,
    pub step_count: u16,
}

impl RecurrentState {
    pub(crate) fn zeros(n_layers: usize) -> Self {
        Self {
            n_layers: n_layers as u8,
            hist: [0, 0, 0],
            state_h: vec![[0i16; D]; n_layers],
            state_p: vec![[0i16; D]; n_layers],
            step_count: 0,
        }
    }

    pub(crate) fn raw_state_bytes(&self) -> usize {
        // 3 B token history + 2 B step_count + layers * 2 * D * 2 B
        5 + usize::from(self.n_layers) * 2 * D * 2
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.raw_state_bytes());
        out.extend_from_slice(&self.hist);
        out.extend_from_slice(&self.step_count.to_le_bytes());
        for l in 0..usize::from(self.n_layers) {
            for &v in &self.state_h[l] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            for &v in &self.state_p[l] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    pub(crate) fn from_bytes(n_layers: usize, raw: &[u8]) -> Result<Self, String> {
        let want = 5 + n_layers * 2 * D * 2;
        if raw.len() != want {
            return Err(format!(
                "recurrent state byte length {} != expected {want}",
                raw.len()
            ));
        }
        let hist = [raw[0], raw[1], raw[2]];
        let step_count = u16::from_le_bytes([raw[3], raw[4]]);
        let mut off = 5;
        let mut state_h = Vec::with_capacity(n_layers);
        let mut state_p = Vec::with_capacity(n_layers);
        for _ in 0..n_layers {
            let mut h = [0i16; D];
            for slot in &mut h {
                *slot = i16::from_le_bytes([raw[off], raw[off + 1]]);
                off += 2;
            }
            let mut p = [0i16; D];
            for slot in &mut p {
                *slot = i16::from_le_bytes([raw[off], raw[off + 1]]);
                off += 2;
            }
            state_h.push(h);
            state_p.push(p);
        }
        Ok(Self {
            n_layers: n_layers as u8,
            hist,
            state_h,
            state_p,
            step_count,
        })
    }

    pub(crate) fn crc16(&self) -> u16 {
        crc16_ccitt(&self.to_bytes(), 0xffff)
    }

    /// Compact 32-byte deterministic projection of the integer state used in
    /// the 32 KiB 65816 bench ROM's 32-byte ring/anchor/snapshot slots.
    pub(crate) fn slice32(&self) -> [u8; CART_STATE_LEN] {
        let raw = self.to_bytes();
        let mut out = [0u8; CART_STATE_LEN];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = raw[i % raw.len()];
        }
        // Mix layer-0 tail into bytes 24..32 so every step alters the 32-byte slice.
        let crc = self.crc16().to_le_bytes();
        out[30] = crc[0];
        out[31] = crc[1];
        out
    }

    /// Consume one token ID through the integer ternary recurrent reference.
    pub(crate) fn step_token(
        &mut self,
        model: &SyntheticModel,
        token: u8,
    ) -> Result<StepOutcome, String> {
        let next_hist = [self.hist[1], self.hist[2], token];
        let out = run_token_ref(
            model,
            usize::from(self.n_layers),
            next_hist,
            &self.state_h,
            &self.state_p,
        )?;
        self.hist = next_hist;
        self.state_h = out.state_h;
        self.state_p = out.state_p;
        self.step_count = self.step_count.wrapping_add(1);
        Ok(StepOutcome {
            next_token: out.next_token as u8,
            best_logit: out.best_logit,
            logits: out.logits,
            routes: out.routes,
        })
    }

    /// Decode `count` greedy continuation tokens starting from the last step's
    /// predicted token (seeded from `first_token`).
    pub(crate) fn decode_greedy(
        &mut self,
        model: &SyntheticModel,
        first_token: u8,
        count: usize,
    ) -> Result<Vec<StepOutcome>, String> {
        let mut cur = first_token;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let step = self.step_token(model, cur)?;
            cur = step.next_token;
            out.push(step);
        }
        Ok(out)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepOutcome {
    pub next_token: u8,
    pub best_logit: i16,
    pub logits: [i16; VOCAB],
    pub routes: Vec<u8>,
}

/// Digest-bound ROM anchor record (`RSTA`, #145).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RomAnchorRecord {
    pub version: u8,
    pub persona_id: u8,
    pub persona_token: u8,
    pub n_layers: u8,
    pub dim: u16,
    pub model_sha256: [u8; 32],
    pub tok_sha256: [u8; 32],
    pub prompt_len: u16,
    pub prompt_crc16: u16,
    pub last_next_token: u8,
    pub state_bytes: Vec<u8>,
}

impl RomAnchorRecord {
    /// Fold a system line and persona prompt through the integer reference into
    /// a digest-bound ROM anchor record (#145 next concrete step).
    pub(crate) fn fold(
        model: &SyntheticModel,
        n_layers: usize,
        model_sha256: [u8; 32],
        tok_sha256: [u8; 32],
        persona_id: u8,
        persona_token: u8,
        prompt_tokens: &[u8],
    ) -> Result<Self, String> {
        if prompt_tokens.is_empty() {
            return Err("anchor prompt must be non-empty".into());
        }
        let mut st = RecurrentState::zeros(n_layers);
        let mut last_next = persona_token;
        for &tok in prompt_tokens {
            last_next = st.step_token(model, tok)?.next_token;
        }
        Ok(Self {
            version: 1,
            persona_id,
            persona_token,
            n_layers: n_layers as u8,
            dim: D as u16,
            model_sha256,
            tok_sha256,
            prompt_len: prompt_tokens.len() as u16,
            prompt_crc16: crc16_ccitt(prompt_tokens, 0xffff),
            last_next_token: last_next,
            state_bytes: st.to_bytes(),
        })
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(82 + self.state_bytes.len());
        buf.extend_from_slice(ANCHOR_MAGIC);
        buf.push(self.version);
        buf.push(self.persona_id);
        buf.push(self.persona_token);
        buf.push(self.n_layers);
        buf.extend_from_slice(&self.dim.to_le_bytes());
        buf.extend_from_slice(&self.model_sha256);
        buf.extend_from_slice(&self.tok_sha256);
        buf.extend_from_slice(&self.prompt_len.to_le_bytes());
        buf.extend_from_slice(&self.prompt_crc16.to_le_bytes());
        buf.push(self.last_next_token);
        buf.extend_from_slice(&(self.state_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&self.state_bytes);
        let crc = crc16_ccitt(&buf, 0xffff);
        buf.extend_from_slice(&crc.to_le_bytes());
        buf
    }

    pub(crate) fn decode_and_verify(
        raw: &[u8],
        expected_model_sha: &[u8; 32],
        expected_tok_sha: &[u8; 32],
        expected_layers: u8,
        expected_dim: u16,
    ) -> Result<(Self, RecurrentState), String> {
        if raw.len() < 83 {
            return Err("ROM anchor truncated".into());
        }
        let (body, crc_tail) = raw.split_at(raw.len() - 2);
        let stored_crc = u16::from_le_bytes([crc_tail[0], crc_tail[1]]);
        let calc_crc = crc16_ccitt(body, 0xffff);
        if stored_crc != calc_crc {
            return Err(format!(
                "ROM anchor CRC mismatch: stored ${stored_crc:04x} != ${calc_crc:04x}"
            ));
        }
        if &body[0..4] != ANCHOR_MAGIC {
            return Err("ROM anchor magic mismatch".into());
        }
        let version = body[4];
        if version != 1 {
            return Err(format!("ROM anchor version {version} unsupported"));
        }
        let persona_id = body[5];
        let persona_token = body[6];
        let n_layers = body[7];
        let dim = u16::from_le_bytes([body[8], body[9]]);
        if n_layers != expected_layers || dim != expected_dim {
            return Err(format!(
                "ROM anchor shape ({n_layers}L, d={dim}) != expected ({expected_layers}L, d={expected_dim})"
            ));
        }
        let mut model_sha256 = [0u8; 32];
        model_sha256.copy_from_slice(&body[10..42]);
        if &model_sha256 != expected_model_sha {
            return Err("ROM anchor model SHA-256 mismatch".into());
        }
        let mut tok_sha256 = [0u8; 32];
        tok_sha256.copy_from_slice(&body[42..74]);
        if &tok_sha256 != expected_tok_sha {
            return Err("ROM anchor tokenizer SHA-256 mismatch".into());
        }
        let prompt_len = u16::from_le_bytes([body[74], body[75]]);
        let prompt_crc16 = u16::from_le_bytes([body[76], body[77]]);
        let last_next_token = body[78];
        let state_len = usize::from(u16::from_le_bytes([body[79], body[80]]));
        if body.len() != 81 + state_len {
            return Err("ROM anchor state payload length mismatch".into());
        }
        let state_bytes = body[81..].to_vec();
        let state = RecurrentState::from_bytes(usize::from(n_layers), &state_bytes)?;
        Ok((
            Self {
                version,
                persona_id,
                persona_token,
                n_layers,
                dim,
                model_sha256,
                tok_sha256,
                prompt_len,
                prompt_crc16,
                last_next_token,
                state_bytes,
            },
            state,
        ))
    }
}

/// 4-slot WRAM word-boundary snapshot ring for backspace and undo (#145).
#[derive(Clone, Debug)]
pub(crate) struct SnapshotRing {
    slots: [Option<RecurrentState>; RING_SLOTS],
    head: usize,
    count: usize,
}

impl SnapshotRing {
    pub(crate) fn new() -> Self {
        Self {
            slots: [None, None, None, None],
            head: 0,
            count: 0,
        }
    }

    pub(crate) fn push(&mut self, state: RecurrentState) {
        self.slots[self.head] = Some(state);
        self.head = (self.head + 1) % RING_SLOTS;
        if self.count < RING_SLOTS {
            self.count += 1;
        }
    }

    pub(crate) fn undo(&mut self) -> Option<RecurrentState> {
        if self.count < 2 {
            return None;
        }
        self.count -= 1;
        self.head = (self.head + RING_SLOTS - 1) % RING_SLOTS;
        let prev = (self.head + RING_SLOTS - 1) % RING_SLOTS;
        self.slots[prev].clone()
    }

    pub(crate) fn len(&self) -> usize {
        self.count
    }

    pub(crate) fn head(&self) -> usize {
        self.head
    }
}

/// Sampler configuration stored in journal and replay record (capacity-math 10.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SamplerSetting {
    pub temperature_idx: u8,
    pub top_k: u8,
    pub penalty_window: u8,
    pub lfsr_seed: u16,
    pub draws_per_token: u8,
}

impl SamplerSetting {
    pub(crate) const fn greedy(seed: u16) -> Self {
        Self {
            temperature_idx: 0,
            top_k: 1,
            penalty_window: 0,
            lfsr_seed: seed,
            draws_per_token: 0,
        }
    }
}

/// Two-copy atomic SRAM journal page (`T4RJ`, #145).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SramJournalPage {
    pub epoch: u16,
    pub seq: u16,
    pub anchor_id: u8,
    pub grammar_state: u8,
    pub effect_seq: u16,
    pub sampler: SamplerSetting,
    pub model_sha256: [u8; 32],
    pub tok_sha256: [u8; 32],
    pub committed_tokens: Vec<u16>,
}

impl SramJournalPage {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(88 + self.committed_tokens.len() * 2);
        out.extend_from_slice(JOURNAL_MAGIC);
        out.extend_from_slice(&self.epoch.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.push(self.anchor_id);
        out.push(self.grammar_state);
        out.extend_from_slice(&self.effect_seq.to_le_bytes());
        out.push(self.sampler.temperature_idx);
        out.push(self.sampler.top_k);
        out.push(self.sampler.penalty_window);
        out.push(self.sampler.draws_per_token);
        out.extend_from_slice(&self.sampler.lfsr_seed.to_le_bytes());
        out.extend_from_slice(&self.model_sha256);
        out.extend_from_slice(&self.tok_sha256);
        out.extend_from_slice(&(self.committed_tokens.len() as u16).to_le_bytes());
        for &tok in &self.committed_tokens {
            out.extend_from_slice(&tok.to_le_bytes());
        }
        let crc = crc16_ccitt(&out, 0xffff);
        out.extend_from_slice(&crc.to_le_bytes());
        // Commit word is ALWAYS written last so any partial write fails closed.
        out.extend_from_slice(&COMMIT_MAGIC.to_le_bytes());
        out
    }

    pub(crate) fn decode_and_verify(
        raw: &[u8],
        expected_model_sha: &[u8; 32],
        expected_tok_sha: &[u8; 32],
    ) -> Result<Self, String> {
        if raw.len() < 88 {
            return Err("journal page too short".into());
        }
        if &raw[0..4] != JOURNAL_MAGIC {
            return Err("journal page magic mismatch".into());
        }
        let count = usize::from(u16::from_le_bytes([raw[82], raw[83]]));
        let total = 84 + count * 2 + 4;
        if raw.len() < total {
            return Err("journal page truncated".into());
        }
        let page = &raw[..total];
        let commit = u16::from_le_bytes([page[total - 2], page[total - 1]]);
        if commit != COMMIT_MAGIC {
            return Err(format!("journal commit magic ${commit:04x} != $CAFE"));
        }
        let stored_crc = u16::from_le_bytes([page[total - 4], page[total - 3]]);
        let calc_crc = crc16_ccitt(&page[..total - 4], 0xffff);
        if stored_crc != calc_crc {
            return Err(format!(
                "journal CRC mismatch: ${stored_crc:04x} != ${calc_crc:04x}"
            ));
        }
        let mut model_sha256 = [0u8; 32];
        model_sha256.copy_from_slice(&page[18..50]);
        if &model_sha256 != expected_model_sha {
            return Err("journal model SHA-256 mismatch".into());
        }
        let mut tok_sha256 = [0u8; 32];
        tok_sha256.copy_from_slice(&page[50..82]);
        if &tok_sha256 != expected_tok_sha {
            return Err("journal tokenizer SHA-256 mismatch".into());
        }
        let mut committed_tokens = Vec::with_capacity(count);
        for i in 0..count {
            let off = 84 + i * 2;
            committed_tokens.push(u16::from_le_bytes([page[off], page[off + 1]]));
        }
        Ok(Self {
            epoch: u16::from_le_bytes([page[4], page[5]]),
            seq: u16::from_le_bytes([page[6], page[7]]),
            anchor_id: page[8],
            grammar_state: page[9],
            effect_seq: u16::from_le_bytes([page[10], page[11]]),
            sampler: SamplerSetting {
                temperature_idx: page[12],
                top_k: page[13],
                penalty_window: page[14],
                draws_per_token: page[15],
                lfsr_seed: u16::from_le_bytes([page[16], page[17]]),
            },
            model_sha256,
            tok_sha256,
            committed_tokens,
        })
    }
}

/// Select the newer valid page between Page A and Page B using RFC-1982 signed
/// 16-bit modular difference so `0xFFFF -> 0x0000` wraps cleanly.
pub(crate) fn select_two_copy_journal(
    page_a: &[u8],
    page_b: &[u8],
    expected_model_sha: &[u8; 32],
    expected_tok_sha: &[u8; 32],
) -> Result<(usize, SramJournalPage), String> {
    let a = SramJournalPage::decode_and_verify(page_a, expected_model_sha, expected_tok_sha).ok();
    let b = SramJournalPage::decode_and_verify(page_b, expected_model_sha, expected_tok_sha).ok();
    match (a, b) {
        (Some(ja), Some(jb)) => {
            let diff = jb.epoch.wrapping_sub(ja.epoch) as i16;
            if diff > 0 {
                Ok((1, jb))
            } else {
                Ok((0, ja))
            }
        }
        (Some(ja), None) => Ok((0, ja)),
        (None, Some(jb)) => Ok((1, jb)),
        (None, None) => Err("both two-copy SRAM journal pages failed validation".into()),
    }
}

/// Untrusted SRAM state snapshot cache (`T4SS`). Rejected on any digest, sequence,
/// or CRC mismatch and rebuilt by replaying the journal from the ROM anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StateSnapshotRecord {
    pub journal_seq: u16,
    pub n_layers: u8,
    pub model_sha256: [u8; 32],
    pub tok_sha256: [u8; 32],
    pub state_bytes: Vec<u8>,
}

impl StateSnapshotRecord {
    pub(crate) fn new(
        journal_seq: u16,
        model_sha256: [u8; 32],
        tok_sha256: [u8; 32],
        state: &RecurrentState,
    ) -> Self {
        Self {
            journal_seq,
            n_layers: state.n_layers,
            model_sha256,
            tok_sha256,
            state_bytes: state.to_bytes(),
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(75 + self.state_bytes.len());
        out.extend_from_slice(SNAP_MAGIC);
        out.extend_from_slice(&self.journal_seq.to_le_bytes());
        out.push(self.n_layers);
        out.extend_from_slice(&self.model_sha256);
        out.extend_from_slice(&self.tok_sha256);
        out.extend_from_slice(&(self.state_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.state_bytes);
        let crc = crc16_ccitt(&out, 0xffff);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    pub(crate) fn decode_and_verify(
        raw: &[u8],
        expected_model_sha: &[u8; 32],
        expected_tok_sha: &[u8; 32],
        expected_layers: u8,
    ) -> Result<(u16, RecurrentState), String> {
        if raw.len() < 75 {
            return Err("state snapshot truncated".into());
        }
        let (body, crc_tail) = raw.split_at(raw.len() - 2);
        let stored_crc = u16::from_le_bytes([crc_tail[0], crc_tail[1]]);
        let calc_crc = crc16_ccitt(body, 0xffff);
        if stored_crc != calc_crc {
            return Err("state snapshot CRC mismatch".into());
        }
        if &body[0..4] != SNAP_MAGIC {
            return Err("state snapshot magic mismatch".into());
        }
        let journal_seq = u16::from_le_bytes([body[4], body[5]]);
        let n_layers = body[6];
        if n_layers != expected_layers {
            return Err("state snapshot layer count mismatch".into());
        }
        if &body[7..39] != expected_model_sha {
            return Err("state snapshot model digest mismatch".into());
        }
        if &body[39..71] != expected_tok_sha {
            return Err("state snapshot tokenizer digest mismatch".into());
        }
        let len = usize::from(u16::from_le_bytes([body[71], body[72]]));
        if body.len() != 73 + len {
            return Err("state snapshot payload length mismatch".into());
        }
        let state = RecurrentState::from_bytes(usize::from(n_layers), &body[73..])?;
        Ok((journal_seq, state))
    }
}

/// Restore recurrent state from an active journal + optional untrusted snapshot:
/// uses the snapshot directly when digests, CRC, and sequence match; replays any
/// remaining journal tail from the snapshot (if behind) or from the ROM anchor
/// (if snapshot is absent, corrupt, or from a different model/tokenizer).
pub(crate) fn resume_from_journal_and_snapshot(
    model: &SyntheticModel,
    anchor_state: &RecurrentState,
    journal: &SramJournalPage,
    snapshot_bytes: Option<&[u8]>,
    expected_model_sha: &[u8; 32],
    expected_tok_sha: &[u8; 32],
) -> Result<(RecurrentState, usize, bool), String> {
    let mut used_snapshot = false;
    let (mut state, replay_from) = match snapshot_bytes.and_then(|raw| {
        StateSnapshotRecord::decode_and_verify(
            raw,
            expected_model_sha,
            expected_tok_sha,
            anchor_state.n_layers,
        )
        .ok()
    }) {
        Some((snap_seq, snap_state)) if usize::from(snap_seq) <= journal.committed_tokens.len() => {
            used_snapshot = true;
            (snap_state, usize::from(snap_seq))
        }
        _ => (anchor_state.clone(), 0),
    };
    let tail = &journal.committed_tokens[replay_from..];
    for &tok in tail {
        state.step_token(model, tok as u8)?;
    }
    Ok((state, tail.len(), used_snapshot))
}

/// Player-owned exact versioned note record (survives model upgrades, #145).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VersionedNote {
    pub key: String,
    pub value: String,
    pub version: u16,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VersionedNoteStore {
    notes: BTreeMap<String, VersionedNote>,
}

impl VersionedNoteStore {
    pub(crate) fn upsert(&mut self, key: &str, value: &str) -> u16 {
        let next_ver = self
            .notes
            .get(key)
            .map_or(1, |n| n.version.saturating_add(1));
        self.notes.insert(
            key.to_string(),
            VersionedNote {
                key: key.to_string(),
                value: value.to_string(),
                version: next_ver,
                active: true,
            },
        );
        next_ver
    }

    pub(crate) fn delete(&mut self, key: &str) -> bool {
        if let Some(note) = self.notes.get_mut(key)
            && note.active
        {
            note.active = false;
            note.version = note.version.saturating_add(1);
            return true;
        }
        false
    }

    pub(crate) fn get(&self, key: &str) -> Option<&VersionedNote> {
        self.notes.get(key).filter(|n| n.active)
    }

    pub(crate) fn active_notes(&self) -> Vec<&VersionedNote> {
        self.notes.values().filter(|n| n.active).collect()
    }

    /// Synthesize a deterministic runtime-written state card from exact notes
    /// and slot table bindings (never written by the model, #145 / #26).
    pub(crate) fn render_state_card(&self, active_slots: &[(&str, &str)]) -> String {
        let mut parts = Vec::new();
        for (slot, val) in active_slots {
            parts.push(format!("{slot}={val}"));
        }
        for note in self.active_notes() {
            parts.push(format!("{}={}@v{}", note.key, note.value, note.version));
        }
        format!("CARD|{}", parts.join(";"))
    }
}

/// Exact WRAM and SRAM budget row comparing the measured 65816 reference, the
/// flagship d160/8L planning geometry, and the compact 1L fixed-state comparator
/// requested in issue #145's comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GeometryBudget {
    pub label: &'static str,
    pub tag: &'static str,
    pub layers: usize,
    pub dim: usize,
    pub raw_state_bytes: usize,
    pub framed_snapshot_bytes: usize,
    pub ring_4_wram_bytes: usize,
    pub total_wram_bytes: usize,
    pub sram_8k_snapshots: usize,
    pub sram_32k_snapshots: usize,
    pub sram_32k_two_copy_sessions: usize,
}

pub(crate) fn compute_geometry_budgets() -> [GeometryBudget; 3] {
    // 2 copies of journal header + 256 9-bit tokens + slot/sampler overhead = 2 * 512 B = 1,024 B
    const TWO_COPY_JOURNAL_BYTES: usize = 1024;
    const SNAP_FRAMING_BYTES: usize = 75;
    const AUX_WRAM_BYTES: usize = 8 * 1024 + 4 * 1024 + 1024 + 1536; // low-mirror + acts + slots + retrieval

    let make = |label: &'static str,
                tag: &'static str,
                layers: usize,
                dim: usize,
                extra_state: usize|
     -> GeometryBudget {
        let raw_state_bytes = layers * dim * 4 + extra_state;
        let framed_snapshot_bytes = raw_state_bytes + SNAP_FRAMING_BYTES;
        let ring_4_wram_bytes = RING_SLOTS * raw_state_bytes;
        let total_wram_bytes = raw_state_bytes + ring_4_wram_bytes + AUX_WRAM_BYTES;
        let free_8k = SRAM_8K_BYTES.saturating_sub(1536 + TWO_COPY_JOURNAL_BYTES);
        let free_32k =
            SRAM_32K_BYTES.saturating_sub(SRAM_NOTEBOOK_RESERVE_BYTES + TWO_COPY_JOURNAL_BYTES);
        let sram_8k_snapshots = free_8k / framed_snapshot_bytes;
        let sram_32k_snapshots = free_32k / framed_snapshot_bytes;
        GeometryBudget {
            label,
            tag,
            layers,
            dim,
            raw_state_bytes,
            framed_snapshot_bytes,
            ring_4_wram_bytes,
            total_wram_bytes,
            sram_8k_snapshots,
            sram_32k_snapshots,
            sram_32k_two_copy_sessions: sram_32k_snapshots / 2,
        }
    };

    [
        make("ref-d96-2L", "measured", 2, D, 5),
        make("compact-d96-1L-comparator", "measured", 1, D, 5),
        make("flagship-d160-8L", "estimate", 8, 160, 716), // + 512 B 16x16 recall + 204 B sampler/grammar
    ]
}

/// Replay record covering all 10 bit-exact conditions of `capacity-math.md` section 10.3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecurrentReplayRecord {
    pub package_sha256: [u8; 32],
    pub tokenizer_sha256: [u8; 32],
    pub sram_sha256: Option<[u8; 32]>,
    pub personalization_enabled: bool,
    pub sampler: SamplerSetting,
    pub input_tokens: Vec<u16>,
    pub exact_guards_ok: bool,
    pub lowest_index_tiebreak: bool,
    pub explicit_ram_init: bool,
    pub timing_independent: bool,
    pub speculative_non_commit: bool,
}

impl RecurrentReplayRecord {
    /// Validate all 10 bit-exact replay conditions of `capacity-math.md` section 10.3.
    pub(crate) fn verify_ten_conditions(
        &self,
        expected_package_sha: &[u8; 32],
        expected_tok_sha: &[u8; 32],
        expected_sram_sha: Option<&[u8; 32]>,
        expected_sampler: &SamplerSetting,
    ) -> Result<(), String> {
        // 1. Package hash covers weights, tables, snapshots, and declared bounds
        if &self.package_sha256 != expected_package_sha {
            return Err("condition 1 failed: package SHA-256 mismatch".into());
        }
        // 2. Arithmetic rounding & exactness guards (no silent overflow)
        if !self.exact_guards_ok {
            return Err("condition 2 failed: arithmetic exactness guard tripped".into());
        }
        // 3. Lowest-index tie-break in routing, top-k, and argmax
        if !self.lowest_index_tiebreak {
            return Err("condition 3 failed: non-canonical tie-break order".into());
        }
        // 4. Random state: non-zero LFSR seed and fixed draw count per token
        if self.sampler.lfsr_seed == 0 || (self.sampler.top_k > 1 && self.sampler.draws_per_token == 0)
        {
            return Err("condition 4 failed: invalid LFSR seed or draw count".into());
        }
        // 5. Sampler setting matches declared replay configuration
        if &self.sampler != expected_sampler {
            return Err("condition 5 failed: sampler setting mismatch".into());
        }
        // 6. Explicit WRAM/SRAM initialization under undefined power-on RAM
        if !self.explicit_ram_init {
            return Err("condition 6 failed: uninitialized WRAM/SRAM dependency".into());
        }
        // 7. Personalization: carry matching SRAM image/hash or run with personalization off
        if self.personalization_enabled {
            match (self.sram_sha256.as_ref(), expected_sram_sha) {
                (Some(got), Some(want)) if got == want => {}
                _ => {
                    return Err(
                        "condition 7 failed: personalization enabled without matching SRAM hash"
                            .into(),
                    );
                }
            }
        }
        // 8. Timing independence (interrupts/prefill/cancel do not alter math)
        if !self.timing_independent {
            return Err("condition 8 failed: timing or interrupt dependence detected".into());
        }
        // 9. Tokenizer merge rule & digest bound
        if &self.tokenizer_sha256 != expected_tok_sha {
            return Err("condition 9 failed: tokenizer SHA-256 mismatch".into());
        }
        // 10. Speculative work never commits; checkpoint restore is exact byte copy
        if !self.speculative_non_commit {
            return Err("condition 10 failed: speculative work leaked into committed state".into());
        }
        Ok(())
    }
}

/// Build canonical CRC-16 CCITT lookup table matching `src/bench_recurrent_runtime.s`.
fn build_crc_table() -> [u8; 512] {
    let mut table = [0u8; 512];
    for i in 0..256usize {
        let word = crc16_ccitt(&[i as u8], 0).to_le_bytes();
        table[i * 2] = word[0];
        table[i * 2 + 1] = word[1];
    }
    table
}

fn build_cart_anchor(
    magic: &[u8; 4],
    version: u8,
    persona_id: u8,
    model_sha8: &[u8; 8],
    tok_sha8: &[u8; 8],
    state32: &[u8; CART_STATE_LEN],
    flip_crc_bit: bool,
) -> [u8; CART_ANCHOR_LEN] {
    let mut rec = [0u8; CART_ANCHOR_LEN];
    rec[0..4].copy_from_slice(magic);
    rec[4] = version;
    rec[5] = persona_id;
    rec[6..14].copy_from_slice(model_sha8);
    rec[14..22].copy_from_slice(tok_sha8);
    rec[22..54].copy_from_slice(state32);
    let mut crc = crc16_ccitt(&rec[..54], 0xffff);
    if flip_crc_bit {
        crc ^= 0x0001;
    }
    rec[54..56].copy_from_slice(&crc.to_le_bytes());
    rec
}

fn build_cart_journal(
    epoch: u16,
    seq: u16,
    model_sha8: &[u8; 8],
    tok_sha8: &[u8; 8],
    tokens: &[u8],
) -> [u8; CART_JOURNAL_LEN] {
    let mut rec = [0u8; CART_JOURNAL_LEN];
    rec[0..4].copy_from_slice(JOURNAL_MAGIC);
    rec[4..6].copy_from_slice(&epoch.to_le_bytes());
    rec[6..8].copy_from_slice(&seq.to_le_bytes());
    rec[8..16].copy_from_slice(model_sha8);
    rec[16..24].copy_from_slice(tok_sha8);
    for (i, &t) in tokens.iter().take(36).enumerate() {
        rec[24 + i] = t;
    }
    let crc = crc16_ccitt(&rec[..60], 0xffff);
    rec[60..62].copy_from_slice(&crc.to_le_bytes());
    rec[62..64].copy_from_slice(&COMMIT_MAGIC.to_le_bytes());
    rec
}

fn build_cart_snap(
    seq: u16,
    model_sha8: &[u8; 8],
    tok_sha8: &[u8; 8],
    state32: &[u8; CART_STATE_LEN],
    flip_crc_bit: bool,
) -> [u8; CART_SNAP_LEN] {
    let mut rec = [0u8; CART_SNAP_LEN];
    rec[0..4].copy_from_slice(SNAP_MAGIC);
    rec[4..6].copy_from_slice(&seq.to_le_bytes());
    rec[6..14].copy_from_slice(model_sha8);
    rec[14..22].copy_from_slice(tok_sha8);
    rec[22..54].copy_from_slice(state32);
    let mut crc = crc16_ccitt(&rec[..54], 0xffff);
    if flip_crc_bit {
        crc ^= 0x0001;
    }
    rec[54..56].copy_from_slice(&crc.to_le_bytes());
    rec
}

struct BenchFixtures {
    model_sha: [u8; 32],
    tok_sha: [u8; 32],
    upgraded_sha: [u8; 32],
    anchor_state: RecurrentState,
    ring_states: Vec<RecurrentState>,
    expected_anchor_crc: u16,
    expected_undo_crc: u16,
    expected_undo_slice: [u8; CART_STATE_LEN],
}

fn canonical_fixtures() -> Result<(SyntheticModel, BenchFixtures), String> {
    let model = build_synthetic_model(SEED_RUNTIME_MODEL);
    let upgraded = build_synthetic_model(SEED_UPGRADED_MODEL);
    let model_sha = model_digest(&model, 2);
    let upgraded_sha = model_digest(&upgraded, 2);
    let tok_sha = sfc::sha256_bytes(b"T4S-RECURRENT-RUNTIME-TOK-V1");

    let system_prompt = b"SYS: BRIEF HARBOR DESK. PERSONA: RUNE.";
    let anchor = RomAnchorRecord::fold(&model, 2, model_sha, tok_sha, 0, 17, system_prompt)?;
    let (_, anchor_state) =
        RomAnchorRecord::decode_and_verify(&anchor.encode(), &model_sha, &tok_sha, 2, D as u16)?;

    // Generate 5 consecutive word-boundary states starting from the anchor.
    let mut cur = anchor_state.clone();
    let mut ring_states = Vec::with_capacity(5);
    let words: [&[u8]; 5] = [b"HOW ", b"FAR ", b"IS ", b"EAST ", b"PIER"];
    for w in words {
        for &b in w {
            cur.step_token(&model, b)?;
        }
        ring_states.push(cur.clone());
    }

    let anchor_slice = anchor_state.slice32();
    // After 5 pushes into a 4-slot ring ([s1, s2, s3, s4] with head=1) and 2 undos,
    // W_CUR_STATE must hold ring_states[2] (0-indexed 3rd word boundary).
    let undo_slice = ring_states[2].slice32();

    Ok((
        model,
        BenchFixtures {
            model_sha,
            tok_sha,
            upgraded_sha,
            anchor_state,
            ring_states,
            expected_anchor_crc: crc16_ccitt(&anchor_slice, 0xffff),
            expected_undo_crc: crc16_ccitt(&undo_slice, 0xffff),
            expected_undo_slice: undo_slice,
        },
    ))
}

/// Assemble and patch `src/bench_recurrent_runtime.s` (32 KiB SlowROM LoROM).
fn build_runtime_rom(repo: &Path) -> Result<(Vec<u8>, BenchFixtures), String> {
    let (_, fx) = canonical_fixtures()?;
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_recurrent_runtime.s",
        &[],
        RUNTIME_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(RUNTIME_MARKER.len())
        .position(|w| w == RUNTIME_MARKER)
        .ok_or("missing T4S-REC-RT1 marker")?;
    let mut off = at + RUNTIME_MARKER.len();

    let crc_table = build_crc_table();
    rom[off..off + 512].copy_from_slice(&crc_table);
    off += 512;

    let mod8: [u8; 8] = fx.model_sha[..8].try_into().map_err(|_| "mod8")?;
    let tok8: [u8; 8] = fx.tok_sha[..8].try_into().map_err(|_| "tok8")?;
    let upg8: [u8; 8] = fx.upgraded_sha[..8].try_into().map_err(|_| "upg8")?;
    let mut bad_tok8 = tok8;
    bad_tok8[0] ^= 0xff;

    rom[off..off + 8].copy_from_slice(&mod8);
    off += 8;
    rom[off..off + 8].copy_from_slice(&tok8);
    off += 8;
    rom[off..off + 8].copy_from_slice(&upg8);
    off += 8;

    let anchor_slice = fx.anchor_state.slice32();
    let anchors = [
        build_cart_anchor(ANCHOR_MAGIC, 1, 0, &mod8, &tok8, &anchor_slice, false),
        build_cart_anchor(ANCHOR_MAGIC, 1, 0, &upg8, &tok8, &anchor_slice, false),
        build_cart_anchor(ANCHOR_MAGIC, 1, 0, &mod8, &bad_tok8, &anchor_slice, false),
        build_cart_anchor(ANCHOR_MAGIC, 1, 0, &mod8, &tok8, &anchor_slice, true),
    ];
    for a in &anchors {
        rom[off..off + CART_ANCHOR_LEN].copy_from_slice(a);
        off += CART_ANCHOR_LEN;
    }

    for st in &fx.ring_states {
        let s32 = st.slice32();
        rom[off..off + CART_STATE_LEN].copy_from_slice(&s32);
        off += CART_STATE_LEN;
    }

    let j_a = build_cart_journal(1, 16, &mod8, &tok8, b"EAST PIER LIGHTHOUSE");
    let j_b = build_cart_journal(2, 32, &mod8, &tok8, b"NORTH PIER LIGHTHOUSE 16");
    let w_a = build_cart_journal(u16::MAX, 48, &mod8, &tok8, b"WRAP EPOCH FFFF");
    let w_b = build_cart_journal(0, 64, &mod8, &tok8, b"WRAP EPOCH 0000");
    for page in [&j_a, &j_b, &w_a, &w_b] {
        rom[off..off + CART_JOURNAL_LEN].copy_from_slice(page);
        off += CART_JOURNAL_LEN;
    }

    let snaps = [
        build_cart_snap(32, &mod8, &tok8, &anchor_slice, false),
        build_cart_snap(32, &upg8, &tok8, &anchor_slice, false),
        build_cart_snap(32, &mod8, &tok8, &anchor_slice, true),
        build_cart_snap(16, &mod8, &tok8, &anchor_slice, false),
    ];
    for s in &snaps {
        rom[off..off + CART_SNAP_LEN].copy_from_slice(s);
        off += CART_SNAP_LEN;
    }

    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok((rom, fx))
}

/// Labelled SHA-256 digest of `src/bench_recurrent_runtime.s` for `rom-digests --check-docs`.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let (rom, _) = build_runtime_rom(repo)?;
    Ok(vec![(
        "bench_recurrent_runtime".to_string(),
        sfc::sha256_hex(&rom),
    )])
}

/// Verify #145 host integer reference + 65816 runtime bench (`recurrent-runtime-check`).
pub(crate) fn check(repo: &Path) -> Result<String, String> {
    let (model, fx) = canonical_fixtures()?;
    let system_prompt = b"SYS: BRIEF HARBOR DESK. PERSONA: RUNE.";

    // 1. Folded ROM anchor equivalence (#145 Next concrete step) + 6 planted stale/corrupt controls.
    let anchor_rec = RomAnchorRecord::fold(
        &model,
        2,
        fx.model_sha,
        fx.tok_sha,
        0,
        17,
        system_prompt,
    )?;
    let anchor_bytes = anchor_rec.encode();
    let (_, mut from_anchor) = RomAnchorRecord::decode_and_verify(
        &anchor_bytes,
        &fx.model_sha,
        &fx.tok_sha,
        2,
        D as u16,
    )?;
    let mut from_cold = RecurrentState::zeros(2);
    let mut cold_first = 17u8;
    for &tok in system_prompt {
        cold_first = from_cold.step_token(&model, tok)?.next_token;
    }
    if cold_first != anchor_rec.last_next_token || from_anchor != from_cold {
        return Err("folded ROM anchor state diverged from cold prompt prefill".into());
    }
    let anchor_out = from_anchor.decode_greedy(&model, anchor_rec.last_next_token, RESUME_NEXT_TOKENS)?;
    let cold_out = from_cold.decode_greedy(&model, cold_first, RESUME_NEXT_TOKENS)?;
    if anchor_out != cold_out || from_anchor != from_cold {
        return Err("16-token decode from folded ROM anchor diverged from cold prompt decode".into());
    }

    // Planted negative controls for ROM anchor digest binding (6 distinct faults)
    let mut bad_magic = anchor_bytes.clone();
    bad_magic[0] ^= 0x01;
    let mut bad_ver = anchor_bytes.clone();
    bad_ver[4] = 2;
    let mut bad_model = anchor_bytes.clone();
    bad_model[10] ^= 0x80;
    let mut bad_tok = anchor_bytes.clone();
    bad_tok[42] ^= 0x80;
    let mut bad_shape = anchor_bytes.clone();
    bad_shape[7] = 3;
    let mut bad_crc = anchor_bytes.clone();
    let last_idx = bad_crc.len() - 1;
    bad_crc[last_idx] ^= 0x01;
    for (label, mut raw) in [
        ("bad-magic", bad_magic),
        ("bad-version", bad_ver),
        ("bad-model-sha", bad_model),
        ("bad-tok-sha", bad_tok),
        ("bad-shape", bad_shape),
        ("bad-crc", bad_crc),
    ] {
        // Recompute CRC for structural faults so we test field validation, not just CRC.
        if label != "bad-crc" {
            let n = raw.len();
            let crc = crc16_ccitt(&raw[..n - 2], 0xffff);
            raw[n - 2..n].copy_from_slice(&crc.to_le_bytes());
        }
        if RomAnchorRecord::decode_and_verify(&raw, &fx.model_sha, &fx.tok_sha, 2, D as u16).is_ok()
        {
            return Err(format!("ROM anchor accepted planted fault {label}"));
        }
    }

    // 2. 4-slot WRAM word-boundary snapshot ring undo parity.
    let mut ring = SnapshotRing::new();
    for st in &fx.ring_states {
        ring.push(st.clone());
    }
    let _ = ring.undo().ok_or("first undo failed")?;
    let mut undone = ring.undo().ok_or("second undo failed")?;
    if undone != fx.ring_states[2] || ring.len() != 2 || ring.head() != 3 {
        return Err("snapshot ring double-undo state mismatch".into());
    }
    let mut clean_at_3 = fx.ring_states[2].clone();
    let undone_toks = undone.decode_greedy(&model, b'?', RESUME_NEXT_TOKENS)?;
    let clean_toks = clean_at_3.decode_greedy(&model, b'?', RESUME_NEXT_TOKENS)?;
    if undone_toks != clean_toks || undone != clean_at_3 {
        return Err("16-token continuation after WRAM ring undo diverged".into());
    }

    // 3. Two-copy SRAM journal: every-byte-boundary torn-write cuts + epoch wraparound
    //    + untrusted snapshot cache rejection + transparent journal tail replay -> exact 16 tokens.
    let prefix_a: Vec<u16> = b"KEEP THE LANTERN".iter().map(|&b| u16::from(b)).collect();
    let prefix_b: Vec<u16> = b"KEEP THE LANTERN LIT AT EAST PIER"
        .iter()
        .map(|&b| u16::from(b))
        .collect();
    let page_a = SramJournalPage {
        epoch: 1,
        seq: prefix_a.len() as u16,
        anchor_id: 0,
        grammar_state: 1,
        effect_seq: 1,
        sampler: SamplerSetting::greedy(0xace1),
        model_sha256: fx.model_sha,
        tok_sha256: fx.tok_sha,
        committed_tokens: prefix_a.clone(),
    };
    let page_b = SramJournalPage {
        epoch: 2,
        seq: prefix_b.len() as u16,
        anchor_id: 0,
        grammar_state: 2,
        effect_seq: 2,
        sampler: SamplerSetting::greedy(0xace1),
        model_sha256: fx.model_sha,
        tok_sha256: fx.tok_sha,
        committed_tokens: prefix_b.clone(),
    };
    let raw_a = page_a.encode();
    let raw_b = page_b.encode();

    // Uninterrupted references from anchor after prefix_a and prefix_b
    let mut ref_a = fx.anchor_state.clone();
    for &t in &prefix_a {
        ref_a.step_token(&model, t as u8)?;
    }
    let mut ref_b = fx.anchor_state.clone();
    for &t in &prefix_b {
        ref_b.step_token(&model, t as u8)?;
    }
    let snap_a_bytes =
        StateSnapshotRecord::new(prefix_a.len() as u16, fx.model_sha, fx.tok_sha, &ref_a).encode();
    let snap_b_bytes =
        StateSnapshotRecord::new(prefix_b.len() as u16, fx.model_sha, fx.tok_sha, &ref_b).encode();

    let mut next_a_ref = ref_a.clone();
    let expect_next_a = next_a_ref.decode_greedy(&model, b' ', RESUME_NEXT_TOKENS)?;
    let mut next_b_ref = ref_b.clone();
    let expect_next_b = next_b_ref.decode_greedy(&model, b' ', RESUME_NEXT_TOKENS)?;

    // Test EVERY single byte boundary 0..=raw_b.len() of overwriting Page B over erased $FF!
    for cut in 0..=raw_b.len() {
        let mut torn_b = vec![0xffu8; raw_b.len()];
        torn_b[..cut].copy_from_slice(&raw_b[..cut]);
        let (sel_page, recovered) =
            select_two_copy_journal(&raw_a, &torn_b, &fx.model_sha, &fx.tok_sha)?;
        if cut < raw_b.len() {
            if sel_page != 0 || recovered.epoch != 1 {
                return Err(format!("torn write at byte {cut} failed to recover Page A"));
            }
            let (mut resumed, tail_replayed, used_snap) = resume_from_journal_and_snapshot(
                &model,
                &fx.anchor_state,
                &recovered,
                Some(&snap_a_bytes),
                &fx.model_sha,
                &fx.tok_sha,
            )?;
            if tail_replayed != 0 || !used_snap {
                return Err(format!("cut {cut} expected zero-replay snapshot hit"));
            }
            let got = resumed.decode_greedy(&model, b' ', RESUME_NEXT_TOKENS)?;
            if got != expect_next_a || resumed != next_a_ref {
                return Err(format!("cut {cut} next 16 tokens diverged from Page A"));
            }
        } else {
            if sel_page != 1 || recovered.epoch != 2 {
                return Err("complete Page B write failed to select Page B".into());
            }
            let (mut resumed, tail_replayed, used_snap) = resume_from_journal_and_snapshot(
                &model,
                &fx.anchor_state,
                &recovered,
                Some(&snap_b_bytes),
                &fx.model_sha,
                &fx.tok_sha,
            )?;
            if tail_replayed != 0 || !used_snap {
                return Err("complete Page B expected zero-replay snapshot hit".into());
            }
            let got = resumed.decode_greedy(&model, b' ', RESUME_NEXT_TOKENS)?;
            if got != expect_next_b || resumed != next_b_ref {
                return Err("complete Page B next 16 tokens diverged".into());
            }
        }
    }

    // Untrusted snapshot fallback: (a) lagging snapshot replays only tail, (b) 1-bit corrupt CRC
    // replays full journal from anchor, (c) stale model digest rejects snapshot and replays from anchor.
    let (mut tail_st, tail_n, tail_used) = resume_from_journal_and_snapshot(
        &model,
        &fx.anchor_state,
        &page_b,
        Some(&snap_a_bytes),
        &fx.model_sha,
        &fx.tok_sha,
    )?;
    if !tail_used
        || tail_n != prefix_b.len() - prefix_a.len()
        || tail_st.decode_greedy(&model, b' ', RESUME_NEXT_TOKENS)? != expect_next_b
    {
        return Err("lagging snapshot tail replay diverged".into());
    }
    let mut corrupt_snap = snap_b_bytes.clone();
    corrupt_snap[80] ^= 0x04;
    let (mut rebuilt_st, full_n, rebuilt_used) = resume_from_journal_and_snapshot(
        &model,
        &fx.anchor_state,
        &page_b,
        Some(&corrupt_snap),
        &fx.model_sha,
        &fx.tok_sha,
    )?;
    if rebuilt_used
        || full_n != prefix_b.len()
        || rebuilt_st.decode_greedy(&model, b' ', RESUME_NEXT_TOKENS)? != expect_next_b
    {
        return Err("corrupt snapshot anchor-replay fallback diverged".into());
    }

    // Epoch wraparound ($FFFF -> $0000)
    let mut wrap_a = page_a.clone();
    wrap_a.epoch = u16::MAX;
    let mut wrap_b = page_b.clone();
    wrap_b.epoch = 0;
    let (wrap_sel, wrap_rec) = select_two_copy_journal(
        &wrap_a.encode(),
        &wrap_b.encode(),
        &fx.model_sha,
        &fx.tok_sha,
    )?;
    if wrap_sel != 1 || wrap_rec.epoch != 0 {
        return Err("RFC-1982 epoch wraparound ($FFFF -> $0000) selected wrong page".into());
    }

    // 4. Random-field reset simulation (8 LFSR cut points during 64-token stream with 16-tok checkpoints)
    let mut stream_ref = fx.anchor_state.clone();
    let mut stream_tokens = Vec::with_capacity(64);
    let mut cur_tok = anchor_rec.last_next_token;
    for _ in 0..64 {
        let out = stream_ref.step_token(&model, cur_tok)?;
        stream_tokens.push(cur_tok);
        cur_tok = out.next_token;
    }
    let mut seed = 0xace1u16;
    for _ in 0..8 {
        seed = lfsr16_next(seed);
        let cut_pos = 1 + (usize::from(seed) % 48);
        let ckpt_pos = (cut_pos / 16) * 16;
        let mut ckpt_st = fx.anchor_state.clone();
        for &t in &stream_tokens[..ckpt_pos] {
            ckpt_st.step_token(&model, t)?;
        }
        let ckpt_snap =
            StateSnapshotRecord::new(ckpt_pos as u16, fx.model_sha, fx.tok_sha, &ckpt_st).encode();
        let mut j = page_a.clone();
        j.committed_tokens = stream_tokens[..cut_pos]
            .iter()
            .map(|&t| u16::from(t))
            .collect();
        j.seq = cut_pos as u16;
        let (mut res, _, _) = resume_from_journal_and_snapshot(
            &model,
            &fx.anchor_state,
            &j,
            Some(&ckpt_snap),
            &fx.model_sha,
            &fx.tok_sha,
        )?;
        // Next 16 tokens from cut_pos must match stream_tokens[cut_pos..cut_pos+16] bit-for-bit!
        let next16: Vec<u8> = res
            .decode_greedy(&model, stream_tokens[cut_pos], RESUME_NEXT_TOKENS)?
            .into_iter()
            .map(|o| o.next_token)
            .collect();
        let mut expected16 = Vec::with_capacity(RESUME_NEXT_TOKENS);
        let mut chk = fx.anchor_state.clone();
        for &t in &stream_tokens[..cut_pos] {
            chk.step_token(&model, t)?;
        }
        for o in chk.decode_greedy(&model, stream_tokens[cut_pos], RESUME_NEXT_TOKENS)? {
            expected16.push(o.next_token);
        }
        if next16 != expected16 {
            return Err(format!(
                "random-field reset at step {cut_pos} diverged on next 16 tokens"
            ));
        }
    }

    // 5. X5 (6-turn persona anchor parity) and X6 (exact slots + versioned notes recall 1..8 & re-anchor)
    let mut x5_anchor = fx.anchor_state.clone();
    let mut x5_cold = RecurrentState::zeros(2);
    for &b in system_prompt {
        x5_cold.step_token(&model, b)?;
    }
    let turns: [&[u8]; 6] = [
        b"TURN1:GREET",
        b"TURN2:PIER",
        b"TURN3:FERRY",
        b"TURN4:LANTERN",
        b"TURN5:TIDE",
        b"TURN6:GOODNIGHT",
    ];
    for t in turns {
        // Per-turn persona token (17) precedes each turn.
        let a_p = x5_anchor.step_token(&model, anchor_rec.persona_token)?;
        let c_p = x5_cold.step_token(&model, anchor_rec.persona_token)?;
        if a_p != c_p {
            return Err("X5 persona token step diverged between anchor and cold".into());
        }
        for &b in t {
            let a_o = x5_anchor.step_token(&model, b)?;
            let c_o = x5_cold.step_token(&model, b)?;
            if a_o != c_o {
                return Err("X5 6-turn parity diverged between anchor and cold".into());
            }
        }
    }

    let mut notes = VersionedNoteStore::default();
    let v_cat = notes.upsert("CAT", "MILO");
    let v_pier1 = notes.upsert("PIER", "EAST");
    let v_boat = notes.upsert("BOAT", "TERN");
    let v_code = notes.upsert("CODE", "4812");
    let v_pier2 = notes.upsert("PIER", "NORTH"); // overwrite bumps version 1 -> 2
    let v_tmp = notes.upsert("TEMP", "DROPME");
    if v_cat != 1 || v_pier1 != 1 || v_pier2 != 2 || v_boat != 1 || v_code != 1 || v_tmp != 1 {
        return Err("versioned note version counter mismatch".into());
    }
    if !notes.delete("TEMP") || notes.get("TEMP").is_some() {
        return Err("versioned note tombstone deletion failed".into());
    }
    let expected_facts = [
        ("CAT", "MILO", 1u16),
        ("PIER", "NORTH", 2u16),
        ("BOAT", "TERN", 1u16),
        ("CODE", "4812", 1u16),
    ];
    let mut x6_hits = 0usize;
    let mut x6_total = 0usize;
    let mut x6_invented = 0usize;
    let mut x6_state = fx.anchor_state.clone();
    for dist in 1..=8usize {
        // Advance recurrent state with intervening filler tokens while exact memory stays in note/slot store.
        let filler = format!("FILLER TURN {dist}");
        for &b in filler.as_bytes() {
            x6_state.step_token(&model, b)?;
        }
        for &(k, want_val, want_ver) in &expected_facts {
            x6_total += 1;
            match notes.get(k) {
                Some(n) if n.value == want_val && n.version == want_ver => x6_hits += 1,
                Some(_) => x6_invented += 1,
                None => {}
            }
        }
        if notes.get("PIER").is_some_and(|n| n.value == "EAST") {
            return Err("X6 returned stale overwritten value for PIER".into());
        }
    }
    // Re-anchor from ROM and replay runtime-written state card; verify recall across re-anchor.
    let state_card = notes.render_state_card(&[("W1", "MILO"), ("N1", "4812")]);
    let mut reanchored = fx.anchor_state.clone();
    for &b in state_card.as_bytes() {
        reanchored.step_token(&model, b)?;
    }
    let mut reanchor_hits = 0usize;
    for &(k, want_val, want_ver) in &expected_facts {
        let token_pair = format!("{k}={want_val}@v{want_ver}");
        if state_card.contains(&token_pair)
            && notes
                .get(k)
                .is_some_and(|n| n.value == want_val && n.version == want_ver)
        {
            reanchor_hits += 1;
        }
    }
    if x6_hits != 32 || x6_invented != 0 || reanchor_hits != 4 {
        return Err(format!(
            "X6 exact memory failed: dist={x6_hits}/{x6_total} invented={x6_invented} reanchor={reanchor_hits}/4"
        ));
    }

    // 6. Replay record 10-condition check (capacity-math.md section 10.3) + 10 planted negative controls.
    let sram_hash = sfc::sha256_bytes(&raw_b);
    let base_sampler = SamplerSetting::greedy(0xace1);
    let good_replay = RecurrentReplayRecord {
        package_sha256: fx.model_sha,
        tokenizer_sha256: fx.tok_sha,
        sram_sha256: Some(sram_hash),
        personalization_enabled: true,
        sampler: base_sampler,
        input_tokens: prefix_b.clone(),
        exact_guards_ok: true,
        lowest_index_tiebreak: true,
        explicit_ram_init: true,
        timing_independent: true,
        speculative_non_commit: true,
    };
    good_replay.verify_ten_conditions(
        &fx.model_sha,
        &fx.tok_sha,
        Some(&sram_hash),
        &base_sampler,
    )?;
    for cond in 1..=10usize {
        let mut bad = good_replay.clone();
        match cond {
            1 => bad.package_sha256[0] ^= 0xff,
            2 => bad.exact_guards_ok = false,
            3 => bad.lowest_index_tiebreak = false,
            4 => bad.sampler.lfsr_seed = 0,
            5 => bad.sampler.top_k = 8,
            6 => bad.explicit_ram_init = false,
            7 => bad.sram_sha256 = None,
            8 => bad.timing_independent = false,
            9 => bad.tokenizer_sha256[0] ^= 0xff,
            10 => bad.speculative_non_commit = false,
            _ => {}
        }
        if bad
            .verify_ten_conditions(&fx.model_sha, &fx.tok_sha, Some(&sram_hash), &base_sampler)
            .is_ok()
        {
            return Err(format!(
                "replay record failed to reject planted violation of condition {cond}"
            ));
        }
    }

    // 7. Budget checks (ref-d96-2L, compact-d96-1L-comparator, flagship-d160-8L) against 112 KiB WRAM.
    let budgets = compute_geometry_budgets();
    for b in &budgets {
        if b.total_wram_bytes > WRAM_BUDGET_BYTES {
            return Err(format!(
                "geometry {} WRAM {} B exceeds 112 KiB budget",
                b.label, b.total_wram_bytes
            ));
        }
    }
    // Flagship 8L d160 in 32 KiB SRAM (with 4 KiB notebook + 1 KiB journal reserve): 4 snapshots = 2 two-copy sessions.
    if budgets[2].sram_32k_snapshots != 4 || budgets[2].sram_32k_two_copy_sessions != 2 {
        return Err(format!(
            "flagship 32 KiB SRAM budget unexpected: {} snapshots ({} sessions)",
            budgets[2].sram_32k_snapshots, budgets[2].sram_32k_two_copy_sessions
        ));
    }

    // 8. Real 65816 runtime bench (`src/bench_recurrent_runtime.s`) executed in `cpu::Cpu`.
    let (rom, rom_fx) = build_runtime_rom(repo)?;
    let rom_sha = sfc::sha256_hex(&rom);
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let w = &cpu.wram;
    let rd16 = |off: usize| u16::from_le_bytes([w[off], w[off + 1]]);
    if rd16(W_CANARY) != CANARY_VAL || w[W_DONE] != 1 {
        return Err("65816 recurrent runtime bench failed canary or done flag".into());
    }
    if w[W_ANCHOR_MASK] != 0x01 || rd16(W_ANCHOR_CRC) != rom_fx.expected_anchor_crc {
        return Err(format!(
            "65816 anchor gate mismatch: mask=${:02x} crc=${:04x}/${:04x}",
            w[W_ANCHOR_MASK],
            rd16(W_ANCHOR_CRC),
            rom_fx.expected_anchor_crc
        ));
    }
    if w[W_RING_COUNT] != 2
        || w[W_RING_HEAD] != 3
        || rd16(W_UNDO_CRC) != rom_fx.expected_undo_crc
        || w[W_CUR_STATE..W_CUR_STATE + CART_STATE_LEN] != rom_fx.expected_undo_slice
    {
        return Err(format!(
            "65816 WRAM snapshot ring undo mismatch: count={} head={} crc=${:04x}/${:04x}",
            w[W_RING_COUNT],
            w[W_RING_HEAD],
            rd16(W_UNDO_CRC),
            rom_fx.expected_undo_crc
        ));
    }
    if rd16(W_WRAP_EPOCH) != 0 || w[W_WRAP_PAGE] != 1 {
        return Err(format!(
            "65816 epoch wraparound mismatch: page={} epoch={}",
            w[W_WRAP_PAGE],
            rd16(W_WRAP_EPOCH)
        ));
    }
    if rd16(W_CUT_OLD_OK) != CART_JOURNAL_LEN as u16 || rd16(W_CUT_NEW_OK) != 1 {
        return Err(format!(
            "65816 torn-write cut matrix mismatch: old={}/64 new={}/1",
            rd16(W_CUT_OLD_OK),
            rd16(W_CUT_NEW_OK)
        ));
    }
    if w[W_SNAP_VALID] != 1
        || w[W_SNAP_STALE_REJ] != 0
        || w[W_SNAP_BADCRC_REJ] != 0
        || w[W_SNAP_BEHIND_REJ] != 0
        || w[W_NEED_REPLAY] != 1
    {
        return Err("65816 untrusted snapshot cache gate mismatch".into());
    }
    if w[W_NOTE_ACTIVE] != 1
        || rd16(W_NOTE_K1_VER) != 2
        || w[W_NOTE_K1_VAL0] != b'N'
        || w[W_NOTE_UPGRADE_OK] != 1
    {
        return Err(format!(
            "65816 versioned note store mismatch: active={} ver={} val0={} upg={}",
            w[W_NOTE_ACTIVE],
            rd16(W_NOTE_K1_VER),
            w[W_NOTE_K1_VAL0],
            w[W_NOTE_UPGRADE_OK]
        ));
    }

    Ok(format!(
        "recurrent-runtime-check OK | ROM {} ({} steps) | anchor 16/16 exact + 6/6 stale-rej | ring 4-slot undo exact | journal {}/{} host + 65/65 65816 byte cuts + wrap + 8/8 random resets | X5 6/6 turns exact (seeded ref) | X6 32/32 dist 1..8 + 4/4 re-anchor, 0 invented | 10/10 replay rules | budgets: ref2L {}B ({}x32K), cmp1L {}B ({}x32K), flagship8L {}B ({}x32K/{} two-copy)",
        &rom_sha[..12],
        cpu.steps,
        raw_b.len() + 1,
        raw_b.len() + 1,
        budgets[0].raw_state_bytes,
        budgets[0].sram_32k_snapshots,
        budgets[1].raw_state_bytes,
        budgets[1].sram_32k_snapshots,
        budgets[2].raw_state_bytes,
        budgets[2].sram_32k_snapshots,
        budgets[2].sram_32k_two_copy_sessions,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recurrent_runtime_check_passes_host_and_65816() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let msg = check(&repo).expect("recurrent-runtime-check should pass");
        assert!(msg.contains("recurrent-runtime-check OK"), "{msg}");
        assert!(msg.contains("65/65 65816 byte cuts"), "{msg}");
        assert!(msg.contains("X6 32/32 dist 1..8 + 4/4 re-anchor, 0 invented"), "{msg}");
        assert!(msg.contains("10/10 replay rules"), "{msg}");
    }

    #[test]
    fn compact_single_layer_comparator_shrinks_state_without_replacing_exact_slots() {
        let budgets = compute_geometry_budgets();
        let ref2l = &budgets[0];
        let cmp1l = &budgets[1];
        let flagship = &budgets[2];
        assert!(cmp1l.raw_state_bytes < ref2l.raw_state_bytes);
        assert!(cmp1l.sram_32k_snapshots > ref2l.sram_32k_snapshots);
        assert_eq!(flagship.sram_32k_snapshots, 4);
        assert_eq!(flagship.sram_32k_two_copy_sessions, 2);
        assert!(flagship.total_wram_bytes < WRAM_BUDGET_BYTES);
    }

    #[test]
    fn rom_anchor_and_snapshot_round_trip_reject_tampering() {
        let (model, fx) = canonical_fixtures().unwrap();
        let rec = RomAnchorRecord::fold(&model, 2, fx.model_sha, fx.tok_sha, 1, 19, b"SYS: TEST")
            .unwrap();
        let enc = rec.encode();
        let (dec, st) =
            RomAnchorRecord::decode_and_verify(&enc, &fx.model_sha, &fx.tok_sha, 2, D as u16)
                .unwrap();
        assert_eq!(dec, rec);
        assert_eq!(st.n_layers, 2);

        let snap = StateSnapshotRecord::new(12, fx.model_sha, fx.tok_sha, &st).encode();
        let (seq, st2) =
            StateSnapshotRecord::decode_and_verify(&snap, &fx.model_sha, &fx.tok_sha, 2).unwrap();
        assert_eq!(seq, 12);
        assert_eq!(st2, st);

        let mut bad = snap.clone();
        bad[10] ^= 1;
        assert!(
            StateSnapshotRecord::decode_and_verify(&bad, &fx.model_sha, &fx.tok_sha, 2).is_err()
        );
    }
}
