//! Float and integer references for stories260K.
//!
//! The integer path is the Tokens4NES forward pass: Q4.11 residual, Q6.9 attention
//! scores stored as Q_QK, per-row scales, and the same LUTs. The matvec is the
//! signed product. It does not use the NES offset-binary correction.
//! Context on this reference is 256 positions, the SNES baseline. The float
//! cache still covers the trained 512.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use crate::convert::{self, DIM, MatrixShape, N_LAYERS, VOCAB};

pub const Q_RES: i32 = 11;
pub const Q_QK: i32 = 9;
pub const MAX_POS: usize = 256;

pub const RECEIPT_PROMPTS: [(&str, &str); 5] = [
    ("bos_only", ""),
    ("once_upon", "Once upon a time"),
    ("one_day", "One day, a little"),
    ("lily_had", "Lily had a"),
    ("tim_went", "Tim went to the"),
];

/// Matrix kinds for the signed-overflow fix-up counter. `qk` is the int8
/// query-key dot. The attention value mix is not in this list: its summand
/// is a scaled probability, not an int8 product.
pub const FIXUP_KINDS: [&str; 9] = ["wq", "wk", "wv", "wo", "w1", "w3", "w2", "classifier", "qk"];

pub const FIX_WQ: usize = 0;
pub const FIX_WK: usize = 1;
pub const FIX_WV: usize = 2;
pub const FIX_WO: usize = 3;
pub const FIX_W1: usize = 4;
pub const FIX_W3: usize = 5;
pub const FIX_W2: usize = 6;
pub const FIX_CLASSIFIER: usize = 7;
pub const FIX_QK: usize = 8;

#[derive(Clone, Debug)]
pub struct WorstRow {
    pub fixups: u32,
    pub n_in: u32,
    pub ppm: u64,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct FixupSnapshot {
    pub macs: [u64; 9],
    pub true_fixups: [u64; 9],
    pub latch_fixups: [u64; 9],
    pub worst_true_count: [WorstRow; 9],
    pub worst_true_rate: [WorstRow; 9],
    pub worst_latch_count: [WorstRow; 9],
    pub worst_latch_rate: [WorstRow; 9],
}

struct FixupMeter {
    place: String,
    kind: usize,
    macs: [u64; 9],
    true_fixups: [u64; 9],
    latch_fixups: [u64; 9],
    worst_true_count: [WorstRow; 9],
    worst_true_rate: [WorstRow; 9],
    worst_latch_count: [WorstRow; 9],
    worst_latch_rate: [WorstRow; 9],
}

fn blank_worst() -> WorstRow {
    WorstRow {
        fixups: 0,
        n_in: 0,
        ppm: 0,
        label: String::new(),
    }
}

fn blank_worsts() -> [WorstRow; 9] {
    std::array::from_fn(|_| blank_worst())
}

fn ppm(fixups: u32, n_in: u32) -> u64 {
    if n_in == 0 {
        0
    } else {
        u64::from(fixups) * 1_000_000 / u64::from(n_in)
    }
}

fn consider_count(slot: &mut WorstRow, fixups: u32, n_in: u32, rate: u64, label: &str) {
    if fixups > slot.fixups {
        slot.fixups = fixups;
        slot.n_in = n_in;
        slot.ppm = rate;
        slot.label = label.to_string();
    }
}

fn consider_rate(slot: &mut WorstRow, fixups: u32, n_in: u32, rate: u64, label: &str) {
    if rate > slot.ppm {
        slot.fixups = fixups;
        slot.n_in = n_in;
        slot.ppm = rate;
        slot.label = label.to_string();
    }
}

impl FixupMeter {
    fn new() -> Self {
        Self {
            place: String::new(),
            kind: 0,
            macs: [0; 9],
            true_fixups: [0; 9],
            latch_fixups: [0; 9],
            worst_true_count: blank_worsts(),
            worst_true_rate: blank_worsts(),
            worst_latch_count: blank_worsts(),
            worst_latch_rate: blank_worsts(),
        }
    }

    fn snapshot(&self) -> FixupSnapshot {
        FixupSnapshot {
            macs: self.macs,
            true_fixups: self.true_fixups,
            latch_fixups: self.latch_fixups,
            worst_true_count: self.worst_true_count.clone(),
            worst_true_rate: self.worst_true_rate.clone(),
            worst_latch_count: self.worst_latch_count.clone(),
            worst_latch_rate: self.worst_latch_rate.clone(),
        }
    }
}

pub fn crc16_ccitt(data: &[u8], init: u16) -> u16 {
    let mut crc = init;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

#[inline]
pub fn clamp_i16(val: i64, sat_counter: &mut usize) -> i16 {
    if val > 32767 {
        *sat_counter += 1;
        32767
    } else if val < -32768 {
        *sat_counter += 1;
        -32768
    } else {
        val as i16
    }
}

#[inline]
pub fn rshift_round_signed(val: i64, shift: i32) -> i64 {
    if shift == 0 {
        val
    } else if shift < 0 {
        val << (-shift)
    } else if val >= 0 {
        (val + (1_i64 << (shift - 1))) >> shift
    } else {
        -(((-val) + (1_i64 << (shift - 1))) >> shift)
    }
}

/// One row of `matvec_rescale`: combined mantissa, round-half-up shift, sign, clamp.
pub fn rescale_acc(
    acc: i64,
    m_x: u8,
    e_x: u8,
    m_w: u8,
    e_w: u8,
    out_q: i32,
    sat_counter: &mut usize,
) -> i16 {
    if m_x == 0 || m_w == 0 || acc == 0 {
        return 0;
    }
    let m_comb = (i64::from(m_x) * i64::from(m_w) + 128) >> 8;
    let shift = i32::from(e_x) + i32::from(e_w) - 8 - out_q;
    let neg = acc < 0;
    let prod = acc.abs() * m_comb;
    let mut val = if shift > 0 {
        (prod + (1_i64 << (shift - 1))) >> shift
    } else if shift < 0 {
        prod << (-shift)
    } else {
        prod
    };
    if neg {
        val = -val;
    }
    clamp_i16(val, sat_counter)
}

/// Q6 attention score for one length-8 query-key dot.
///
/// `m_sc` is the combined mantissa times 181, the same round-half-up
/// shift the forward pass uses. A zero mantissa is a zero score.
pub fn qk_score_q6(dot: i64, mq: u8, eq: u8, mk: u8, ek: u8, sat: &mut usize) -> i16 {
    if mq == 0 || mk == 0 {
        return 0;
    }
    let m_qk = (i64::from(mq) * i64::from(mk) + 128) >> 8;
    let m_sc = (m_qk * 181 + 128) >> 8;
    let sh_sc = i32::from(eq) + i32::from(ek) - 13;
    clamp_i16(rshift_round_signed(dot * m_sc, sh_sc), sat)
}

/// Weight applied to one V byte. `pt` is a softmax probability, 0 to 255.
/// The shift lines V up with the smallest live exponent. This is not an
/// int8-by-int8 product.
pub fn av_pw(pt: i64, mv: u8, ev: u8, min_ev: u8) -> i64 {
    if pt == 0 || mv == 0 {
        return 0;
    }
    let ediff = i32::from(ev) - i32::from(min_ev);
    if ediff < 16 {
        ((pt * i64::from(mv)) + (1_i64 << (ediff + 7))) >> (ediff + 8)
    } else {
        0
    }
}

pub fn softmax_u8_lut(scores_q6: &[i16], exp_lut: &[u16]) -> Vec<u8> {
    let weights = softmax_weights(scores_q6, exp_lut);
    let z: u32 = weights.iter().sum();
    if z == 0 {
        return (0..scores_q6.len())
            .map(|i| if i == 0 { 255 } else { 0 })
            .collect();
    }
    let half_z = z >> 1;
    weights
        .into_iter()
        .map(|w| ((w * 255 + half_z) / z).min(255) as u8)
        .collect()
}

pub(crate) fn softmax_weights(scores_q6: &[i16], exp_lut: &[u16]) -> Vec<u32> {
    let max_s = i32::from(*scores_q6.iter().max().unwrap_or(&0));
    scores_q6.iter().map(|&score| {
        let delta = max_s-i32::from(score);
        if delta >= 768 { 0 } else { u32::from(exp_lut[delta as usize]) }
    }).collect()
}

pub struct HeadIn<'a> {
    pub q: &'a [i8],
    pub mq: u8,
    pub eq: u8,
    pub keys: &'a [[i8; 8]],
    pub mk: &'a [u8],
    pub ek: &'a [u8],
    pub vals: &'a [[i8; 8]],
    pub mv: &'a [u8],
    pub ev: &'a [u8],
}

/// One head: length-8 dots, Q6 scores, softmax, then the V mix.
/// The dot is the plain integer product. The cartridge bench reconstructs
/// the same value from the 24-bit accumulator.
pub fn attend_head(head: &HeadIn<'_>, exp_lut: &[u16]) -> [i16; 8] {
    let mut sat = 0_usize;
    let mut scores = Vec::with_capacity(head.keys.len());
    for (t, key) in head.keys.iter().enumerate() {
        let mut dot = 0_i64;
        for (&q_val, &k_val) in head.q.iter().zip(key.iter()) {
            dot += i64::from(q_val) * i64::from(k_val);
        }
        scores.push(qk_score_q6(
            dot, head.mq, head.eq, head.mk[t], head.ek[t], &mut sat,
        ));
    }
    let probs = softmax_u8_lut(&scores, exp_lut);
    let mut min_ev = 255_u8;
    for t in 0..head.vals.len() {
        if head.mv[t] != 0 && head.ev[t] < min_ev {
            min_ev = head.ev[t];
        }
    }
    let mut out = [0_i16; 8];
    if min_ev < 255 {
        let mut acc = [0_i64; 8];
        for (t, &p) in probs.iter().enumerate() {
            let pw = av_pw(i64::from(p), head.mv[t], head.ev[t], min_ev);
            if pw == 0 {
                continue;
            }
            for (slot, &v_val) in acc.iter_mut().zip(head.vals[t].iter()) {
                *slot += pw * i64::from(v_val);
            }
        }
        let sh = i32::from(min_ev) - Q_RES;
        for d in 0..8 {
            out[d] = clamp_i16(rshift_round_signed(acc[d], sh), &mut sat);
        }
    }
    out
}

pub fn lfsr16_next(mut state: u16) -> u16 {
    if state == 0 {
        state = 0xACE1;
    }
    let lsb = state & 1;
    state >>= 1;
    if lsb != 0 {
        state ^= 0xB400;
    }
    state
}

pub fn crc16_update_token(crc: u16, token_id: u16) -> u16 {
    let bytes = [(token_id & 0xFF) as u8, ((token_id >> 8) & 0xFF) as u8];
    crc16_ccitt(&bytes, crc)
}

pub struct Tokenizer {
    pub vocab: Vec<Vec<u8>>,
    pub scores: Vec<f32>,
}

/// Byte-pair encode. The same routine `Tokenizer::encode` calls.
///
/// A repeated piece keeps the highest index. Merge ranking is a strict `f32`
/// greater-than, so an equal score keeps the earlier pair. Byte fallback is
/// `byte + 3` and then indexes `vocab` on the next merge, which panics when
/// that id is outside the table. Callers that hit fallback must land inside
/// the vocabulary, matching the llama2.c encoder this copies.
pub fn bpe_encode(
    vocab: &[Vec<u8>],
    scores: &[f32],
    text: &str,
    bos: bool,
    eos: bool,
) -> Vec<usize> {
    let mut str_to_id: HashMap<Vec<u8>, usize> = HashMap::with_capacity(vocab.len());
    for (i, piece) in vocab.iter().enumerate() {
        str_to_id.insert(piece.clone(), i);
    }
    let mut tokens = Vec::new();
    if bos {
        tokens.push(1);
    }
    if !text.is_empty() {
        if let Some(&sp) = str_to_id.get(b" ".as_slice()) {
            tokens.push(sp);
        }
        let raw = text.as_bytes();
        let mut i = 0_usize;
        while i < raw.len() {
            let b0 = raw[i];
            let clen = if b0 < 0x80 {
                1
            } else if (b0 & 0xE0) == 0xC0 {
                2
            } else if (b0 & 0xF0) == 0xE0 {
                3
            } else {
                4
            };
            let end = (i + clen).min(raw.len());
            let ch = &raw[i..end];
            i = end;
            if let Some(&tid) = str_to_id.get(ch) {
                tokens.push(tid);
            } else {
                for &b in ch {
                    tokens.push(usize::from(b) + 3);
                }
            }
        }
        loop {
            let mut best_score = -1e10_f32;
            let mut best_id = 0_usize;
            let mut best_idx: Option<usize> = None;
            for idx in 0..tokens.len().saturating_sub(1) {
                let mut merged = vocab[tokens[idx]].clone();
                merged.extend_from_slice(&vocab[tokens[idx + 1]]);
                if let Some(&mid) = str_to_id.get(&merged)
                    && scores[mid] > best_score
                {
                    best_score = scores[mid];
                    best_id = mid;
                    best_idx = Some(idx);
                }
            }
            if let Some(bi) = best_idx {
                tokens[bi] = best_id;
                tokens.remove(bi + 1);
            } else {
                break;
            }
        }
    }
    if eos {
        tokens.push(2);
    }
    tokens
}

impl Tokenizer {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = read_capped(path, convert::TOK_READ_CAP)?;
        Self::from_bytes(&raw)
    }

    pub(crate) fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 4 {
            return Err("tokenizer file truncated".to_string());
        }
        let mut pos = 4_usize;
        let mut vocab = Vec::with_capacity(VOCAB);
        let mut scores = Vec::with_capacity(VOCAB);
        for i in 0..VOCAB {
            if pos + 8 > raw.len() {
                return Err(format!("tokenizer truncated at entry {i}"));
            }
            let sc = f32::from_le_bytes(raw[pos..pos + 4].try_into().unwrap());
            let slen = i32::from_le_bytes(raw[pos + 4..pos + 8].try_into().unwrap());
            pos += 8;
            if slen < 0 {
                return Err(format!("negative tokenizer length {slen} at {i}"));
            }
            let end = pos
                .checked_add(slen as usize)
                .ok_or_else(|| format!("tokenizer length overflow at {i}"))?;
            if end > raw.len() {
                return Err(format!("tokenizer length {slen} overruns at {i}"));
            }
            let piece = raw[pos..end].to_vec();
            pos = end;
            vocab.push(piece);
            scores.push(sc);
        }
        Ok(Self { vocab, scores })
    }

    pub fn decode(&self, prev_token: usize, token: usize) -> String {
        String::from_utf8_lossy(&self.decode_bytes(prev_token, token)).into_owned()
    }

    pub(crate) fn decode_bytes(&self, prev_token: usize, token: usize) -> std::borrow::Cow<'_, [u8]> {
        let mut piece: &[u8] = &self.vocab[token];
        if prev_token == 1 && piece.starts_with(b" ") {
            piece = &piece[1..];
        }
        if piece.len() == 6
            && piece.starts_with(b"<0x")
            && piece.ends_with(b">")
            && let Ok(hex) = std::str::from_utf8(&piece[3..5])
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            return std::borrow::Cow::Owned(vec![b]);
        }
        std::borrow::Cow::Borrowed(piece)
    }

    pub fn decode_ids(&self, ids: &[usize]) -> String {
        let mut out = String::new();
        let mut prev = 1_usize;
        for &tid in ids {
            if tid == 1 || tid == 2 {
                prev = tid;
                continue;
            }
            out.push_str(&self.decode(prev, tid));
            prev = tid;
        }
        out
    }

    pub fn encode(&self, text: &str, bos: bool, eos: bool) -> Vec<usize> {
        bpe_encode(&self.vocab, &self.scores, text, bos, eos)
    }
}

#[derive(Clone, Copy)]
struct FloatShape {
    dim: usize,
    hidden: usize,
    layers: usize,
    heads: usize,
    kv_heads: usize,
    context: usize,
}

const FLOAT_CHECKPOINT_CAP: usize = 64 * 1024 * 1024;

impl FloatShape {
    fn from_header(header: [i32; 7]) -> Result<Self, String> {
        let [dim, hidden, layers, heads, kv_heads, vocab, context] = header;
        let bad_geometry = || format!("unsupported float checkpoint geometry {header:?}");
        if vocab.unsigned_abs() as usize != VOCAB
            || [dim, hidden, layers, heads, kv_heads].iter().any(|&n| n <= 0)
            || context < 2
        {
            return Err(bad_geometry());
        }
        let [dim, hidden, layers, heads, kv_heads, _, context] = header.map(|n| n as usize);
        if !dim.is_multiple_of(heads)
            || !(dim / heads).is_multiple_of(2)
            || !heads.is_multiple_of(kv_heads)
        {
            return Err(bad_geometry());
        }
        Ok(Self {
            dim,
            hidden,
            layers,
            heads,
            kv_heads,
            context,
        })
    }

    fn tensor_counts(self, tied: bool) -> Result<[usize; 13], String> {
        let Self { dim, hidden, layers, heads, kv_heads, context } = self;
        let head = dim / heads;
        let kv = head * kv_heads;
        let product = |factors: &[usize]| {
            factors
                .iter()
                .try_fold(1usize, |n, &x| n.checked_mul(x))
                .ok_or("float checkpoint tensor size overflow")
        };
        // llama2.c v0 family order, including legacy RoPE and optional output head.
        Ok([
            product(&[VOCAB, dim])?,
            product(&[layers, dim])?,
            product(&[layers, dim, dim])?,
            product(&[layers, kv, dim])?,
            product(&[layers, kv, dim])?,
            product(&[layers, dim, dim])?,
            product(&[layers, dim])?,
            product(&[layers, hidden, dim])?,
            product(&[layers, dim, hidden])?,
            product(&[layers, hidden, dim])?,
            dim,
            product(&[context, head])?,
            if tied { 0 } else { product(&[VOCAB, dim])? },
        ])
    }
}

#[derive(Clone)]
pub struct FloatTransformer {
    shape: FloatShape,
    classifier: Option<Vec<f32>>,
    emb: Vec<f32>,
    rms_att: Vec<f32>,
    wq: Vec<f32>,
    wk: Vec<f32>,
    wv: Vec<f32>,
    wo: Vec<f32>,
    rms_ffn: Vec<f32>,
    w1: Vec<f32>,
    w2: Vec<f32>,
    w3: Vec<f32>,
    rms_final: Vec<f32>,
    key_cache: Vec<f32>,
    val_cache: Vec<f32>,
}

fn rmsnorm_f32(x: &[f32], w: &[f32]) -> Vec<f32> {
    let ss: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / (x.len() as f64);
    let inv = (1.0 / (ss + 1e-5).sqrt()) as f32;
    x.iter()
        .zip(w.iter())
        .map(|(&xi, &wi)| (xi * inv) * wi)
        .collect()
}

fn matmul_f32(w: &[f32], x: &[f32], n_out: usize, n_in: usize) -> Vec<f32> {
    let mut out = vec![0.0_f32; n_out];
    for r in 0..n_out {
        let row = &w[r * n_in..(r + 1) * n_in];
        let mut s = 0.0_f32;
        for c in 0..n_in {
            s += row[c] * x[c];
        }
        out[r] = s;
    }
    out
}

pub fn softmax_f64(x: &[f64]) -> Vec<f64> {
    let m = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let ex: Vec<f64> = x.iter().map(|&v| (v - m).exp()).collect();
    let sum: f64 = ex.iter().sum();
    ex.into_iter().map(|v| v / sum).collect()
}

/// Inclusive current position, with disjoint leading sinks and recent keys.
#[derive(Clone, Copy)]
pub(crate) struct AttentionWindow { pub recent: usize, pub sinks: usize }

impl AttentionWindow {
    pub const FULL: Self = Self { recent: usize::MAX, sinks: 0 };
    fn keys(self, pos: usize) -> impl Iterator<Item = usize> + Clone {
        let end = pos + 1;
        let recent = end.saturating_sub(self.recent);
        (0..self.sinks.min(recent)).chain(recent..end)
    }
}

impl FloatTransformer {
    pub fn load(model_path: &Path) -> Result<Self, String> {
        let raw = read_capped(model_path, convert::MODEL_READ_CAP)?;
        Self::decode_stock(&raw)
    }

    pub(crate) fn decode_stock(raw: &[u8]) -> Result<Self, String> {
        Self::decode(raw, Self::STOCK_HEADER)
    }

    const STOCK_HEADER: [i32; 7] = [64, 172, 5, 8, 4, 512, 512];

    pub(crate) fn load_cart_candidate(path: &Path, digest: &str) -> Result<Self, String> {
        let raw = read_capped(path, convert::MODEL_READ_CAP)?;
        if crate::sfc::sha256_hex(&raw) != digest {
            return Err("cartridge candidate SHA-256 mismatch".into());
        }
        // Check before the trainer decoder caps the live cache at MAX_POS.
        if Self::header(&raw)? != Self::STOCK_HEADER {
            return Err("probe-cart requires the tied 260K stock shape".into());
        }
        Self::decode_trainer_candidate(&raw)
    }

    pub(crate) fn load_tiny1m(path: &Path) -> Result<Self, String> {
        let raw = read_capped(path, 3_805_724)?;
        if crate::sfc::sha256_hex(&raw)
            != "80ba15bd7feed5f78c13c33bac83992617ff030661f16abbfed8fba0a6e335c1"
        {
            return Err("tiny1m candidate SHA-256 mismatch".into());
        }
        Self::decode(&raw, [128, 352, 4, 2, 2, -512, 256])
    }

    pub(crate) fn load_trainer_candidate(path: &Path, expected_digest: &str) -> Result<Self, String> {
        let raw = read_capped(path, FLOAT_CHECKPOINT_CAP)?;
        if crate::sfc::sha256_hex(&raw) != expected_digest {
            return Err("trainer candidate SHA-256 mismatch".into());
        }
        Self::decode_trainer_candidate(&raw)
    }

    fn header(raw: &[u8]) -> Result<[i32; 7], String> {
        let bytes: &[u8; 28] = raw.first_chunk().ok_or("model truncated")?;
        Ok(std::array::from_fn(|i| {
            i32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
        }))
    }

    fn decode(raw: &[u8], expected: [i32; 7]) -> Result<Self, String> {
        if Self::header(raw)? != expected {
            return Err("unsupported float checkpoint header".into());
        }
        Self::decode_shape(raw, expected, usize::MAX)
    }

    fn decode_trainer_candidate(raw: &[u8]) -> Result<Self, String> {
        let header = Self::header(raw)?;
        if header[5] != VOCAB as i32 {
            return Err("trainer candidate requires the tied tok512 classifier".into());
        }
        Self::decode_shape(raw, header, MAX_POS)
    }

    fn decode_shape(raw: &[u8], header: [i32; 7], cache_limit: usize) -> Result<Self, String> {
        let mut shape = FloatShape::from_header(header)?;
        let tied = header[5] > 0;
        let counts = shape.tensor_counts(tied)?;
        let expected_bytes = counts
            .iter()
            .try_fold(28usize, |total, &count| total.checked_add(count.checked_mul(4)?))
            .ok_or("float checkpoint byte length overflow")?;
        if expected_bytes != raw.len() {
            return Err(format!("float checkpoint is {} bytes, expected {expected_bytes}", raw.len()));
        }
        shape.context = shape.context.min(cache_limit);
        let kv = shape.dim / shape.heads * shape.kv_heads;
        let cache_len = shape
            .layers
            .checked_mul(shape.context)
            .and_then(|n| n.checked_mul(kv))
            .filter(|&n| n <= FLOAT_CHECKPOINT_CAP / (2 * std::mem::size_of::<f32>()))
            .ok_or("float key/value cache exceeds 64 MiB")?;
        let mut pos = 28;
        let mut take = |count: usize| {
            let (start, end) = (pos, pos + count * 4);
            pos = end;
            &raw[start..end]
        };
        let floats = |bytes: &[u8]| -> Result<Vec<f32>, String> {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| {
                    let value = f32::from_le_bytes(*bytes);
                    value.is_finite().then_some(value).ok_or_else(|| "nonfinite float checkpoint weight".into())
                })
                .collect()
        };
        let [emb, rms_att, wq, wk, wv, wo, rms_ffn, w1, w2, w3, rms_final, rope, classifier] = counts;
        let emb = floats(take(emb))?;
        let rms_att = floats(take(rms_att))?;
        let wq = floats(take(wq))?;
        let wk = floats(take(wk))?;
        let wv = floats(take(wv))?;
        let wo = floats(take(wo))?;
        let rms_ffn = floats(take(rms_ffn))?;
        let w1 = floats(take(w1))?;
        let w2 = floats(take(w2))?;
        let w3 = floats(take(w3))?;
        let rms_final = floats(take(rms_final))?;
        let _legacy_rope = take(rope);
        let classifier = if tied {
            None
        } else {
            Some(floats(take(classifier))?)
        };
        debug_assert_eq!(pos, expected_bytes);
        Ok(Self {
            shape,
            classifier,
            emb,
            rms_att,
            wq,
            wk,
            wv,
            wo,
            rms_ffn,
            w1,
            w2,
            w3,
            rms_final,
            key_cache: vec![0.0; cache_len],
            val_cache: vec![0.0; cache_len],
        })
    }

    pub(crate) fn context(&self) -> usize {
        self.shape.context
    }

    /// Symmetric int8 weights dequantized per row, retaining float activations.
    pub(crate) fn weight_only_control(&self, quantize_input_embeddings: bool) -> Self {
        let mut result = self.clone();
        let dim = self.shape.dim;
        fn round_rows(matrix: &mut [f32], width: usize) {
            for row in matrix.chunks_exact_mut(width) {
                let scale = row.iter().fold(0.0_f32, |m, x| m.max(x.abs())) / 127.0;
                if scale > 0.0 {
                    for x in row {
                        *x = (*x / scale).round_ties_even().clamp(-127.0, 127.0) * scale;
                    }
                }
            }
        }
        if quantize_input_embeddings {
            round_rows(&mut result.emb, dim);
        } else if result.classifier.is_none() {
            // The released stock head is tied. The study rounds its output
            // rows while retaining the original float rows for token lookup.
            result.classifier = Some(result.emb.clone());
        }
        for matrix in [
            &mut result.wq,
            &mut result.wk,
            &mut result.wv,
            &mut result.wo,
            &mut result.w1,
            &mut result.w3,
        ] {
            round_rows(matrix, dim);
        }
        round_rows(&mut result.w2, self.shape.hidden);
        if let Some(classifier) = &mut result.classifier {
            round_rows(classifier, dim);
        }
        result
    }

    pub fn reset_cache(&mut self) {
        self.key_cache.fill(0.0);
        self.val_cache.fill(0.0);
    }

    pub fn forward(&mut self, token: usize, pos: usize) -> Vec<f32> {
        self.forward_window(token, pos, AttentionWindow::FULL)
    }

    pub(crate) fn forward_window(
        &mut self,
        token: usize,
        pos: usize,
        window: AttentionWindow,
    ) -> Vec<f32> {
        let xf = self.classifier_input(token, pos, window);
        matmul_f32(
            self.output_matrix(),
            &xf,
            VOCAB,
            self.shape.dim,
        )
    }

    pub(crate) fn classifier_input(
        &mut self, token: usize, pos: usize, window: AttentionWindow,
    ) -> Vec<f32> {
        let x = self.final_residual(token, pos, window);
        rmsnorm_f32(&x, &self.rms_final)
    }

    pub(crate) fn output_matrix(&self) -> &[f32] {
        self.classifier.as_deref().unwrap_or(&self.emb)
    }

    pub(crate) fn final_residual(&mut self, token: usize, pos: usize, window: AttentionWindow) -> Vec<f32> {
        let FloatShape {
            dim,
            hidden,
            layers,
            heads,
            kv_heads,
            context,
        } = self.shape;
        let head_size = dim / heads;
        let kv = head_size * kv_heads;
        let q_stride = dim * dim;
        let kv_stride = kv * dim;
        let ff_stride = hidden * dim;
        let mut x = self.emb[token * dim..(token + 1) * dim].to_vec();
        for l in 0..layers {
            let xb = rmsnorm_f32(&x, &self.rms_att[l * dim..(l + 1) * dim]);
            let mut q = matmul_f32(&self.wq[l * q_stride..(l + 1) * q_stride], &xb, dim, dim);
            let mut k = matmul_f32(&self.wk[l * kv_stride..(l + 1) * kv_stride], &xb, kv, dim);
            let v = matmul_f32(&self.wv[l * kv_stride..(l + 1) * kv_stride], &xb, kv, dim);
            for i in (0..dim).step_by(2) {
                let head_dim = i % head_size;
                let freq = 1.0_f64 / 10000.0_f64.powf((head_dim as f64) / head_size as f64);
                let val = (pos as f64) * freq;
                let (fcr, fci) = (val.cos(), val.sin());
                let (q0, q1) = (q[i] as f64, q[i + 1] as f64);
                q[i] = (q0 * fcr - q1 * fci) as f32;
                q[i + 1] = (q0 * fci + q1 * fcr) as f32;
                if i < kv {
                    let (k0, k1) = (k[i] as f64, k[i + 1] as f64);
                    k[i] = (k0 * fcr - k1 * fci) as f32;
                    k[i + 1] = (k0 * fci + k1 * fcr) as f32;
                }
            }
            let cache_off = (l * context + pos) * kv;
            self.key_cache[cache_off..cache_off + kv].copy_from_slice(&k);
            self.val_cache[cache_off..cache_off + kv].copy_from_slice(&v);
            let mut xb_att = vec![0.0_f32; dim];
            let scale = (1.0_f64 / (head_size as f64).sqrt()) as f32;
            for h in 0..heads {
                let qh = &q[h * head_size..(h + 1) * head_size];
                let kvh = (h / (heads / kv_heads)) * head_size;
                let mut att = Vec::with_capacity(pos + 1);
                for t in window.keys(pos) {
                    let ko = (l * context + t) * kv + kvh;
                    let mut s = 0.0_f32;
                    for (&k_val, &q_val) in self.key_cache[ko..ko + head_size].iter().zip(qh.iter()) {
                        s += k_val * q_val;
                    }
                    att.push((s * scale) as f64);
                }
                let probs = softmax_f64(&att);
                for (t, &p64) in window.keys(pos).zip(&probs) {
                    let p = p64 as f32;
                    let vo = (l * context + t) * kv + kvh;
                    for d in 0..head_size {
                        xb_att[h * head_size + d] += p * self.val_cache[vo + d];
                    }
                }
            }
            let xb2 = matmul_f32(
                &self.wo[l * q_stride..(l + 1) * q_stride],
                &xb_att,
                dim,
                dim,
            );
            for i in 0..dim {
                x[i] += xb2[i];
            }
            let xb = rmsnorm_f32(&x, &self.rms_ffn[l * dim..(l + 1) * dim]);
            let hb = matmul_f32(
                &self.w1[l * ff_stride..(l + 1) * ff_stride],
                &xb,
                hidden,
                dim,
            );
            let hb2 = matmul_f32(
                &self.w3[l * ff_stride..(l + 1) * ff_stride],
                &xb,
                hidden,
                dim,
            );
            let mut gated = vec![0.0_f32; hidden];
            for i in 0..hidden {
                let v = hb[i] as f64;
                let silu = (v / (1.0 + (-v).exp())) as f32;
                gated[i] = silu * hb2[i];
            }
            let w2o = matmul_f32(
                &self.w2[l * ff_stride..(l + 1) * ff_stride],
                &gated,
                dim,
                hidden,
            );
            for i in 0..dim {
                x[i] += w2o[i];
            }
        }
        x
    }
}

pub struct QMatrix {
    pub n_in: usize,
    pub n_out: usize,
    pub w: Vec<i8>,
    pub sm: Vec<u8>,
    pub se: Vec<u8>,
}

impl QMatrix {
    pub(crate) fn embedding_q11(&self, token: usize, sat: &mut usize) -> Vec<i16> {
        self.embedding_fixed(token, Q_RES, sat)
    }

    fn embedding_fixed(&self, token: usize, bits: i32, sat: &mut usize) -> Vec<i16> {
        let mw = self.sm[token] as i64;
        let shift = (self.se[token] as i32) - bits;
        let mut x = Vec::with_capacity(self.n_in);
        let row = &self.w[token * self.n_in..(token + 1) * self.n_in];
        for &qij in row {
            let val = rshift_round_signed((qij as i64) * mw, shift);
            x.push(clamp_i16(val, sat));
        }
        x
    }
}

pub struct IntLayer {
    pub wq: QMatrix,
    pub wk: QMatrix,
    pub wv: QMatrix,
    pub wo: QMatrix,
    pub w1: QMatrix,
    pub w3: QMatrix,
    pub w2: QMatrix,
    pub rms_att: [i16; DIM],
    pub rms_ffn: [i16; DIM],
}

pub(crate) struct KvSnapshot {
    k_q: Vec<i8>,
    k_m: Vec<u8>,
    k_e: Vec<u8>,
    v_q: Vec<i8>,
    v_m: Vec<u8>,
    v_e: Vec<u8>,
}

fn push_slot(out: &mut Vec<u8>, q: &[i8], scale_m: &[u8], scale_e: &[u8], slot: usize) {
    let base = slot * 32;
    for &b in &q[base..base + 32] {
        out.push(b as u8);
    }
    out.push(scale_m[slot]);
    out.push(scale_e[slot]);
}

fn pull_slot(
    packed: &[u8],
    off: usize,
    q: &mut [i8],
    scale_m: &mut [u8],
    scale_e: &mut [u8],
    slot: usize,
) -> Result<usize, String> {
    if off + 34 > packed.len() {
        return Err("prefix KV ended inside a slot".to_string());
    }
    let base = slot * 32;
    for i in 0..32 {
        q[base + i] = packed[off + i] as i8;
    }
    scale_m[slot] = packed[off + 32];
    scale_e[slot] = packed[off + 33];
    Ok(off + 34)
}

fn copy_kv<T: Copy>(name: &str, dst: &mut [T], src: &[T]) -> Result<(), String> {
    if dst.len() != src.len() {
        return Err(format!(
            "KV snapshot {name} has {} elements, cache has {}",
            src.len(),
            dst.len()
        ));
    }
    dst.copy_from_slice(src);
    Ok(())
}

#[derive(Default)]
pub struct ProjectionInput {
    pub keys: Vec<i16>,
    pub values: Vec<i16>,
    pub kv_saturation: usize,
    pub rotated_q: Vec<i16>,
    pub rotated_k: Vec<i16>,
    pub rope_saturation: usize,
    pub packed_query: Vec<u8>,
    pub packed_kv: Vec<u8>,
    pub attention_mix: Vec<i16>,
    pub wo: Vec<i16>,
    pub post_attention: Vec<i16>,
    pub ffn_hidden: [Vec<i16>;2],
    pub gated: Vec<i16>,
    pub layer_end: Vec<i16>,
    pub ffn_clamps:[usize;2],
    pub attention_clamps: [usize;3],
    pub bytes: Vec<i8>,
    pub scale: (u8,u8),
    pub output: Vec<i16>,
    pub saturated: usize,
}

enum Classifier<'a> {
    Full,
    Skip,
    Rows(&'a [usize]),
}

enum AttentionExperiment<'a> {
    Mass(&'a mut crate::attention_mass::Study),
    Pair(&'a mut paired_heads::Replay),
}

#[path = "student_gradient.rs"]
pub(crate) mod student_gradient;
pub(crate) mod candidate;

#[path = "paired_heads.rs"]
pub(crate) mod paired_heads;

pub struct IntTransformer {
    pub sq256: Vec<u16>,
    pub rsqrt: Vec<u16>,
    pub exp_lut: Vec<u16>,
    pub sig_lut: Vec<u8>,
    pub rope_cos: Vec<i16>,
    pub rope_sin: Vec<i16>,
    recip128: [i32; 128],
    scale_m128: [u8; 128],
    pub emb: QMatrix,
    pub layers: Vec<IntLayer>,
    pub rms_final: [i16; DIM],
    k_cache_q: Vec<i8>,
    k_cache_m: Vec<u8>,
    k_cache_e: Vec<u8>,
    v_cache_q: Vec<i8>,
    v_cache_m: Vec<u8>,
    v_cache_e: Vec<u8>,
    window: AttentionWindow,
    pub residual_sat: usize,
    pub other_sat: usize,
    /// The RMSNorm output clamps, also counted in `other_sat`. T3 names
    /// them separately: the cartridge rule clamps there by design.
    pub norm_sat: usize,
    pub max_abs_res_q11: i32,
    pub max_abs_qk_q9: i32,
    /// Prompt tokens whose final RMSNorm and classifier were not run.
    pub logits_skipped: u64,
    fixup: RefCell<Option<FixupMeter>>,
}

impl IntTransformer {
    pub fn load(tables_dir: &Path) -> Result<Self, String> {
        let weights = read_exact(tables_dir, "weights.i8", convert::WEIGHT_BYTES)?;
        let scales = read_exact(tables_dir, "scales.u8", convert::SCALE_BYTES)?;
        let norms = read_exact(tables_dir, "norms.i16", convert::NORM_BYTES)?;
        let luts = read_exact(tables_dir, "luts.bin", convert::LUT_BYTES)?;
        Self::from_parts(weights, scales, norms, luts)
    }

    pub(crate) fn synthetic() -> Result<Self, String> {
        let t = convert::build_tables(&convert::synthetic_model())?;
        Self::from_parts(t.weights, t.scales, t.norms, t.luts)
    }

    fn from_parts(
        weights: Vec<u8>,
        scales: Vec<u8>,
        norms: Vec<u8>,
        luts: Vec<u8>,
    ) -> Result<Self, String> {
        convert::validate_arithmetic_tables(&scales, &luts)?;
        let shapes = convert::matrix_shapes();
        let mut mats = Vec::with_capacity(shapes.len());
        let mut wo = 0_usize;
        let mut so = 0_usize;
        for shape in &shapes {
            mats.push(read_matrix(&weights, &scales, &mut wo, &mut so, shape)?);
        }
        if wo != weights.len() || so != scales.len() {
            return Err(format!(
                "unconsumed table bytes: weights {} scales {}",
                weights.len() - wo,
                scales.len() - so
            ));
        }
        let parsed = parse_luts(&luts)?;
        let norm_i16 = read_i16s(&norms, &mut 0, norms.len() / 2)?;
        let mut no = 0_usize;
        let mut layers = Vec::with_capacity(N_LAYERS);
        let mut mi = 1_usize;
        for _ in 0..N_LAYERS {
            let rms_att = copy_64(&norm_i16, &mut no)?;
            let rms_ffn = copy_64(&norm_i16, &mut no)?;
            layers.push(IntLayer {
                wq: mats[mi].clone_matrix(),
                wk: mats[mi + 1].clone_matrix(),
                wv: mats[mi + 2].clone_matrix(),
                wo: mats[mi + 3].clone_matrix(),
                w1: mats[mi + 4].clone_matrix(),
                w3: mats[mi + 5].clone_matrix(),
                w2: mats[mi + 6].clone_matrix(),
                rms_att,
                rms_ffn,
            });
            mi += 7;
        }
        let rms_final = copy_64(&norm_i16, &mut no)?;
        if no != norm_i16.len() {
            return Err("unconsumed norm gains".to_string());
        }
        let slots = N_LAYERS * MAX_POS;
        Ok(Self {
            sq256: parsed.sq256,
            rsqrt: parsed.rsqrt,
            exp_lut: parsed.exp_lut,
            sig_lut: parsed.sig_lut,
            rope_cos: parsed.rope_cos,
            rope_sin: parsed.rope_sin,
            recip128: parsed.recip128,
            scale_m128: parsed.scale_m128,
            emb: mats[0].clone_matrix(),
            layers,
            rms_final,
            k_cache_q: vec![0; slots * 32],
            k_cache_m: vec![0; slots],
            k_cache_e: vec![0; slots],
            v_cache_q: vec![0; slots * 32],
            v_cache_m: vec![0; slots],
            v_cache_e: vec![0; slots],
            window: AttentionWindow::FULL,
            residual_sat: 0,
            other_sat: 0,
            norm_sat: 0,
            max_abs_res_q11: 0,
            max_abs_qk_q9: 0,
            logits_skipped: 0,
            fixup: RefCell::new(None),
        })
    }

    /// LUTs only. The matrices and caches are empty so a kernel bench can call
    /// softmax, SwiGLU, RoPE, and RMSNorm without a weight file.
    pub fn from_luts(luts: &[u8]) -> Result<Self, String> {
        let parsed = parse_luts(luts)?;
        let slots = N_LAYERS * MAX_POS;
        Ok(Self {
            sq256: parsed.sq256,
            rsqrt: parsed.rsqrt,
            exp_lut: parsed.exp_lut,
            sig_lut: parsed.sig_lut,
            rope_cos: parsed.rope_cos,
            rope_sin: parsed.rope_sin,
            recip128: parsed.recip128,
            scale_m128: parsed.scale_m128,
            emb: empty_qmatrix(),
            layers: (0..N_LAYERS).map(|_| empty_layer()).collect(),
            rms_final: [0; DIM],
            k_cache_q: vec![0; slots * 32],
            k_cache_m: vec![0; slots],
            k_cache_e: vec![0; slots],
            v_cache_q: vec![0; slots * 32],
            v_cache_m: vec![0; slots],
            v_cache_e: vec![0; slots],
            window: AttentionWindow::FULL,
            residual_sat: 0,
            other_sat: 0,
            norm_sat: 0,
            max_abs_res_q11: 0,
            max_abs_qk_q9: 0,
            logits_skipped: 0,
            fixup: RefCell::new(None),
        })
    }

    /// The held-out host comparison retains original RoPE positions up to 512.
    /// Stock constructors keep the 256-position cartridge allocation.
    pub(crate) fn for_validation(tables: &Path, window: AttentionWindow) -> Result<Self, String> {
        let mut model = Self::load(tables)?;
        let slots = N_LAYERS * convert::ROPE_POSITIONS;
        model.k_cache_q.resize(slots * 32, 0);
        model.v_cache_q.resize(slots * 32, 0);
        model.k_cache_e.resize(slots, 0);
        model.v_cache_e.resize(slots, 0);
        model.k_cache_m.resize(slots, 0);
        model.v_cache_m.resize(slots, 0);
        model.window = window;
        Ok(model)
    }

    pub fn reset_cache(&mut self) {
        self.k_cache_q.fill(0);
        self.k_cache_m.fill(0);
        self.k_cache_e.fill(0);
        self.v_cache_q.fill(0);
        self.v_cache_m.fill(0);
        self.v_cache_e.fill(0);
        self.residual_sat = 0;
        self.other_sat = 0;
        self.norm_sat = 0;
        self.max_abs_res_q11 = 0;
        self.max_abs_qk_q9 = 0;
        self.logits_skipped = 0;
    }

    /// Copy of the packed KV cache. A tool-phrase score restores it so the
    /// decision position is unchanged.
    pub(crate) fn snapshot_kv(&self) -> KvSnapshot {
        KvSnapshot {
            k_q: self.k_cache_q.clone(),
            k_m: self.k_cache_m.clone(),
            k_e: self.k_cache_e.clone(),
            v_q: self.v_cache_q.clone(),
            v_m: self.v_cache_m.clone(),
            v_e: self.v_cache_e.clone(),
        }
    }

    pub(crate) fn restore_kv(&mut self, snap: &KvSnapshot) -> Result<(), String> {
        copy_kv("k_q", &mut self.k_cache_q, &snap.k_q)?;
        copy_kv("k_m", &mut self.k_cache_m, &snap.k_m)?;
        copy_kv("k_e", &mut self.k_cache_e, &snap.k_e)?;
        copy_kv("v_q", &mut self.v_cache_q, &snap.v_q)?;
        copy_kv("v_m", &mut self.v_cache_m, &snap.v_m)?;
        copy_kv("v_e", &mut self.v_cache_e, &snap.v_e)?;
        Ok(())
    }

    /// Positions `0..len`, layer major inside each position. 32 K bytes, K
    /// scale, K exponent, 32 V bytes, V scale, V exponent, five layers.
    pub(crate) fn pack_prefix_kv(&self, len: usize) -> Result<Vec<u8>, String> {
        if len == 0 || len > MAX_POS {
            return Err(format!("prefix length {len} is outside 1 to {MAX_POS}"));
        }
        let mut out = Vec::with_capacity(len * N_LAYERS * 68);
        for pos in 0..len {
            for layer in 0..N_LAYERS {
                let slot = layer * (self.v_cache_m.len() / N_LAYERS) + pos;
                push_slot(&mut out, &self.k_cache_q, &self.k_cache_m, &self.k_cache_e, slot);
                push_slot(&mut out, &self.v_cache_q, &self.v_cache_m, &self.v_cache_e, slot);
            }
        }
        Ok(out)
    }

    /// Clears the cache, then writes a packed prefix. Later positions stay zero.
    pub(crate) fn unpack_prefix_kv(&mut self, packed: &[u8]) -> Result<usize, String> {
        let stride = N_LAYERS * 68;
        if packed.is_empty() || !packed.len().is_multiple_of(stride) {
            return Err("prefix KV length is not a whole number of positions".to_string());
        }
        let len = packed.len() / stride;
        if len == 0 || len > MAX_POS {
            return Err(format!("prefix length {len} is outside 1 to {MAX_POS}"));
        }
        self.reset_cache();
        let mut off = 0_usize;
        for pos in 0..len {
            for layer in 0..N_LAYERS {
                let slot = layer * (self.v_cache_m.len() / N_LAYERS) + pos;
                off = pull_slot(
                    packed,
                    off,
                    &mut self.k_cache_q,
                    &mut self.k_cache_m,
                    &mut self.k_cache_e,
                    slot,
                )?;
                off = pull_slot(
                    packed,
                    off,
                    &mut self.v_cache_q,
                    &mut self.v_cache_m,
                    &mut self.v_cache_e,
                    slot,
                )?;
            }
        }
        Ok(len)
    }

    /// CRC-16/CCITT of the packed int8 KV cache, scales included, init 0xFFFF.
    pub fn kv_crc16(&self) -> u16 {
        fn fold_i8(crc: u16, data: &[i8]) -> u16 {
            let bytes: Vec<u8> = data.iter().map(|v| *v as u8).collect();
            crc16_ccitt(&bytes, crc)
        }
        let mut crc = 0xFFFF;
        crc = fold_i8(crc, &self.k_cache_q);
        crc = crc16_ccitt(&self.k_cache_m, crc);
        crc = crc16_ccitt(&self.k_cache_e, crc);
        crc = fold_i8(crc, &self.v_cache_q);
        crc = crc16_ccitt(&self.v_cache_m, crc);
        crc = crc16_ccitt(&self.v_cache_e, crc);
        crc
    }

    /// Single-rounding block-float activation quantizer (#94):
    /// exact `round(x / t)` with ties away from zero at the stored block scale
    /// `t = m_x * 2^-(q_bits + 7 - sh)`.
    ///
    /// Let `n = |v| << (8 - sh)` (fits in unsigned 16 bits `0..=65535` for every
    /// `|v| <= max_abs <= 32768`) and `m = scale_m128[norm - 128]` (`129..=255`).
    /// Then `floor((n + m) / (2 * m)) == ((n / m) + 1) >> 1` identically, which
    /// maps directly to the SNES 5A22 16/8 hardware divider at `$4204-$4206`.
    pub fn quantize_vec_i16(&self, vec: &[i16], q_bits: i32) -> (Vec<i8>, u8, u8) {
        let mut max_abs = 0_u32;
        for &v in vec {
            max_abs = max_abs.max(u32::from(v.unsigned_abs()));
        }
        if max_abs == 0 {
            return (vec![0; vec.len()], 0, 0);
        }
        let mut sh = 0_i32;
        let mut nm = max_abs;
        while nm >= 256 {
            nm >>= 1;
            sh += 1;
        }
        while nm < 128 {
            nm <<= 1;
            sh -= 1;
        }
        let idx = (nm - 128) as usize;
        let m_x = self.scale_m128[idx];
        let e_x = (q_bits + 7 - sh) as u8;
        let shift_left = (8 - sh) as u32;
        let m = u32::from(m_x);
        let mut out = Vec::with_capacity(vec.len());
        for &v in vec {
            let n = u32::from(v.unsigned_abs()) << shift_left;
            let q = n / m;
            let mag = ((q + 1) >> 1).min(127) as i32;
            let qv = if v < 0 { -mag } else { mag } as i8;
            out.push(qv);
        }
        (out, m_x, e_x)
    }

    /// Legacy double-rounding activation quantizer (kept only for `eval-ablation`
    /// and historical before/after comparisons under #94/#96).
    pub fn quantize_vec_i16_legacy(&self, vec: &[i16], q_bits: i32) -> (Vec<i8>, u8, u8) {
        let mut max_abs = 0_i32;
        for &v in vec {
            max_abs = max_abs.max((v as i32).abs());
        }
        if max_abs == 0 {
            return (vec![0; vec.len()], 0, 0);
        }
        let mut sh = 0_i32;
        let mut nm = max_abs;
        while nm >= 256 {
            nm >>= 1;
            sh += 1;
        }
        while nm < 128 {
            nm <<= 1;
            sh -= 1;
        }
        let idx = (nm - 128) as usize;
        let recip = self.recip128[idx] as i64;
        let m_x = self.scale_m128[idx];
        let e_x = (q_bits + 7 - sh) as u8;
        let mut out = Vec::with_capacity(vec.len());
        for &v in vec {
            let vn = rshift_round_signed(v as i64, sh);
            let qv = rshift_round_signed(vn * recip, 8).clamp(-127, 127) as i8;
            out.push(qv);
        }
        (out, m_x, e_x)
    }

    pub fn start_fixup_count(&mut self) {
        *self.fixup.borrow_mut() = Some(FixupMeter::new());
    }

    pub fn set_fixup_place(&self, place: &str) {
        if let Some(meter) = self.fixup.borrow_mut().as_mut() {
            meter.place = place.to_string();
        }
    }

    pub fn set_fixup_kind(&self, kind: usize) {
        if let Some(meter) = self.fixup.borrow_mut().as_mut() {
            meter.kind = kind;
        }
    }

    pub fn fixup_totals(&self) -> Option<FixupSnapshot> {
        self.fixup.borrow().as_ref().map(FixupMeter::snapshot)
    }

    fn note_fixup(&self, n_in: u32, true_fx: u32, latch_fx: u32, row_label: impl Fn() -> String) {
        let mut guard = self.fixup.borrow_mut();
        let Some(meter) = guard.as_mut() else {
            return;
        };
        let kind = meter.kind;
        meter.macs[kind] += u64::from(n_in);
        meter.true_fixups[kind] += u64::from(true_fx);
        meter.latch_fixups[kind] += u64::from(latch_fx);
        let true_ppm = ppm(true_fx, n_in);
        let latch_ppm = ppm(latch_fx, n_in);
        let beats = true_fx > meter.worst_true_count[kind].fixups
            || latch_fx > meter.worst_latch_count[kind].fixups
            || true_ppm > meter.worst_true_rate[kind].ppm
            || latch_ppm > meter.worst_latch_rate[kind].ppm;
        if !beats {
            return;
        }
        let label = format!("{} {} {}", meter.place, FIXUP_KINDS[kind], row_label());
        consider_count(
            &mut meter.worst_true_count[kind],
            true_fx,
            n_in,
            true_ppm,
            &label,
        );
        consider_rate(
            &mut meter.worst_true_rate[kind],
            true_fx,
            n_in,
            true_ppm,
            &label,
        );
        consider_count(
            &mut meter.worst_latch_count[kind],
            latch_fx,
            n_in,
            latch_ppm,
            &label,
        );
        consider_rate(
            &mut meter.worst_latch_rate[kind],
            latch_fx,
            n_in,
            latch_ppm,
            &label,
        );
    }

    fn record_fixup_zeros(&self, macs: u64) {
        if let Some(meter) = self.fixup.borrow_mut().as_mut() {
            let kind = meter.kind;
            meter.macs[kind] += macs;
        }
    }

    fn matvec_rescale(
        &self,
        m: &QMatrix,
        x_q: &[i8],
        m_x: u8,
        e_x: u8,
        out_q: i32,
        sat_counter: &mut usize,
    ) -> Vec<i16> {
        self.matvec_rows(m, x_q, (m_x, e_x), out_q, sat_counter, 0..m.n_out)
    }

    fn matvec_rows(
        &self,
        m: &QMatrix,
        x_q: &[i8],
        scale: (u8, u8),
        out_q: i32,
        sat_counter: &mut usize,
        rows: impl ExactSizeIterator<Item = usize>,
    ) -> Vec<i16> {
        let (m_x, e_x) = scale;
        let metering = self.fixup.borrow().is_some();
        if m_x == 0 {
            if metering {
                self.record_fixup_zeros((rows.len() * m.n_in) as u64);
            }
            return vec![0; rows.len()];
        }
        let mut out = Vec::with_capacity(rows.len());
        for i in rows {
            let acc = {
                let row = &m.w[i * m.n_in..(i + 1) * m.n_in];
                let mut acc = 0_i64;
                for (j, &qj) in row.iter().enumerate() {
                    let xj = x_q[j] as i64;
                    if xj != 0 {
                        acc += xj * (qj as i64);
                    }
                }
                acc
            };
            if metering {
                let row = &m.w[i * m.n_in..(i + 1) * m.n_in];
                let true_fx = crate::mac::true_product_fixups(row, x_q);
                let latch_fx = crate::mac::latch_chain_fixups(row, x_q);
                self.note_fixup(m.n_in as u32, true_fx, latch_fx, || format!("row {i}"));
            }
            out.push(rescale_acc(
                acc,
                m_x,
                e_x,
                m.sm[i],
                m.se[i],
                out_q,
                sat_counter,
            ));
        }
        out
    }

    pub fn rmsnorm_quant(&mut self, x_q11: &[i16], gain_q11: &[i16]) -> (Vec<i8>, u8, u8) {
        let y = self.rmsnorm_q11(x_q11, gain_q11);
        self.quantize_vec_i16(&y, Q_RES)
    }

    fn rmsnorm_q11(&mut self, x_q11: &[i16], gain_q11: &[i16]) -> Vec<i16> {
        let n = x_q11.len();
        let mut max_abs = 0_i32;
        for &v in x_q11 {
            max_abs = max_abs.max((v as i32).abs());
        }
        if max_abs == 0 {
            return vec![0; n];
        }
        let mut sh_u = 0_i32;
        let mut t = max_abs;
        while t > 127 {
            t >>= 1;
            sh_u += 1;
        }
        while t < 64 && sh_u > -8 {
            t <<= 1;
            sh_u -= 1;
        }
        let mut u = Vec::with_capacity(n);
        let mut ss = 0_u32;
        for &v in x_q11 {
            let uv = rshift_round_signed(v as i64, sh_u).clamp(-127, 127) as i32;
            u.push(uv);
            ss += u32::from(self.sq256[uv.unsigned_abs() as usize]);
        }
        if ss == 0 {
            return vec![0; n];
        }
        let mut k = 0_i32;
        let mut m = ss;
        while m >= 1024 {
            m >>= 2;
            k += 1;
        }
        while m < 256 {
            m <<= 2;
            k -= 1;
        }
        let r = self.rsqrt[(m - 256) as usize] as i64;
        let mut y_q11 = Vec::with_capacity(n);
        for i in 0..n {
            let norm_q11 = rshift_round_signed((u[i] as i64) * r, k + 1);
            let yv = rshift_round_signed(norm_q11 * (gain_q11[i] as i64), 11);
            let before = self.other_sat;
            y_q11.push(clamp_i16(yv, &mut self.other_sat));
            self.norm_sat += self.other_sat - before;
        }
        y_q11
    }

    pub fn rope_inplace(&mut self, vec: &mut [i16], n_heads: usize, pos: usize) {
        let base = pos * convert::ROPE_PAIRS;
        for h in 0..n_heads {
            let hb = h * 8;
            for p in 0..convert::ROPE_PAIRS {
                let c = self.rope_cos[base + p] as i64;
                let s = self.rope_sin[base + p] as i64;
                let v0 = vec[hb + 2 * p] as i64;
                let v1 = vec[hb + 2 * p + 1] as i64;
                let n0 = rshift_round_signed(v0 * c - v1 * s, 14);
                let n1 = rshift_round_signed(v0 * s + v1 * c, 14);
                vec[hb + 2 * p] = clamp_i16(n0, &mut self.other_sat);
                vec[hb + 2 * p + 1] = clamp_i16(n1, &mut self.other_sat);
            }
        }
    }

    pub fn softmax_u8(&self, scores_q6: &[i16]) -> Vec<u8> {
        softmax_u8_lut(scores_q6, &self.exp_lut)
    }

    pub fn swiglu_q11(&mut self, hb_q11: &[i16], hb2_q11: &[i16]) -> Vec<i16> {
        self.swiglu_fixed(hb_q11, hb2_q11, Q_RES, Q_RES)
    }

    fn swiglu_fixed(&mut self, gate: &[i16], up: &[i16], input_bits: i32, output_bits: i32) -> Vec<i16> {
        let mut max_abs = 0_i32;
        for &v in gate {
            max_abs = max_abs.max((v as i32).abs());
        }
        let mut e = 0_i32;
        while e < 7 && (max_abs >> (e + input_bits - 7)) > 127 {
            e += 1;
        }
        let sh = e + input_bits - 7;
        let lut_base = (e as usize) * 256;
        let mut out = Vec::with_capacity(gate.len());
        for i in 0..gate.len() {
            let h1 = gate[i] as i64;
            let idx_s = rshift_round_signed(h1, sh).clamp(-128, 127) as i8;
            let sig = self.sig_lut[lut_base + (idx_s as u8 as usize)] as i64;
            let silu = rshift_round_signed(h1 * sig, 8);
            let gated = rshift_round_signed(silu * i64::from(up[i]), 2 * input_bits - output_bits);
            out.push(clamp_i16(gated, &mut self.other_sat));
        }
        out
    }

    pub fn forward(&mut self, token: usize, pos: usize) -> Vec<i16> {
        self.forward_inner(token, pos, Classifier::Full, None, None, None)
    }

    /// Writes this position's KV, then returns before final RMSNorm and the
    /// tied classifier. The result is empty. The last prompt token, and every
    /// generated token, use `forward`.
    pub fn forward_skip_logits(&mut self, token: usize, pos: usize) -> Vec<i16> {
        self.forward_inner(token, pos, Classifier::Skip, None, None, None)
    }

    /// Return just the requested tied classifier rows in caller order.
    pub(crate) fn forward_rows(&mut self, token: usize, pos: usize, rows: &[usize]) -> Result<Vec<i16>, String> {
        if rows.is_empty() || rows.iter().any(|&id| id >= self.emb.n_out) {
            return Err("closed classifier rows exceed the vocabulary or are empty".into());
        }
        Ok(self.forward_inner(token, pos, Classifier::Rows(rows), None, None, None))
    }

    /// Capture the two layer-zero activation vectors for the projection ROM.
    pub fn projection_inputs(&mut self, token: usize, pos:usize) -> [ProjectionInput; 2] {
        let mut inputs = Default::default();
        self.forward_inner(token, pos, Classifier::Skip, Some(&mut inputs), None, None);
        inputs
    }

    /// Append the final 64 signed residual words from each transformer layer.
    pub(crate) fn forward_layers(&mut self, token: usize, pos: usize, residuals: &mut Vec<i16>) -> Vec<i16> {
        self.forward_inner(token, pos, Classifier::Full, None, Some(residuals), None)
    }

    pub(crate) fn forward_pair_placement(&mut self, token: usize, pos: usize, residuals: &mut Vec<i16>) -> (Vec<i16>, Vec<Vec<i16>>) {
        let mut serial = paired_heads::Replay::default();
        let logits = self.forward_inner(token, pos, Classifier::Full, None, Some(residuals), Some(AttentionExperiment::Pair(&mut serial)));
        (logits, serial.heads.into_iter().map(|head| head.scores).collect())
    }

    pub(crate) fn forward_mass(&mut self, token: usize, pos: usize, study: &mut crate::attention_mass::Study) -> Vec<i16> {
        self.forward_inner(token,pos,Classifier::Full,None,None,Some(AttentionExperiment::Mass(study)))
    }

    fn forward_inner(&mut self, token: usize, pos: usize, classifier: Classifier<'_>,
        mut inputs: Option<&mut [ProjectionInput; 2]>, mut residuals: Option<&mut Vec<i16>>, experiment: Option<AttentionExperiment<'_>>) -> Vec<i16> {
        let (mut study, mut pairing) = match experiment {
            Some(AttentionExperiment::Mass(s)) => (Some(s), None),
            Some(AttentionExperiment::Pair(p)) => (None, Some(p)),
            None => (None, None),
        };
        let stride = self.v_cache_m.len() / N_LAYERS;
        assert!(pos < stride, "position {pos} exceeds cache capacity {stride}");
        let keys = self.window.keys(pos);
        let mut x = self.emb.embedding_q11(token, &mut self.residual_sat);
        for &v in &x {
            self.max_abs_res_q11 = self.max_abs_res_q11.max((v as i32).abs());
        }
        for l in 0..N_LAYERS {
            let rms_att = self.layers[l].rms_att;
            let (xb_q, mx, ex) = self.rmsnorm_quant(&x, &rms_att);
            let mut other_sat = self.other_sat;
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].bytes.clone_from(&xb_q);
                pair[0].scale=(mx,ex);
            }
            self.set_fixup_kind(FIX_WQ);
            let mut q =
                self.matvec_rescale(&self.layers[l].wq, &xb_q, mx, ex, Q_QK, &mut other_sat);
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].output.clone_from(&q);
                pair[0].saturated = other_sat - self.other_sat;
            }
            self.set_fixup_kind(FIX_WK);
            let mut k =
                self.matvec_rescale(&self.layers[l].wk, &xb_q, mx, ex, Q_QK, &mut other_sat);
            self.set_fixup_kind(FIX_WV);
            let v = self.matvec_rescale(&self.layers[l].wv, &xb_q, mx, ex, Q_RES, &mut other_sat);
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].keys.clone_from(&k);
                pair[0].values.clone_from(&v);
                pair[0].kv_saturation = other_sat - self.other_sat - pair[0].saturated;
            }
            self.other_sat = other_sat;
            self.rope_inplace(&mut q, 8, pos);
            self.rope_inplace(&mut k, 4, pos);
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].rotated_q.clone_from(&q);
                pair[0].rotated_k.clone_from(&k);
                pair[0].rope_saturation = self.other_sat - other_sat;
            }
            for &z in q.iter().chain(k.iter()) {
                self.max_abs_qk_q9 = self.max_abs_qk_q9.max((z as i32).abs());
            }
            let (k_q, mk, ek) = self.quantize_vec_i16(&k, Q_QK);
            let (v_q, mv, ev) = self.quantize_vec_i16(&v, Q_RES);
            let kv_slot = l * stride + pos;
            self.k_cache_q[kv_slot * 32..(kv_slot + 1) * 32].copy_from_slice(&k_q);
            self.k_cache_m[kv_slot] = mk;
            self.k_cache_e[kv_slot] = ek;
            self.v_cache_q[kv_slot * 32..(kv_slot + 1) * 32].copy_from_slice(&v_q);
            self.v_cache_m[kv_slot] = mv;
            self.v_cache_e[kv_slot] = ev;
            let (q_q, mq, eq) = self.quantize_vec_i16(&q, Q_QK);
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].packed_query.extend(q_q.iter().map(|&v|v as u8));
                pair[0].packed_query.extend([mq,eq]);
                push_slot(&mut pair[0].packed_kv, &self.k_cache_q, &self.k_cache_m, &self.k_cache_e, kv_slot);
                push_slot(&mut pair[0].packed_kv, &self.v_cache_q, &self.v_cache_m, &self.v_cache_e, kv_slot);
            }
            let mut att_out_q11 = [0_i16; DIM];
            let before_heads = self.other_sat;
            if let Some(probe) = pairing.as_deref_mut().filter(|p| p.paired) {
                let (mix, clips) = probe.layer(self, l, keys.clone(), (&q_q, mq, eq));
                att_out_q11 = mix;
                self.other_sat += clips;
            } else {
                let mut min_ev = 255_u8;
                for t in keys.clone() {
                    let ts = l * stride + t;
                    if self.v_cache_m[ts] != 0 && self.v_cache_e[ts] < min_ev {
                        min_ev = self.v_cache_e[ts];
                    }
                }
                self.set_fixup_kind(FIX_QK);
                let metering = self.fixup.borrow().is_some();
                for h in 0..8 {
                    let prior_clips = self.other_sat;
                    let kvh = (h >> 1) * 8;
                    let qh_off = h * 8;
                    let mut scores_q6 = Vec::with_capacity(pos + 1);
                    for t in keys.clone() {
                        let ts = l * stride + t;
                        let mkt = self.k_cache_m[ts] as i64;
                        if mq == 0 || mkt == 0 {
                            if metering {
                                self.record_fixup_zeros(8);
                            }
                            scores_q6.push(0);
                            continue;
                        }
                        if metering {
                            let mut qs = [0_i8; 8];
                            let mut ks = [0_i8; 8];
                            qs.copy_from_slice(&q_q[qh_off..qh_off + 8]);
                            let kbase = ts * 32 + kvh;
                            ks.copy_from_slice(&self.k_cache_q[kbase..kbase + 8]);
                            let true_fx = crate::mac::true_product_fixups(&qs, &ks);
                            let latch_fx = crate::mac::latch_chain_fixups(&qs, &ks);
                            self.note_fixup(8, true_fx, latch_fx, || format!("head {h} pos {t}"));
                        }
                        let ekt = self.k_cache_e[ts];
                        let mut dot = 0_i64;
                        let kbase = ts * 32 + kvh;
                        for d in 0..8 {
                            dot += (q_q[qh_off + d] as i64) * (self.k_cache_q[kbase + d] as i64);
                        }
                        scores_q6.push(qk_score_q6(
                            dot,
                            mq,
                            eq,
                            self.k_cache_m[ts],
                            ekt,
                            &mut self.other_sat,
                        ));
                    }
                    let probs = self.softmax_u8(&scores_q6);
                    let alternative = study.as_deref_mut().and_then(|s| s.alternatives(&scores_q6,&self.exp_lut,&probs,l,h));
                    if min_ev < 255 {
                        let mut acc_v = [0_i64; 8];
                        for (index, (t, &p_u8)) in keys.clone().zip(&probs).enumerate() {
                            let pt = alternative.as_ref().map_or(i64::from(p_u8), |wide| i64::from(wide[index]));
                            let ts = l * stride + t;
                            let pw = av_pw(pt, self.v_cache_m[ts], self.v_cache_e[ts], min_ev);
                            if let Some(s) = study.as_deref_mut() {
                                s.observe_term(l,pt,self.v_cache_m[ts],self.v_cache_e[ts],min_ev,pw);
                            }
                            if pw == 0 {
                                continue;
                            }
                            let vbase = ts * 32 + kvh;
                            for (slot, &vq) in acc_v.iter_mut().zip(&self.v_cache_q[vbase..vbase + 8]) {
                                *slot += pw * (vq as i64);
                            }
                        }
                        let extra_bits = if let Some(s) = study.as_deref_mut() {
                            s.observe_acc(&acc_v);
                            s.fraction_bits()
                        } else { 0 };
                        let sh_v = i32::from(min_ev) - Q_RES + extra_bits;
                        for d in 0..8 {
                            att_out_q11[qh_off + d] =
                                clamp_i16(rshift_round_signed(acc_v[d], sh_v), &mut self.other_sat);
                        }
                    }
                    if let Some(probe) = pairing.as_deref_mut() {
                        probe.heads.push(paired_heads::Record {
                            scores: scores_q6, probs, lanes: att_out_q11[qh_off..qh_off+8].try_into().unwrap(),
                            clips: self.other_sat - prior_clips,
                        });
                    }
                }
            }
            let after_heads = self.other_sat;
            let before_residual = self.residual_sat;
            let (att_q, ma, ea) = self.quantize_vec_i16(&att_out_q11, Q_RES);
            let mut other_sat = self.other_sat;
            self.set_fixup_kind(FIX_WO);
            let wo_out =
                self.matvec_rescale(&self.layers[l].wo, &att_q, ma, ea, Q_RES, &mut other_sat);
            self.other_sat = other_sat;
            for i in 0..DIM {
                x[i] = clamp_i16((x[i] as i64) + (wo_out[i] as i64), &mut self.residual_sat);
                self.max_abs_res_q11 = self.max_abs_res_q11.max((x[i] as i32).abs());
            }
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].attention_mix.extend_from_slice(&att_out_q11);
            }
            if l == 0 && pos == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[0].wo.clone_from(&wo_out);
                pair[0].post_attention.clone_from(&x);
                pair[0].attention_clamps = [after_heads-before_heads, other_sat-after_heads,self.residual_sat-before_residual];
            }
            let rms_ffn = self.layers[l].rms_ffn;
            let (xb_q, mx, ex) = self.rmsnorm_quant(&x, &rms_ffn);
            let mut other_sat = self.other_sat;
            let before_hidden = other_sat;
            self.set_fixup_kind(FIX_W1);
            let hb = self.matvec_rescale(&self.layers[l].w1, &xb_q, mx, ex, Q_RES, &mut other_sat);
            self.set_fixup_kind(FIX_W3);
            let hb2 = self.matvec_rescale(&self.layers[l].w3, &xb_q, mx, ex, Q_RES, &mut other_sat);
            self.other_sat = other_sat;
            let gated_q11 = self.swiglu_q11(&hb, &hb2);
            let before_final_residual = self.residual_sat;
            let (g_q, mg, eg) = self.quantize_vec_i16(&gated_q11, Q_RES);
            let mut other_sat = self.other_sat;
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                if pos==0 {
                    pair[1].ffn_hidden[0].clone_from(&hb);
                    pair[1].ffn_hidden[1].clone_from(&hb2);
                    pair[1].gated.clone_from(&gated_q11);
                    pair[1].ffn_clamps[0]=self.other_sat-before_hidden;
                }
                pair[1].bytes.clone_from(&g_q);
                pair[1].scale=(mg,eg);
            }
            self.set_fixup_kind(FIX_W2);
            let w2_out =
                self.matvec_rescale(&self.layers[l].w2, &g_q, mg, eg, Q_RES, &mut other_sat);
            if l == 0 && let Some(pair) = inputs.as_deref_mut() {
                pair[1].output.clone_from(&w2_out);
                pair[1].saturated = other_sat - self.other_sat;
            }
            self.other_sat = other_sat;
            for i in 0..DIM {
                x[i] = clamp_i16((x[i] as i64) + (w2_out[i] as i64), &mut self.residual_sat);
                self.max_abs_res_q11 = self.max_abs_res_q11.max((x[i] as i32).abs());
            }
            if let Some(trace) = residuals.as_deref_mut() { trace.extend_from_slice(&x); }
            if let Some(s) = study.as_deref_mut() {
                s.layer_receipt(&att_out_q11, &x, [self.residual_sat, self.other_sat]);
            }
            if l==0 && pos==0 && let Some(pair)=inputs.as_deref_mut(){
                pair[1].layer_end.clone_from(&x);
                pair[1].ffn_clamps[1]=self.residual_sat-before_final_residual;
            }

        }
        if matches!(classifier, Classifier::Skip) {
            self.logits_skipped += 1;
            return Vec::new();
        }
        let rms_final = self.rms_final;
        let (xf_q, mxf, exf) = self.rmsnorm_quant(&x, &rms_final);
        let mut other_sat = self.other_sat;
        self.set_fixup_kind(FIX_CLASSIFIER);
        let logits = if let Classifier::Rows(rows) = classifier {
            self.matvec_rows(&self.emb, &xf_q, (mxf, exf), Q_QK, &mut other_sat, rows.iter().copied())
        } else {
            self.matvec_rescale(&self.emb, &xf_q, mxf, exf, Q_QK, &mut other_sat)
        };
        self.other_sat = other_sat;
        logits
    }

    pub fn sample_next(
        &self,
        logits_q9: &[i16],
        top_k: usize,
        inv_temp_q4: i32,
        mut lfsr_state: u16,
        recent_tokens: &[usize],
        rep_penalty: bool,
    ) -> (usize, u16) {
        let mut work = logits_q9.to_vec();
        if rep_penalty && !recent_tokens.is_empty() {
            let mut seen = [false; VOCAB];
            for &tid in recent_tokens {
                if tid < work.len() && tid < VOCAB && !seen[tid] {
                    seen[tid] = true;
                    let v = i32::from(work[tid]);
                    if v > 0 {
                        work[tid] = ((v * 213) >> 8) as i16;
                    } else if v < 0 {
                        work[tid] = (-((-v * 307) >> 8)).max(i32::from(i16::MIN)) as i16;
                    }
                }
            }
        }
        if top_k <= 1 {
            let mut best_i = 0_usize;
            let mut best_v = work[0];
            for (i, &v) in work.iter().enumerate().skip(1) {
                if v > best_v {
                    best_v = v;
                    best_i = i;
                }
            }
            return (best_i, lfsr_state);
        }
        let k = top_k.min(work.len());
        let mut top_ids = Vec::with_capacity(k);
        let mut top_vals = Vec::with_capacity(k);
        for (i, &v) in work.iter().enumerate() {
            if top_ids.len() < k {
                top_ids.push(i);
                top_vals.push(v);
            } else {
                let mut min_pos = 0_usize;
                for j in 1..k {
                    if top_vals[j] < top_vals[min_pos]
                        || (top_vals[j] == top_vals[min_pos] && top_ids[j] > top_ids[min_pos])
                    {
                        min_pos = j;
                    }
                }
                if v > top_vals[min_pos] {
                    top_ids[min_pos] = i;
                    top_vals[min_pos] = v;
                }
            }
        }
        let mut pairs: Vec<(i16, usize)> = top_vals.into_iter().zip(top_ids).collect();
        pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let max_v = i32::from(pairs[0].0);
        let mut weights = Vec::with_capacity(k);
        let mut z = 0_u32;
        for &(v, _) in &pairs {
            let diff_q9 = max_v - i32::from(v);
            let delta_q6 = (diff_q9 * inv_temp_q4 + 64) >> 7;
            let w = if delta_q6 >= 768 {
                0_u32
            } else {
                u32::from(self.exp_lut[delta_q6 as usize])
            };
            weights.push(w);
            z += w;
        }
        lfsr_state = lfsr16_next(lfsr_state);
        if z == 0 {
            return (pairs[0].1, lfsr_state);
        }
        let thresh = (((u64::from(lfsr_state)) * (u64::from(z))) >> 16) as u32;
        let mut cdf = 0_u32;
        for (&(_, tid), &w) in pairs.iter().zip(weights.iter()) {
            cdf += w;
            if thresh < cdf {
                return (tid, lfsr_state);
            }
        }
        (pairs[pairs.len() - 1].1, lfsr_state)
    }
}

impl QMatrix {
    fn clone_matrix(&self) -> Self {
        Self {
            n_in: self.n_in,
            n_out: self.n_out,
            w: self.w.clone(),
            sm: self.sm.clone(),
            se: self.se.clone(),
        }
    }
}

fn read_capped(path: &Path, cap: usize) -> Result<Vec<u8>, String> {
    crate::sfc::read_capped(path, cap)
}

fn read_exact(dir: &Path, name: &str, len: usize) -> Result<Vec<u8>, String> {
    let path = dir.join(name);
    let bytes = read_capped(&path, len)?;
    if bytes.len() != len {
        return Err(format!(
            "{} is {} bytes, expected {len}",
            path.display(),
            bytes.len()
        ));
    }
    Ok(bytes)
}

fn read_matrix(
    weights: &[u8],
    scales: &[u8],
    wo: &mut usize,
    so: &mut usize,
    shape: &MatrixShape,
) -> Result<QMatrix, String> {
    let wn = shape.n_out * shape.n_in;
    if *wo + wn > weights.len() || *so + 2 * shape.n_out > scales.len() {
        return Err(format!("truncated matrix {}", shape.name));
    }
    let w = weights[*wo..*wo + wn].iter().map(|&b| b as i8).collect();
    let sm = scales[*so..*so + shape.n_out].to_vec();
    let se = scales[*so + shape.n_out..*so + 2 * shape.n_out].to_vec();
    *wo += wn;
    *so += 2 * shape.n_out;
    Ok(QMatrix {
        n_in: shape.n_in,
        n_out: shape.n_out,
        w,
        sm,
        se,
    })
}

struct ParsedLuts {
    sq256: Vec<u16>,
    rsqrt: Vec<u16>,
    exp_lut: Vec<u16>,
    sig_lut: Vec<u8>,
    rope_cos: Vec<i16>,
    rope_sin: Vec<i16>,
    recip128: [i32; 128],
    scale_m128: [u8; 128],
}

fn parse_luts(luts: &[u8]) -> Result<ParsedLuts, String> {
    let mut cursor = 0_usize;
    let sq256 = read_u16s(luts, &mut cursor, 256)?;
    let rsqrt = read_u16s(luts, &mut cursor, 768)?;
    let exp_lut = read_u16s(luts, &mut cursor, 768)?;
    if cursor + 2048 > luts.len() {
        return Err("sig lut truncated".to_string());
    }
    let sig_lut = luts[cursor..cursor + 2048].to_vec();
    cursor += 2048;
    let rope_n = convert::ROPE_POSITIONS * convert::ROPE_PAIRS;
    let rope_cos = read_i16s(luts, &mut cursor, rope_n)?;
    let rope_sin = read_i16s(luts, &mut cursor, rope_n)?;
    if cursor + 256 != luts.len() {
        return Err(format!("lut size {}: cursor {cursor}", luts.len()));
    }
    let mut recip128 = [0_i32; 128];
    let mut scale_m128 = [0_u8; 128];
    for i in 0..128 {
        recip128[i] = i32::from(luts[cursor]);
        scale_m128[i] = luts[cursor + 1];
        cursor += 2;
    }
    Ok(ParsedLuts {
        sq256,
        rsqrt,
        exp_lut,
        sig_lut,
        rope_cos,
        rope_sin,
        recip128,
        scale_m128,
    })
}

fn empty_qmatrix() -> QMatrix {
    QMatrix {
        n_in: 0,
        n_out: 0,
        w: Vec::new(),
        sm: Vec::new(),
        se: Vec::new(),
    }
}

fn empty_layer() -> IntLayer {
    IntLayer {
        wq: empty_qmatrix(),
        wk: empty_qmatrix(),
        wv: empty_qmatrix(),
        wo: empty_qmatrix(),
        w1: empty_qmatrix(),
        w3: empty_qmatrix(),
        w2: empty_qmatrix(),
        rms_att: [0; DIM],
        rms_ffn: [0; DIM],
    }
}

fn read_u16s(buf: &[u8], at: &mut usize, n: usize) -> Result<Vec<u16>, String> {
    if *at + n * 2 > buf.len() {
        return Err("u16 table truncated".to_string());
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(u16::from_le_bytes([buf[*at], buf[*at + 1]]));
        *at += 2;
    }
    Ok(out)
}

fn read_i16s(buf: &[u8], at: &mut usize, n: usize) -> Result<Vec<i16>, String> {
    Ok(read_u16s(buf, at, n)?
        .into_iter()
        .map(|v| v as i16)
        .collect())
}

fn copy_64(src: &[i16], at: &mut usize) -> Result<[i16; DIM], String> {
    if *at + DIM > src.len() {
        return Err("norm gain truncated".to_string());
    }
    let mut out = [0_i16; DIM];
    out.copy_from_slice(&src[*at..*at + DIM]);
    *at += DIM;
    Ok(out)
}

pub struct T3Report {
    pub prompts: usize,
    pub positions: usize,
    pub top1_matches: usize,
    pub top1_ci: Option<crate::stats::Interval>,
    pub kl_mean: f64,
    pub kl_mean_ci: Option<crate::stats::Interval>,
    pub kl_max: f64,
    pub max_logit_diff: f64,
    /// Residual-stream clamps summed over every prompt and both passes.
    pub residual_sat: usize,
    /// Every other clamp (rotary, activations, attention, projections),
    /// summed the same way. RMSNorm output clamps are not included.
    pub other_sat: usize,
    /// RMSNorm output clamps, a named row: the rule clamps the normalized
    /// value to int16, and the cartridge does the same.
    pub norm_sat: usize,
}

/// Add the integer model's clamp counters to the running totals. Call it
/// before every `reset_cache`, which zeroes them.
fn take_saturation(model: &IntTransformer, residual: &mut usize, other: &mut usize, norm: &mut usize) {
    *residual += model.residual_sat;
    *other += model.other_sat - model.norm_sat;
    *norm += model.norm_sat;
}

pub fn run_t3_fidelity_suite(
    model_path: &Path,
    tok_path: &Path,
    tables_dir: &Path,
    steps_per_prompt: usize,
) -> Result<T3Report, String> {
    let tok = Tokenizer::load(tok_path)?;
    let mut f_model = FloatTransformer::load(model_path)?;
    let mut i_model = IntTransformer::load(tables_dir)?;
    let mut total_pos = 0_usize;
    let mut top1_matches = 0_usize;
    let mut kl_vals = Vec::new();
    let mut prompt_kls = Vec::with_capacity(RECEIPT_PROMPTS.len());
    let mut max_logit_diff = 0.0_f64;
    let (mut residual_sat, mut other_sat, mut norm_sat) = (0_usize, 0_usize, 0_usize);
    i_model.reset_cache();
    for &(name, text) in &RECEIPT_PROMPTS {
        f_model.reset_cache();
        take_saturation(&i_model, &mut residual_sat, &mut other_sat, &mut norm_sat);
        i_model.reset_cache();
        let prompt_ids = tok.encode(text, true, false);
        let mut tf_ids = prompt_ids.clone();
        let mut prompt_kl_sum = 0.0_f64;
        for pos in 0..steps_per_prompt {
            let tid = tf_ids[pos];
            let f_logits = f_model.forward(tid, pos);
            let i_logits_q9 = i_model.forward(tid, pos);
            let i_logits_f: Vec<f64> = i_logits_q9
                .iter()
                .map(|&v| (v as f64) / f64::from(1_i32 << Q_QK))
                .collect();
            let f_top1 = f_logits
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(i, _)| i)
                .unwrap();
            let i_top1 = i_logits_q9
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
                .map(|(i, _)| i)
                .unwrap();
            total_pos += 1;
            if f_top1 == i_top1 {
                top1_matches += 1;
            }
            for k in 0..VOCAB {
                let d = ((f_logits[k] as f64) - i_logits_f[k]).abs();
                if d > max_logit_diff {
                    max_logit_diff = d;
                }
            }
            let p_f = softmax_f64(&f_logits.iter().map(|&v| v as f64).collect::<Vec<_>>());
            let p_i = softmax_f64(&i_logits_f);
            let kl: f64 = p_f
                .iter()
                .zip(p_i.iter())
                .map(|(&pf, &pi)| pf * ((pf + 1e-12) / (pi + 1e-12)).ln())
                .sum();
            let kl_pos = kl.max(0.0);
            kl_vals.push(kl_pos);
            prompt_kl_sum += kl_pos;
            if pos + 1 >= tf_ids.len() {
                tf_ids.push(f_top1);
            }
        }
        prompt_kls.push(crate::stats::RatioUnit {
            split: "t3".into(),
            family: name.into(),
            numerator: prompt_kl_sum,
            denominator: steps_per_prompt as f64,
        });
        take_saturation(&i_model, &mut residual_sat, &mut other_sat, &mut norm_sat);
        i_model.reset_cache();
        let mut free_i = prompt_ids;
        let mut crc = 0xFFFF_u16;
        for pos in 0..steps_per_prompt {
            let i_lg = i_model.forward(free_i[pos], pos);
            if pos + 1 >= free_i.len() {
                let (nxt, _lfsr) = i_model.sample_next(&i_lg, 1, 16, 0xACE1, &[], false);
                free_i.push(nxt);
                crc = crc16_update_token(crc, nxt as u16);
            }
        }
        let decoded = tok.decode_ids(&free_i);
        let _ = (crc, decoded.len());
    }
    take_saturation(&i_model, &mut residual_sat, &mut other_sat, &mut norm_sat);
    let top1_pct = (top1_matches as f64) * 100.0 / (total_pos as f64);
    let kl_mean = kl_vals.iter().sum::<f64>() / (kl_vals.len() as f64);
    let kl_max = kl_vals.iter().copied().fold(0.0_f64, f64::max);
    let top1_ci = crate::stats::wilson_95(top1_matches, total_pos);
    let (prompts, kl_mean_ci) = crate::stats::bootstrap_ratio_95(
        &prompt_kls,
        crate::stats::BOOTSTRAP_SEED,
        crate::stats::BOOTSTRAP_DRAWS,
    )?;
    let report = T3Report {
        prompts,
        positions: total_pos,
        top1_matches,
        top1_ci,
        kl_mean,
        kl_mean_ci,
        kl_max,
        max_logit_diff,
        residual_sat,
        other_sat,
        norm_sat,
    };
    if top1_pct < 92.0 {
        return Err(format!(
            "T3 top-1 gate failed: {top1_pct:.2}% < 92.0% ({top1_matches}/{total_pos})"
        ));
    }
    if kl_mean > 0.05 {
        return Err(format!("T3 mean KL gate failed: {kl_mean:.6} > 0.05"));
    }
    if kl_max > 0.50 {
        return Err(format!("T3 max KL gate failed: {kl_max:.6} > 0.50"));
    }
    if residual_sat != 0 || other_sat != 0 {
        return Err(format!(
            "T3 saturation gate failed over all {} prompts: residual {residual_sat}, other {other_sat}",
            RECEIPT_PROMPTS.len()
        ));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::convert_stock;
    use crate::rombuild::repo_root_from_manifest;

    #[test]
    fn trainer_float_model_checks_shape_and_preserves_tensor_order() {
        // One layer with two query heads and a shared key/value head.
        let header = [4_i32, 2, 1, 2, 1, VOCAB as i32, 512];
        let mut raw: Vec<_> = header.into_iter().flat_map(i32::to_le_bytes).collect();
        let mut weights = vec![0.0_f32; VOCAB * 4];
        weights[4] = 1.0; // BOS embedding, tied to the first classifier lane.
        weights.extend([0.0; 4 + 16 + 8 + 8 + 16 + 4 + 8 + 8 + 8]);
        weights.extend([2.0, 1.0, 1.0, 1.0]); // Final RMSNorm gain.
        weights.extend([42.0; 1024]); // Legacy RoPE, ignored.
        raw.extend(weights.into_iter().flat_map(f32::to_le_bytes));
        let mut net = FloatTransformer::decode_trainer_candidate(&raw).unwrap();
        assert_eq!(net.context(), MAX_POS);
        for pos in 0..2 {
            let scores = net.forward(1, pos);
            let expected = (2.0_f64 / (0.25_f64 + 1e-5).sqrt()) as f32;
            assert!((scores[1] - expected).abs() < 1e-6);
            assert_eq!(scores.iter().filter(|&&x| x != 0.0).count(), 1);
        }
        assert!(FloatTransformer::decode_trainer_candidate(&raw[..raw.len() - 1]).is_err());
        raw.push(0);
        assert!(FloatTransformer::decode_trainer_candidate(&raw).is_err());
        raw.pop();
        raw[20..24].copy_from_slice(&(-(VOCAB as i32)).to_le_bytes());
        assert!(FloatTransformer::decode_trainer_candidate(&raw).is_err());
        let huge = [i32::MAX - 1, i32::MAX, i32::MAX, 1, 1, VOCAB as i32, 2];
        let huge: Vec<_> = huge.into_iter().flat_map(i32::to_le_bytes).collect();
        assert!(FloatTransformer::decode_trainer_candidate(&huge).is_err());
    }

    #[test]
    fn untied_float_model_reads_its_classifier_after_the_rotary_tables() {
        let header = [2_i32, 2, 1, 1, 1, -512, 2];
        let mut raw: Vec<_> = header.into_iter().flat_map(i32::to_le_bytes).collect();
        let mut values = vec![0.0_f32; 512 * 2];
        values[2] = 1.0; // BOS embedding
        values.extend([0.0; 2 + 4 * 4 + 2 + 3 * 4]); // both residual branches are zero
        values.extend([1.0, 1.0]); // final RMSNorm
        values.extend([42.0; 4]); // legacy RoPE data, skipped
        let classifier = values.len();
        values.resize(classifier + 512 * 2, 0.0);
        values[classifier + 34] = 3.0;
        raw.extend(values.into_iter().flat_map(f32::to_le_bytes));
        let mut net = FloatTransformer::decode(&raw, header).unwrap();
        let mut control = net.weight_only_control(true);
        for pos in 0..2 {
            let logits = net.forward(1, pos);
            assert!(logits[17] > 4.24 && logits[17] < 4.25);
            assert_eq!(logits[1], 0.0);
            assert_eq!(control.forward(1,pos), logits);
        }
        // For a tied checkpoint the two study controls must use the same
        // rounded classifier while reading different input embedding rows.
        net.classifier = None;
        net.emb[3] = 0.123;
        let all_weights = net.weight_only_control(true);
        let float_lookup = net.weight_only_control(false);
        assert_ne!(all_weights.emb[3], net.emb[3]);
        assert_eq!(float_lookup.emb, net.emb);
        assert_eq!(float_lookup.classifier.as_ref(), Some(&all_weights.emb));
        raw.pop();
        assert!(FloatTransformer::decode(&raw,header).is_err());
    }

    #[test]
    fn lfsr_zero_state_matches_the_seed_and_decode_skips_bos() {
        assert_eq!(lfsr16_next(0), lfsr16_next(0xACE1));
        let tok = Tokenizer {
            vocab: vec![
                b" ".to_vec(),
                b"<s>".to_vec(),
                b"</s>".to_vec(),
                b"Hi".to_vec(),
            ],
            scores: vec![0.0; 4],
        };
        assert_eq!(tok.decode_ids(&[1, 3]), "Hi");
        assert_eq!(tok.decode(1, 3), "Hi");
    }

    #[test]
    fn argmax_picks_the_highest_logit_and_the_lowest_index_on_a_tie() {
        let logits = [1_i16, 4, 4, -2];
        let model = empty_for_argmax();
        assert_eq!(model.sample_next(&logits, 1, 16, 0, &[], false).0, 1);
    }

    #[test]
    fn repetition_penalty_can_change_the_greedy_pick() {
        let model = empty_for_argmax();
        assert_eq!(model.sample_next(&[100, 90], 1, 16, 7, &[], false).0, 0);
        let (picked, state) = model.sample_next(&[100, 90], 1, 16, 7, &[0], true);
        assert_eq!(picked, 1);
        assert_eq!(state, 7);
    }

    #[test]
    fn top_k_draw_uses_the_lfsr_and_the_exp_table() {
        let mut model = empty_for_argmax();
        model.exp_lut = vec![100_u16, 50];
        let (picked, state) = model.sample_next(&[10, 30, 20], 2, 16, 1, &[], false);
        assert_eq!(lfsr16_next(1), 0xB400);
        assert_eq!(state, 0xB400);
        assert_eq!(picked, 2);
    }

    #[test]
    fn repetition_penalty_cannot_promote_a_negative_logit() {
        let model = empty_for_argmax();
        for logit in [i16::MIN, -27326, -27325, -27324] {
            assert_eq!(model.sample_next(&[logit, -100], 1, 16, 1, &[0], true).0, 1);
        }
    }

    #[test]
    fn validation_sinks_never_overlap_the_recent_window() {
        let w = AttentionWindow { recent: 3, sinks: 2 };
        assert_eq!(w.keys(0).collect::<Vec<_>>(), [0]);
        assert_eq!(w.keys(4).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        assert_eq!(w.keys(6).collect::<Vec<_>>(), [0, 1, 4, 5, 6]);
    }

    #[test]
    fn indexed_rows_preserve_order_zero_scales_and_both_clamps() {
        let model = empty_for_argmax();
        let m = QMatrix {
            n_in: 1, n_out: 4, w: vec![127, -128, -128, 127],
            sm: vec![255, 255, 255, 0], se: vec![0; 4],
        };
        let mut full_clamps = 0;
        let full = model.matvec_rescale(&m, &[127], 255, 0, Q_QK, &mut full_clamps);
        assert_eq!(full, [i16::MAX, i16::MIN, i16::MIN, 0]);
        assert_eq!(full_clamps, 3);
        let mut indexed_clamps = 0;
        let indexed = model.matvec_rows(&m, &[127], (255,0), Q_QK, &mut indexed_clamps, [3, 1, 0].into_iter());
        assert_eq!(indexed, [full[3], full[1], full[0]]);
        assert_eq!(indexed_clamps, 2);
        assert_eq!(model.matvec_rows(&m, &[127], (0,0), Q_QK, &mut indexed_clamps, [0,1].into_iter()), [0,0]);
    }

    #[test]
    fn t3_saturation_sums_every_prompt_and_names_norm_clamps() {
        // A clamp on an early prompt must still reach the gate after the
        // cache resets for the next prompt, and RMSNorm clamps are counted
        // apart from the rest.
        let mut model = empty_for_argmax();
        let (mut residual, mut other, mut norm) = (0, 0, 0);
        model.residual_sat = 2;
        model.other_sat = 5;
        model.norm_sat = 3;
        take_saturation(&model, &mut residual, &mut other, &mut norm);
        model.reset_cache();
        assert_eq!((model.residual_sat, model.other_sat, model.norm_sat), (0, 0, 0));
        take_saturation(&model, &mut residual, &mut other, &mut norm);
        assert_eq!((residual, other, norm), (2, 2, 3));
    }

    fn empty_for_argmax() -> IntTransformer {
        IntTransformer {
            sq256: vec![],
            rsqrt: vec![],
            exp_lut: vec![],
            sig_lut: vec![],
            rope_cos: vec![],
            rope_sin: vec![],
            recip128: [0; 128],
            scale_m128: [0; 128],
            emb: QMatrix {
                n_in: 1,
                n_out: 1,
                w: vec![0],
                sm: vec![0],
                se: vec![0],
            },
            layers: vec![],
            rms_final: [0; DIM],
            k_cache_q: vec![],
            k_cache_m: vec![],
            k_cache_e: vec![],
            v_cache_q: vec![],
            v_cache_m: vec![],
            v_cache_e: vec![],
            window: AttentionWindow::FULL,
            residual_sat: 0,
            other_sat: 0,
            norm_sat: 0,
            max_abs_res_q11: 0,
            max_abs_qk_q9: 0,
            logits_skipped: 0,
            fixup: RefCell::new(None),
        }
    }

    #[test]
    fn single_round_quantizer_matches_exact_rational_and_5a22_bounds() {
        let model = IntTransformer::from_luts(&crate::convert::build_luts()).unwrap();
        // Exhaustively verify all 128 scale_m128 entries and boundary peaks,
        // including exact halfway ties (n = (2k+1)*m), max=-32768, max=32767, max=1.
        for &m in &model.scale_m128 {
            assert!((129..=255).contains(&m), "unexpected scale_m128 {m}");
        }
        for max_u in [1u16, 2, 127, 128, 129, 255, 256, 511, 2048, 16383, 16384, 32767, 32768] {
            let peak_v = if max_u == 32768 { i16::MIN } else { max_u as i16 };
            let sh = max_u.ilog2() as i32 - 7;
            let shift_left = (8 - sh) as u32;
            let norm = (u32::from(max_u) << shift_left) >> 8;
            let m = u64::from(model.scale_m128[(norm - 128) as usize]);
            // Test dense sweep including all signs, ties, and endpoints.
            let mut vec = vec![peak_v];
            let step = (max_u / 64).max(1);
            let mut cur = 0u32;
            while cur <= u32::from(max_u) {
                if cur <= 32767 {
                    vec.push(cur as i16);
                    vec.push(-(cur as i16));
                }
                cur += u32::from(step);
            }
            // Add exact tie candidates near k + 0.5 for every odd multiple of m.
            for k in 0..=127u64 {
                let target_n = (2 * k + 1) * m;
                let base_v = (target_n >> shift_left) as u32;
                for dv in [0u32, 1] {
                    let cand = base_v + dv;
                    if cand <= u32::from(max_u) && cand <= 32767 {
                        vec.push(cand as i16);
                        vec.push(-(cand as i16));
                    }
                }
            }
            let (q, got_m, got_e) = model.quantize_vec_i16(&vec, Q_RES);
            assert_eq!(u64::from(got_m), m);
            assert_eq!(got_e, (Q_RES + 7 - sh) as u8);
            for (&v, &got) in vec.iter().zip(&q) {
                let n = u64::from(v.unsigned_abs()) << shift_left;
                assert!(n <= 65_535, "5A22 WRDIV overflow for v={v} max={max_u}: n={n}");
                // Exact rational round(|x/t|) ties away from zero: floor((n + m) / (2m)).
                let exact_mag = ((n + m) / (2 * m)).min(127) as i8;
                let exact = if v < 0 { -exact_mag } else { exact_mag };
                assert_eq!(got, exact, "mismatch for v={v} max={max_u} m={m} n={n}");
            }
        }
    }

    #[test]
    fn two_equal_scores_softmax_to_one_half() {
        let model = IntTransformer::from_luts(&crate::convert::build_luts()).unwrap();
        assert_eq!(model.softmax_u8(&[0, 0]), vec![128, 128]);
        assert_eq!(model.softmax_u8(&[0]), vec![255]);
    }

    #[test]
    fn pinned_checkpoint_passes_the_t3_gate() {
        let root = repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let scratch_dir = crate::scratch::Scratch::new("t3").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        convert_stock(&model, &tok, &dir, false, false).unwrap();
        let report = run_t3_fidelity_suite(&model, &tok, &dir, 48).unwrap();
        assert_eq!(report.positions, 240);
        assert_eq!(report.residual_sat, 0);
        assert!(report.top1_matches * 100 / report.positions >= 92);
    }
}
