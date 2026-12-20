//! Recurrent ternary model family (#130), routed MoE feed-forward (#131),
//! ROM lookup memory / token-indexed projections (#132), and 3/4/5-per-byte
//! ternary packing P1/P2 quantizers (#133).
//!
//! Includes Burn autodiff training, finite-difference gradient check, exact
//! checkpoint resume, fixed-size recurrent state export/import (#145), exact
//! packed integer projections with float state and explicit bounds, `t4s-pkg-v1` package
//! export (#104), and reproducible experiment runners for E4, X1/X2, E5, and P1/P2.

use crate::ckpt::sha256_hex;
use crate::model_pkg::{
    self, CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest, RoundingRule,
    SealedBinding, TensorFormat, TensorSpec, scale_accum,
};
use crate::{default_backend, device, flag};
use burn_tensor::activation::{log_softmax, sigmoid, silu};
use burn_tensor::{Device, Int, Tensor, TensorData};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const STATE_BLOB_MAGIC: &[u8; 8] = b"T4SRST01";
// A legacy window blob had no keys or values and cannot resume correctly.
const WINDOW_BLOB_MAGIC: &[u8; 8] = b"T4SRST02";
const CKPT_MAGIC: &[u8; 8] = b"T4SRCK01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecallMode {
    None,
    GatedDelta(usize),
    WindowAttn(usize),
}

impl RecallMode {
    pub fn label(self) -> String {
        match self {
            Self::None => "none".into(),
            Self::GatedDelta(hd) => format!("gated-delta-{hd}"),
            Self::WindowAttn(w) => format!("window-attn-{w}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupMode {
    None,
    HashedNgram,
    TokenIndexedUp,
    BigramIndexedUp,
    LookupExperts(usize),
    NgramAndTokenUp,
}

impl LookupMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "a:none",
            Self::HashedNgram => "b:hashed-123gram",
            Self::TokenIndexedUp => "c:token-indexed-up",
            Self::BigramIndexedUp => "d:bigram-indexed-up",
            Self::LookupExperts(_) => "e:lookup-experts-4",
            Self::NgramAndTokenUp => "f:ngram+token-up",
        }
    }

    pub fn has_ngram(self) -> bool {
        matches!(self, Self::HashedNgram | Self::NgramAndTokenUp)
    }

    pub fn has_indexed_up(self) -> bool {
        matches!(
            self,
            Self::TokenIndexedUp | Self::BigramIndexedUp | Self::NgramAndTokenUp
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutingMode {
    Dense,
    HashBigram,
    LearnedRouter,
    NestedDropout,
}

impl RoutingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dense => "dense",
            Self::HashBigram => "hash-bigram",
            Self::LearnedRouter => "learned-router",
            Self::NestedDropout => "nested-dropout",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackMode {
    T3,
    T4,
    T5P1ActClip,
    T5P2TwoZeros,
}

impl PackMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::T3 => "t3 (3/byte)",
            Self::T4 => "t4 (4/byte)",
            Self::T5P1ActClip => "t5-p1 (5/byte, L1<=127)",
            Self::T5P2TwoZeros => "t5-p2 (5/byte, >=2 zeros/5)",
        }
    }

    pub fn weights_per_byte(self) -> usize {
        match self {
            Self::T3 => 3,
            Self::T4 => 4,
            Self::T5P1ActClip | Self::T5P2TwoZeros => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurrentConfig {
    pub vocab: usize,
    pub dim: usize,
    pub hidden: usize,
    pub layers: usize,
    pub experts: usize,
    pub canon_taps: usize, // 0, 3, or 4
    pub recall: RecallMode,
    pub lookup: LookupMode,
    pub routing: RoutingMode,
    pub pack: PackMode,
}

impl RecurrentConfig {
    pub fn tiny_default() -> Self {
        Self {
            vocab: 32,
            dim: 12,
            hidden: 18,
            layers: 2,
            experts: 2,
            canon_taps: 3,
            recall: RecallMode::GatedDelta(6),
            lookup: LookupMode::HashedNgram,
            routing: RoutingMode::LearnedRouter,
            pack: PackMode::T3,
        }
    }

    pub fn config_digest(&self) -> String {
        let s = format!(
            "v={} d={} h={} l={} e={} canon={} rec={} lkp={} rt={} pk={}",
            self.vocab,
            self.dim,
            self.hidden,
            self.layers,
            self.experts,
            self.canon_taps,
            self.recall.label(),
            self.lookup.label(),
            self.routing.label(),
            self.pack.label(),
        );
        sha256_hex(s.as_bytes())
    }

    /// Flat parameter vector layout: returns (name, length) pairs in deterministic order.
    pub fn param_specs(&self) -> Vec<(String, usize)> {
        let (v, d, h, l, e) = (self.vocab, self.dim, self.hidden, self.layers, self.experts);
        let mut specs = vec![
            ("emb".into(), v * d),
            ("whead".into(), v * d),
            ("rms_final".into(), d),
        ];
        if self.lookup.has_ngram() {
            specs.push(("ngram_bi".into(), v * d));
            specs.push(("ngram_tri".into(), v * d));
        }
        for li in 0..l {
            specs.push((format!("l{li}_rms_mix"), d));
            specs.push((format!("l{li}_mu"), d));
            if self.canon_taps > 0 {
                specs.push((format!("l{li}_canon_mix"), d * self.canon_taps));
                specs.push((format!("l{li}_canon_ffn"), d * self.canon_taps));
            }
            specs.push((format!("l{li}_wz"), d * d));
            specs.push((format!("l{li}_wv"), d * d));
            specs.push((format!("l{li}_wo"), d * d));
            specs.push((format!("l{li}_rms_ffn"), d));
            // Always-on shared FFN (SwiGLU gate + up + down)
            specs.push((format!("l{li}_w1_sh"), h * d));
            specs.push((format!("l{li}_w3_sh"), h * d));
            specs.push((format!("l{li}_w2_sh"), d * h));
            if self.routing != RoutingMode::Dense && e > 1 {
                specs.push((format!("l{li}_router"), e * d));
                for ei in 0..e {
                    specs.push((format!("l{li}_wup_e{ei}"), h * d));
                    specs.push((format!("l{li}_wdown_e{ei}"), d * h));
                }
            }
            if self.lookup.has_indexed_up() {
                specs.push((format!("l{li}_idx_up"), v * h));
            }
            if let LookupMode::LookupExperts(k) = self.lookup {
                specs.push((format!("l{li}_lkp_exp"), k * v * d));
            }
            if li == l / 2 {
                match self.recall {
                    RecallMode::GatedDelta(hd) => {
                        specs.push((format!("l{li}_rec_q"), hd * d));
                        specs.push((format!("l{li}_rec_k"), hd * d));
                        specs.push((format!("l{li}_rec_v"), hd * d));
                        specs.push((format!("l{li}_rec_ab"), 2 * d));
                        specs.push((format!("l{li}_rec_o"), d * hd));
                    }
                    RecallMode::WindowAttn(w) if w > 0 => {
                        specs.push((format!("l{li}_wa_q"), d * d));
                        specs.push((format!("l{li}_wa_k"), d * d));
                        specs.push((format!("l{li}_wa_v"), d * d));
                        specs.push((format!("l{li}_wa_o"), d * d));
                    }
                    _ => {}
                }
            }
        }
        specs
    }

    pub fn total_params(&self) -> usize {
        self.param_specs().iter().map(|(_, n)| *n).sum()
    }

    /// Estimate stored ROM bytes for this configuration under its packing format.
    pub fn estimated_rom_bytes(&self) -> usize {
        let (v, d, h, l, e) = (self.vocab, self.dim, self.hidden, self.layers, self.experts);
        let wpb = self.pack.weights_per_byte();
        let pack_mat = |r: usize, c: usize| r * (c.div_ceil(wpb) + 3);
        let mut bytes = v * d + pack_mat(v, d); // int8 emb + packed untied head
        if self.lookup.has_ngram() {
            bytes += 2 * v * d;
        }
        for _ in 0..l {
            bytes += pack_mat(d, d) * 3 + pack_mat(h, d) * 2 + pack_mat(d, h);
            if self.routing != RoutingMode::Dense && e > 1 {
                bytes += e * d + e * (pack_mat(h, d) + pack_mat(d, h));
            }
            if self.lookup.has_indexed_up() {
                bytes += v * h;
            }
            if let LookupMode::LookupExperts(k) = self.lookup {
                bytes += k * v * d;
            }
        }
        bytes
    }
}

struct Rng64(u64);
impl Rng64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_f32(&mut self, scale: f32) -> f32 {
        let u = ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64);
        ((u * 2.0 - 1.0) as f32) * scale
    }
}

pub fn init_params_host(cfg: &RecurrentConfig, seed: u64) -> Vec<Vec<f32>> {
    let mut rng = Rng64(seed | 1);
    let scale = (1.0 / (cfg.dim as f32).sqrt()).min(0.25);
    cfg.param_specs()
        .into_iter()
        .map(|(name, len)| {
            if name.contains("rms") {
                vec![1.0f32; len]
            } else if name.ends_with("_mu") {
                vec![0.0f32; len] // sigmoid(0) = 0.5 token-shift mixing
            } else if name.contains("canon") {
                (0..len)
                    .map(|i| {
                        if i % cfg.canon_taps.max(1) == 0 {
                            0.25
                        } else {
                            rng.next_f32(0.08)
                        }
                    })
                    .collect()
            } else {
                (0..len).map(|_| rng.next_f32(scale)).collect()
            }
        })
        .collect()
}

pub fn save_checkpoint(
    path: &Path,
    cfg: &RecurrentConfig,
    step: u64,
    params: &[Vec<f32>],
) -> Result<String, String> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(CKPT_MAGIC);
    bytes.extend_from_slice(&step.to_le_bytes());
    let digest = cfg.config_digest();
    bytes.extend_from_slice(digest.as_bytes());
    bytes.extend_from_slice(&(params.len() as u32).to_le_bytes());
    for fam in params {
        bytes.extend_from_slice(&(fam.len() as u32).to_le_bytes());
        for &v in fam {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    fs::write(path, &bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

pub fn load_checkpoint(path: &Path, cfg: &RecurrentConfig) -> Result<(u64, Vec<Vec<f32>>), String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.len() < 8 + 8 + 64 + 4 || &bytes[0..8] != CKPT_MAGIC {
        return Err("invalid recurrent checkpoint magic".into());
    }
    let step = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let got_digest = std::str::from_utf8(&bytes[16..80]).map_err(|_| "bad digest utf8")?;
    let want_digest = cfg.config_digest();
    if got_digest != want_digest {
        return Err(format!(
            "checkpoint config digest mismatch: {got_digest} != {want_digest}"
        ));
    }
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    let specs = cfg.param_specs();
    if count != specs.len() {
        return Err(format!(
            "checkpoint tensor count {count} != {}",
            specs.len()
        ));
    }
    let mut at = 84usize;
    let mut out = Vec::with_capacity(count);
    for (_, want_len) in specs {
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        at += 4;
        if len != want_len {
            return Err(format!("checkpoint tensor len {len} != {want_len}"));
        }
        let raw = &bytes[at..at + len * 4];
        at += len * 4;
        let vals: Vec<f32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| f32::from_le_bytes(b))
            .collect();
        out.push(vals);
    }
    if at != bytes.len() {
        return Err("trailing bytes in recurrent checkpoint".into());
    }
    Ok((step, out))
}

// ============================================================================
// Fixed-size recurrent state export/import blob (#130, #145)
// ============================================================================

#[derive(Clone, Debug)]
pub struct RecurrentStateBlob {
    pub config_digest: String,
    pub h: Vec<Vec<f32>>,         // [layers][dim]
    pub x_prev: Vec<Vec<f32>>,    // [layers][dim]
    pub canon_mix: Vec<Vec<f32>>, // [layers][canon_taps * dim]
    pub canon_ffn: Vec<Vec<f32>>, // [layers][canon_taps * dim]
    pub recall_mem: Vec<f32>,     // delta matrix or oldest-first [window][key then value]
    window_rows: Option<usize>,   // number of live rows, excluding zero padding
    pub prev_tokens: [usize; 2],  // [t-2, t-1] for n-gram / bigram routing
}

impl RecurrentStateBlob {
    pub fn zeros(cfg: &RecurrentConfig) -> Self {
        let mem_len = match cfg.recall {
            RecallMode::GatedDelta(hd) => hd * hd,
            RecallMode::WindowAttn(win) => win * 2 * cfg.dim,
            _ => 0,
        };
        Self {
            config_digest: cfg.config_digest(),
            h: vec![vec![0.0; cfg.dim]; cfg.layers],
            x_prev: vec![vec![0.0; cfg.dim]; cfg.layers],
            canon_mix: vec![vec![0.0; cfg.canon_taps * cfg.dim]; cfg.layers],
            canon_ffn: vec![vec![0.0; cfg.canon_taps * cfg.dim]; cfg.layers],
            recall_mem: vec![0.0; mem_len],
            window_rows: matches!(cfg.recall, RecallMode::WindowAttn(_)).then_some(0),
            prev_tokens: [0, 0],
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(if self.window_rows.is_some() {
            WINDOW_BLOB_MAGIC
        } else {
            STATE_BLOB_MAGIC
        });
        out.extend_from_slice(self.config_digest.as_bytes());
        out.extend_from_slice(&(self.prev_tokens[0] as u32).to_le_bytes());
        out.extend_from_slice(&(self.prev_tokens[1] as u32).to_le_bytes());
        let push_vecs = |buf: &mut Vec<u8>, vs: &[Vec<f32>]| {
            buf.extend_from_slice(&(vs.len() as u32).to_le_bytes());
            for v in vs {
                buf.extend_from_slice(&(v.len() as u32).to_le_bytes());
                for &x in v {
                    buf.extend_from_slice(&x.to_le_bytes());
                }
            }
        };
        push_vecs(&mut out, &self.h);
        push_vecs(&mut out, &self.x_prev);
        push_vecs(&mut out, &self.canon_mix);
        push_vecs(&mut out, &self.canon_ffn);
        out.extend_from_slice(&(self.recall_mem.len() as u32).to_le_bytes());
        for &x in &self.recall_mem {
            out.extend_from_slice(&x.to_le_bytes());
        }
        if let Some(count) = self.window_rows {
            out.extend_from_slice(&(count as u32).to_le_bytes());
        }
        out
    }

    pub fn from_bytes(raw: &[u8], cfg: &RecurrentConfig) -> Result<Self, String> {
        // Size and shape come exclusively from the trusted configuration.
        // Loading into a zeroed state also keeps short old window blobs invalid.
        let mut state = Self::zeros(cfg);
        let magic = if state.window_rows.is_some() {
            WINDOW_BLOB_MAGIC
        } else {
            STATE_BLOB_MAGIC
        };
        if raw.get(..8) != Some(&magic[..]) {
            return Err("invalid recurrent state blob magic".into());
        }
        if raw.get(8..72) != Some(state.config_digest.as_bytes()) {
            return Err("state blob config digest mismatch".into());
        }
        let (words, partial) = raw[72..].as_chunks::<4>();
        if !partial.is_empty() {
            return Err("partial word in recurrent state".into());
        }
        let mut words = words.iter().copied();
        let mut word = || {
            words
                .next()
                .map(u32::from_le_bytes)
                .ok_or("truncated recurrent state")
        };
        for token in &mut state.prev_tokens {
            *token = word()? as usize;
            if *token >= cfg.vocab {
                return Err("invalid previous token in recurrent state".into());
            }
        }
        let mut read = |rows: &mut [Vec<f32>], header: bool| -> Result<(), String> {
            if header && word()? as usize != rows.len() {
                return Err("wrong layer count in recurrent state".into());
            }
            for row in rows {
                if word()? as usize != row.len() {
                    return Err("wrong row length in recurrent state".into());
                }
                for x in row {
                    *x = f32::from_bits(word()?);
                    if !x.is_finite() {
                        return Err("non-finite recurrent state".into());
                    }
                }
            }
            Ok(())
        };
        read(&mut state.h, true)?;
        read(&mut state.x_prev, true)?;
        read(&mut state.canon_mix, true)?;
        read(&mut state.canon_ffn, true)?;
        read(std::slice::from_mut(&mut state.recall_mem), false)?;
        if let RecallMode::WindowAttn(win) = cfg.recall {
            let count = word()? as usize;
            if count > win
                || state.recall_mem[2 * cfg.dim * count..]
                    .iter()
                    .any(|x| x.to_bits() != 0)
            {
                return Err("invalid attention window length or padding".into());
            }
            state.window_rows = Some(count);
        }
        if words.next().is_some() {
            return Err("trailing recurrent state data".into());
        }
        Ok(state)
    }
}

// ============================================================================
// Burn Autodiff Forward Pass (supports CPU & CUDA/ROCm/Vulkan/Metal)
// ============================================================================

fn rmsnorm_1d(x: Tensor<2>, g: Tensor<1>) -> Tensor<2> {
    let ms = x.clone().powf_scalar(2.0).mean_dim(1);
    x * (ms + 1e-5).sqrt().recip() * g.unsqueeze::<2>()
}

fn hash_bigram(prev1: usize, cur: usize, vocab: usize) -> usize {
    (((prev1.wrapping_mul(73)) ^ (cur.wrapping_mul(131)) ^ 0x5A) & 0xFF) % vocab
}

fn hash_trigram(prev2: usize, b2: usize, vocab: usize) -> usize {
    (((prev2.wrapping_mul(37)) ^ b2 ^ 0xFF) & 0xFF) % vocab
}

struct NamedTensors {
    map: std::collections::BTreeMap<String, Tensor<1>>,
}

impl NamedTensors {
    fn from_flat(cfg: &RecurrentConfig, flat: &[Tensor<1>]) -> Self {
        let mut map = std::collections::BTreeMap::new();
        for ((name, _), t) in cfg.param_specs().into_iter().zip(flat.iter()) {
            map.insert(name, t.clone());
        }
        Self { map }
    }
    fn get(&self, name: &str) -> Tensor<1> {
        self.map[name].clone()
    }
    fn mat(&self, name: &str, rows: usize, cols: usize) -> Tensor<2> {
        self.map[name].clone().reshape([rows, cols])
    }
}

/// Forward pass over a single sequence `tokens: &[usize]` of length `T` with Burn autodiff.
/// Returns logits `[T, vocab]` and updated `RecurrentStateBlob`.
pub fn forward_sequence(
    cfg: &RecurrentConfig,
    flat: &[Tensor<1>],
    tokens: &[usize],
    init_state: Option<&RecurrentStateBlob>,
    active_expert_cap: Option<usize>,
    dev: &Device,
) -> (Tensor<2>, RecurrentStateBlob) {
    let p = NamedTensors::from_flat(cfg, flat);
    let (v, d, h, l, e) = (cfg.vocab, cfg.dim, cfg.hidden, cfg.layers, cfg.experts);
    let emb = p.mat("emb", v, d);
    let whead_t = p.mat("whead", v, d).transpose();
    let rms_final = p.get("rms_final");
    let ng_bi = cfg.lookup.has_ngram().then(|| p.mat("ngram_bi", v, d));
    let ng_tri = cfg.lookup.has_ngram().then(|| p.mat("ngram_tri", v, d));

    let init = init_state
        .cloned()
        .unwrap_or_else(|| RecurrentStateBlob::zeros(cfg));
    let mut state_h: Vec<Tensor<2>> = init
        .h
        .iter()
        .map(|row| Tensor::from_data(TensorData::new(row.clone(), [1, d]), dev))
        .collect();
    let mut state_p: Vec<Tensor<2>> = init
        .x_prev
        .iter()
        .map(|row| Tensor::from_data(TensorData::new(row.clone(), [1, d]), dev))
        .collect();
    let mut canon_mix_hist: Vec<Vec<Tensor<2>>> = (0..l)
        .map(|li| {
            (0..cfg.canon_taps)
                .map(|k| {
                    let slice = &init.canon_mix[li][k * d..(k + 1) * d];
                    Tensor::from_data(TensorData::new(slice.to_vec(), [1, d]), dev)
                })
                .collect()
        })
        .collect();
    let mut canon_ffn_hist: Vec<Vec<Tensor<2>>> = (0..l)
        .map(|li| {
            (0..cfg.canon_taps)
                .map(|k| {
                    let slice = &init.canon_ffn[li][k * d..(k + 1) * d];
                    Tensor::from_data(TensorData::new(slice.to_vec(), [1, d]), dev)
                })
                .collect()
        })
        .collect();
    let mut recall_s: Option<Tensor<2>> = match cfg.recall {
        RecallMode::GatedDelta(hd) => Some(Tensor::from_data(
            TensorData::new(init.recall_mem.clone(), [hd, hd]),
            dev,
        )),
        _ => None,
    };
    let mut win_k: Vec<Tensor<2>> = Vec::new();
    let mut win_v: Vec<Tensor<2>> = Vec::new();
    if let Some(count) = init.window_rows {
        for row in init.recall_mem.chunks_exact(2 * d).take(count) {
            win_k.push(Tensor::from_data(
                TensorData::new(row[..d].to_vec(), [1, d]),
                dev,
            ));
            win_v.push(Tensor::from_data(
                TensorData::new(row[d..].to_vec(), [1, d]),
                dev,
            ));
        }
    }

    let mut prev2 = init.prev_tokens[0];
    let mut prev1 = init.prev_tokens[1];
    let mut step_logits = Vec::with_capacity(tokens.len());

    for &tok in tokens {
        let idx_t = Tensor::<1, Int>::from_data(TensorData::new(vec![tok as i32], [1]), dev);
        let mut x = emb.clone().select(0, idx_t.clone());
        let b2 = hash_bigram(prev1, tok, v);
        let b3 = hash_trigram(prev2, b2, v);
        if let (Some(bi), Some(tri)) = (&ng_bi, &ng_tri) {
            let i2 = Tensor::<1, Int>::from_data(TensorData::new(vec![b2 as i32], [1]), dev);
            let i3 = Tensor::<1, Int>::from_data(TensorData::new(vec![b3 as i32], [1]), dev);
            x = x + bi.clone().select(0, i2) * 0.25 + tri.clone().select(0, i3) * 0.25;
        }

        for li in 0..l {
            // Optional Canon 3/4-tap causal conv before mixer
            let x_in = if cfg.canon_taps > 0 {
                let taps = p.mat(&format!("l{li}_canon_mix"), cfg.canon_taps, d);
                // Shift ring: newest tap is x
                let mut conv = x.clone() * taps.clone().slice([0..1, 0..d]);
                for k in 1..cfg.canon_taps {
                    conv = conv
                        + canon_mix_hist[li][k - 1].clone() * taps.clone().slice([k..k + 1, 0..d]);
                }
                for k in (1..cfg.canon_taps).rev() {
                    canon_mix_hist[li][k] = canon_mix_hist[li][k - 1].clone();
                }
                canon_mix_hist[li][0] = x.clone();
                x.clone() + conv
            } else {
                x.clone()
            };

            // Token-shift gated linear recurrence (minGRU)
            let mu = sigmoid(p.get(&format!("l{li}_mu"))).unsqueeze::<2>();
            let shifted = state_p[li].clone() + (x_in.clone() - state_p[li].clone()) * mu;
            state_p[li] = x_in;

            let xn = rmsnorm_1d(shifted, p.get(&format!("l{li}_rms_mix")));
            let wz_t = p.mat(&format!("l{li}_wz"), d, d).transpose();
            let wv_t = p.mat(&format!("l{li}_wv"), d, d).transpose();
            let wo_t = p.mat(&format!("l{li}_wo"), d, d).transpose();
            let z = sigmoid(xn.clone().matmul(wz_t));
            let val = xn.matmul(wv_t);
            let one_minus_z = z.clone().neg().add_scalar(1.0f32);
            let h_new = state_h[li].clone() * one_minus_z + val * z;
            state_h[li] = h_new.clone();
            x = x + h_new.matmul(wo_t);

            // Optional hybrid recall layer at middle layer (E4: GatedDelta vs WindowAttn)
            if li == l / 2 {
                match cfg.recall {
                    RecallMode::GatedDelta(hd) => {
                        let q = x
                            .clone()
                            .matmul(p.mat(&format!("l{li}_rec_q"), hd, d).transpose());
                        let k_raw = x
                            .clone()
                            .matmul(p.mat(&format!("l{li}_rec_k"), hd, d).transpose());
                        let kn = (k_raw.clone().powf_scalar(2.0).sum_dim(1) + 1e-5).sqrt();
                        let k = k_raw / kn;
                        let val_r = x
                            .clone()
                            .matmul(p.mat(&format!("l{li}_rec_v"), hd, d).transpose());
                        let ab = sigmoid(
                            x.clone()
                                .matmul(p.mat(&format!("l{li}_rec_ab"), 2, d).transpose()),
                        );
                        let alpha = ab.clone().slice([0..1, 0..1]);
                        let beta = ab.slice([0..1, 1..2]);
                        let s_prev = recall_s.take().unwrap();
                        let pred = k.clone().matmul(s_prev.clone()); // [1, hd]
                        let err = val_r - pred;
                        let delta = k.transpose().matmul(err); // [hd, hd]
                        let s_new = s_prev * alpha + delta * beta;
                        let y_rec = q.matmul(s_new.clone());
                        recall_s = Some(s_new);
                        x = x + y_rec.matmul(p.mat(&format!("l{li}_rec_o"), d, hd).transpose());
                    }
                    RecallMode::WindowAttn(win) if win > 0 => {
                        let q = x
                            .clone()
                            .matmul(p.mat(&format!("l{li}_wa_q"), d, d).transpose());
                        let k = x
                            .clone()
                            .matmul(p.mat(&format!("l{li}_wa_k"), d, d).transpose());
                        let val_a = x
                            .clone()
                            .matmul(p.mat(&format!("l{li}_wa_v"), d, d).transpose());
                        recall::append(&mut win_k, k, win);
                        recall::append(&mut win_v, val_a, win);
                        let ks = Tensor::cat(win_k.clone(), 0); // [W, d]
                        let vs = Tensor::cat(win_v.clone(), 0); // [W, d]
                        let scale = 1.0 / (d as f32).sqrt();
                        let scores = q.matmul(ks.transpose()) * scale; // [1, W]
                        let attn = burn_tensor::activation::softmax(scores, 1);
                        let y_a = attn.matmul(vs);
                        x = x + y_a.matmul(p.mat(&format!("l{li}_wa_o"), d, d).transpose());
                    }
                    _ => {}
                }
            }

            // Optional Canon 3/4-tap conv before FFN
            let x_ff_in = if cfg.canon_taps > 0 {
                let taps = p.mat(&format!("l{li}_canon_ffn"), cfg.canon_taps, d);
                let mut conv = x.clone() * taps.clone().slice([0..1, 0..d]);
                for k in 1..cfg.canon_taps {
                    conv = conv
                        + canon_ffn_hist[li][k - 1].clone() * taps.clone().slice([k..k + 1, 0..d]);
                }
                for k in (1..cfg.canon_taps).rev() {
                    canon_ffn_hist[li][k] = canon_ffn_hist[li][k - 1].clone();
                }
                canon_ffn_hist[li][0] = x.clone();
                x.clone() + conv
            } else {
                x.clone()
            };

            let xf = rmsnorm_1d(x_ff_in, p.get(&format!("l{li}_rms_ffn")));
            // Always-on shared SwiGLU FFN
            let w1_t = p.mat(&format!("l{li}_w1_sh"), h, d).transpose();
            let w3_t = p.mat(&format!("l{li}_w3_sh"), h, d).transpose();
            let w2_t = p.mat(&format!("l{li}_w2_sh"), d, h).transpose();
            let mut up_act = xf.clone().matmul(w3_t);
            if cfg.lookup.has_indexed_up() {
                let idx_tbl = p.mat(&format!("l{li}_idx_up"), v, h);
                let key = match cfg.lookup {
                    LookupMode::BigramIndexedUp => b2,
                    _ => tok,
                };
                let ik = Tensor::<1, Int>::from_data(TensorData::new(vec![key as i32], [1]), dev);
                up_act = up_act + idx_tbl.select(0, ik);
            }
            let ff_sh = (silu(xf.clone().matmul(w1_t)) * up_act).matmul(w2_t);
            x = x + ff_sh;

            // Optional top-1 routed MoE expert (#131)
            if cfg.routing != RoutingMode::Dense && e > 1 {
                let pool = active_expert_cap.unwrap_or(e).clamp(1, e);
                let expert = match cfg.routing {
                    RoutingMode::HashBigram => b2 % pool,
                    RoutingMode::LearnedRouter | RoutingMode::NestedDropout => {
                        let r_w = p.mat(&format!("l{li}_router"), e, d).transpose();
                        let scores: Vec<f32> = xf
                            .clone()
                            .matmul(r_w)
                            .into_data()
                            .try_to_vec::<f32>()
                            .unwrap();
                        scores
                            .iter()
                            .take(pool)
                            .enumerate()
                            .max_by(|a, b| a.1.total_cmp(b.1))
                            .map_or(0, |(i, _)| i)
                    }
                    RoutingMode::Dense => 0,
                };
                let wup = p.mat(&format!("l{li}_wup_e{expert}"), h, d).transpose();
                let wdn = p.mat(&format!("l{li}_wdown_e{expert}"), d, h).transpose();
                let act = silu(xf.clone().matmul(wup));
                x = x + act.matmul(wdn);
            }

            // Optional lookup experts (#132 arm e)
            if let LookupMode::LookupExperts(k) = cfg.lookup {
                let tbl = p.mat(&format!("l{li}_lkp_exp"), k * v, d);
                let ei = b2 % k;
                let row = ei * v + tok;
                let ir = Tensor::<1, Int>::from_data(TensorData::new(vec![row as i32], [1]), dev);
                x = x + tbl.select(0, ir) * 0.25;
            }
        }

        let x_fin = rmsnorm_1d(x, rms_final.clone());
        let logit = x_fin.matmul(whead_t.clone());
        step_logits.push(logit);
        prev2 = prev1;
        prev1 = tok;
    }

    let out_logits = Tensor::cat(step_logits, 0);
    let window_rows = init.window_rows.map(|_| win_k.len());
    let recall_mem = if window_rows.is_some() {
        let mut rows = vec![0.0; init.recall_mem.len()];
        for (dst, (key, value)) in rows
            .chunks_exact_mut(2 * d)
            .zip(win_k.into_iter().zip(win_v))
        {
            dst[..d].copy_from_slice(&key.into_data().try_to_vec::<f32>().unwrap());
            dst[d..].copy_from_slice(&value.into_data().try_to_vec::<f32>().unwrap());
        }
        rows
    } else {
        recall_s
            .map(|t| t.into_data().try_to_vec::<f32>().unwrap())
            .unwrap_or_default()
    };
    let out_state = RecurrentStateBlob {
        config_digest: cfg.config_digest(),
        h: state_h
            .into_iter()
            .map(|t| t.into_data().try_to_vec::<f32>().unwrap())
            .collect(),
        x_prev: state_p
            .into_iter()
            .map(|t| t.into_data().try_to_vec::<f32>().unwrap())
            .collect(),
        canon_mix: canon_mix_hist
            .into_iter()
            .map(|ring| {
                ring.into_iter()
                    .flat_map(|t| t.into_data().try_to_vec::<f32>().unwrap())
                    .collect()
            })
            .collect(),
        canon_ffn: canon_ffn_hist
            .into_iter()
            .map(|ring| {
                ring.into_iter()
                    .flat_map(|t| t.into_data().try_to_vec::<f32>().unwrap())
                    .collect()
            })
            .collect(),
        recall_mem,
        window_rows,
        prev_tokens: [prev2, prev1],
    };
    (out_logits, out_state)
}

fn seq_loss(logits: Tensor<2>, targets: &[usize], dev: &Device) -> Tensor<1> {
    let t = targets.len();
    let v = logits.dims()[1];
    let log_p = log_softmax(logits, 1);
    let flat_idx: Vec<i32> = targets
        .iter()
        .enumerate()
        .map(|(i, &tok)| (i * v + tok) as i32)
        .collect();
    let idx = Tensor::<1, Int>::from_data(TensorData::new(flat_idx, [t]), dev);
    -log_p.reshape([t * v]).select(0, idx).mean()
}

// ============================================================================
// Ternary Packing Quantizers (T3, T4, T5-P1 ActClip, T5-P2 TwoZeros) (#133)
// ============================================================================

/// Quantize one row of weights to trits in `{-1, 0, +1}` plus optimal integer scale `(num_u16, shift_u8)`.
/// Under `PackMode::T5P2TwoZeros`, projects every group of 5 weights to contain at least 2 zeros
/// and asserts the invariant on every 5-group!
pub fn quantize_ternary_row(row: &[f32], pack: PackMode) -> Result<(Vec<i8>, u16, u8), String> {
    let mean_abs = row.iter().map(|v| v.abs()).sum::<f32>() / (row.len().max(1) as f32);
    let alpha = mean_abs.max(1e-6);
    let mut trits: Vec<i8> = row
        .iter()
        .map(|&v| {
            let s = v / alpha;
            if s > 0.5 {
                1
            } else if s < -0.5 {
                -1
            } else {
                0
            }
        })
        .collect();

    if pack == PackMode::T5P2TwoZeros {
        // Project every 5-trit group to at least 2 zeros by zeroing the smallest-magnitude entries.
        for (g, chunk) in trits.chunks_mut(5).enumerate() {
            let mut order: Vec<usize> = (0..chunk.len()).collect();
            let base = g * 5;
            order.sort_by(|&a, &b| row[base + a].abs().total_cmp(&row[base + b].abs()));
            let need_zeros = 2usize.min(chunk.len());
            let mut zeros = chunk.iter().filter(|&&t| t == 0).count();
            for idx in order {
                if zeros >= need_zeros {
                    break;
                }
                if chunk[idx] != 0 {
                    chunk[idx] = 0;
                    zeros += 1;
                }
            }
            let final_zeros = chunk.iter().filter(|&&t| t == 0).count();
            if chunk.len() == 5 && final_zeros < 2 {
                return Err(format!(
                    "T5-P2 invariant violated in group {g}: only {final_zeros} zeros"
                ));
            }
        }
    }

    let num_f: f64 = row
        .iter()
        .zip(&trits)
        .map(|(&w, &t)| f64::from(w) * f64::from(t))
        .sum();
    let den_f: f64 = trits.iter().map(|&t| f64::from(t) * f64::from(t)).sum();
    let scale = if den_f > 0.0 {
        (num_f / den_f).abs()
    } else {
        0.0
    };
    // Encode scale ~= num / 2^shift with shift = 10 (Q0.10 -> num in 1..=65535)
    let shift = 10u8;
    let num = (scale * 1024.0).round().clamp(1.0, 65535.0) as u16;
    Ok((trits, num, shift))
}

/// Quantize activations to signed int8 under `PackMode`.
/// Under `PackMode::T5P1ActClip`, scales/clips each group of 5 activations so its L1 sum <= 127
/// (8-bit accumulator bound from capacity-math.md section 3.5) and asserts the bound!
pub fn quantize_act_for_pack(x: &[f32], pack: PackMode) -> Result<(Vec<i8>, f32), String> {
    let max_abs = x.iter().map(|v| v.abs()).fold(1e-6f32, f32::max);
    let scale = max_abs / 127.0;
    let mut q: Vec<i8> = x
        .iter()
        .map(|&v| (v / scale).round().clamp(-127.0, 127.0) as i8)
        .collect();

    if pack == PackMode::T5P1ActClip {
        for (g, chunk) in q.chunks_mut(5).enumerate() {
            let mut l1: i32 = chunk.iter().map(|&v| i32::from(v.unsigned_abs())).sum();
            if l1 > 127 {
                let factor = 127.0 / (l1 as f32);
                for slot in chunk.iter_mut() {
                    *slot = (f32::from(*slot) * factor).trunc() as i8;
                }
                l1 = chunk.iter().map(|&v| i32::from(v.unsigned_abs())).sum();
                // Trim largest magnitudes by 1 if rounding left L1 > 127
                while l1 > 127 {
                    if let Some(slot) = chunk.iter_mut().max_by_key(|v| v.unsigned_abs()) {
                        if *slot > 0 {
                            *slot -= 1;
                        } else if *slot < 0 {
                            *slot += 1;
                        }
                    }
                    l1 = chunk.iter().map(|&v| i32::from(v.unsigned_abs())).sum();
                }
            }
            if l1 > 127 {
                return Err(format!("T5-P1 group {g} L1 {l1} > 127"));
            }
        }
    }
    // Global signed 16-bit T3/T4/T5 bias guard (< 32,768)
    let total_l1: u32 = q.iter().map(|&v| u32::from(v.unsigned_abs())).sum();
    if total_l1 >= 32_768 {
        return Err(format!("activation total L1 {total_l1} >= 32768"));
    }
    Ok((q, scale))
}

/// Extremes observed by the bound checks in `packed_int_matvec`.
/// Every field is measured on the values that were actually multiplied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoundTrace {
    /// Rows whose accumulator was checked against the signed 16-bit limit.
    pub rows_checked: usize,
    /// Largest absolute row accumulator seen (limit 32,767).
    pub max_abs_accum: i32,
    /// T5-P1 only: largest activation L1 over any group of 5 (limit 127).
    pub p1_max_group_l1: Option<i32>,
    /// T5-P2 only: fewest zero trits in any full group of 5 (floor 2).
    pub p2_min_group_zeros: Option<usize>,
}

/// Integer dot product under `PackMode` with strict per-group and global accumulator assertions.
/// Records the extremes its bound checks saw in `trace`.
pub fn packed_int_matvec(
    w_rows: &[Vec<i8>],
    scales: &[(u16, u8)],
    x_q: &[i8],
    pack: PackMode,
    rounding: RoundingRule,
    trace: &mut BoundTrace,
) -> Result<Vec<i16>, String> {
    if pack == PackMode::T5P1ActClip {
        for (g, chunk) in x_q.chunks(5).enumerate() {
            let l1: i32 = chunk.iter().map(|&v| i32::from(v.unsigned_abs())).sum();
            trace.p1_max_group_l1 = Some(trace.p1_max_group_l1.map_or(l1, |m| m.max(l1)));
            if l1 > 127 {
                return Err(format!(
                    "T5-P1 accumulator bound violated in group {g}: L1={l1}"
                ));
            }
        }
    }
    let mut out = Vec::with_capacity(w_rows.len());
    for (r, (row, &(num, shift))) in w_rows.iter().zip(scales).enumerate() {
        if pack == PackMode::T5P2TwoZeros {
            for (g, chunk) in row.chunks(5).enumerate() {
                if chunk.len() != 5 {
                    continue;
                }
                let zeros = chunk.iter().filter(|&&t| t == 0).count();
                trace.p2_min_group_zeros =
                    Some(trace.p2_min_group_zeros.map_or(zeros, |m| m.min(zeros)));
                if zeros < 2 {
                    return Err(format!("T5-P2 row {r} group {g} has fewer than 2 zeros"));
                }
            }
        }
        let mut acc = 0i32;
        for (&wt, &xv) in row.iter().zip(x_q) {
            acc += i32::from(wt) * i32::from(xv);
        }
        trace.rows_checked += 1;
        trace.max_abs_accum = trace.max_abs_accum.max(acc.abs());
        if acc.abs() > 32_767 {
            return Err(format!("row {r} ternary accumulator {acc} overflowed i16"));
        }
        out.push(scale_accum(acc, num, shift, rounding));
    }
    Ok(out)
}

type QuantMatrix = (Vec<Vec<i8>>, Vec<(u16, u8)>);

/// Evaluate exact integer BPB and router telemetry for a trained `RecurrentConfig` + host params.
pub struct IntEvalReport {
    pub bpb: f64,
    pub route_counts: Vec<usize>,
    pub float_vs_int_flips: usize,
    pub total_routes: usize,
    pub under_quarter_uniform_pct: f64,
    /// Extremes the integer bound checks saw during this evaluation.
    pub bounds: BoundTrace,
}

fn normalize(values: &[f32], gain: &[f32]) -> Vec<f32> {
    let mean_square = values.iter().map(|x| x * x).sum::<f32>() / values.len() as f32;
    let inv = (mean_square + 1e-5).sqrt().recip();
    values.iter().zip(gain).map(|(x, g)| x * inv * g).collect()
}

pub fn eval_integer_sequence(
    cfg: &RecurrentConfig,
    params: &[Vec<f32>],
    tokens: &[usize],
    active_expert_cap: Option<usize>,
) -> Result<IntEvalReport, String> {
    if cfg.recall != RecallMode::None || cfg.canon_taps != 0 {
        return Err("packed projection evaluation does not implement recall or Canon taps".into());
    }
    let specs = cfg.param_specs();
    let mut map = std::collections::BTreeMap::new();
    for ((name, _), vals) in specs.into_iter().zip(params.iter()) {
        map.insert(name, vals.as_slice());
    }
    let (v, d, h, l, e) = (cfg.vocab, cfg.dim, cfg.hidden, cfg.layers, cfg.experts);

    // Pre-quantize all matrices under cfg.pack!
    let q_mat = |name: &str, rows: usize, cols: usize| -> Result<QuantMatrix, String> {
        let flat = map[name];
        let mut qrows = Vec::with_capacity(rows);
        let mut scales = Vec::with_capacity(rows);
        for r in 0..rows {
            let (qr, num, sh) = quantize_ternary_row(&flat[r * cols..(r + 1) * cols], cfg.pack)?;
            qrows.push(qr);
            scales.push((num, sh));
        }
        Ok((qrows, scales))
    };

    let (whead_q, whead_s) = q_mat("whead", v, d)?;
    let mut state_h = vec![vec![0.0f32; d]; l];
    let mut state_p = vec![vec![0.0f32; d]; l];
    let mut prev2 = 0usize;
    let mut prev1 = 0usize;

    let mut total_nll = 0.0f64;
    let mut scored = 0usize;
    let mut route_counts = vec![0usize; e.max(1)];
    let mut float_vs_int_flips = 0usize;
    let mut total_routes = 0usize;
    let mut bounds = BoundTrace::default();

    let pool = active_expert_cap.unwrap_or(e).clamp(1, e.max(1));

    for pos in 0..tokens.len().saturating_sub(1) {
        let tok = tokens[pos];
        let tgt = tokens[pos + 1];
        let b2 = hash_bigram(prev1, tok, v);
        let b3 = hash_trigram(prev2, b2, v);

        let emb = map["emb"];
        let mut x: Vec<f32> = emb[tok * d..(tok + 1) * d].to_vec();
        if cfg.lookup.has_ngram() {
            let bi = map["ngram_bi"];
            let tri = map["ngram_tri"];
            for (c, xc) in x.iter_mut().enumerate() {
                *xc += 0.25 * bi[b2 * d + c] + 0.25 * tri[b3 * d + c];
            }
        }

        for li in 0..l {
            let mu = map[&format!("l{li}_mu")];
            let mut shifted = vec![0.0f32; d];
            for c in 0..d {
                let m = 1.0 / (1.0 + (-mu[c]).exp());
                shifted[c] = state_p[li][c] + (x[c] - state_p[li][c]) * m;
                state_p[li][c] = x[c];
            }
            let xn = normalize(&shifted, map[&format!("l{li}_rms_mix")]);
            let (xq, xsc) = quantize_act_for_pack(&xn, cfg.pack)?;
            let (wz_q, wz_s) = q_mat(&format!("l{li}_wz"), d, d)?;
            let (wv_q, wv_s) = q_mat(&format!("l{li}_wv"), d, d)?;
            let (wo_q, wo_s) = q_mat(&format!("l{li}_wo"), d, d)?;
            let z_i = packed_int_matvec(
                &wz_q,
                &wz_s,
                &xq,
                cfg.pack,
                RoundingRule::HalfUpCarry,
                &mut bounds,
            )?;
            let v_i = packed_int_matvec(
                &wv_q,
                &wv_s,
                &xq,
                cfg.pack,
                RoundingRule::HalfUpCarry,
                &mut bounds,
            )?;
            let mut h_out = vec![0.0f32; d];
            for c in 0..d {
                let zf = 1.0 / (1.0 + (-(f32::from(z_i[c]) * xsc)).exp());
                let vf = f32::from(v_i[c]) * xsc;
                state_h[li][c] = state_h[li][c] * (1.0 - zf) + vf * zf;
                h_out[c] = state_h[li][c];
            }
            let (hq, hsc) = quantize_act_for_pack(&h_out, cfg.pack)?;
            let o_i = packed_int_matvec(
                &wo_q,
                &wo_s,
                &hq,
                cfg.pack,
                RoundingRule::HalfUpCarry,
                &mut bounds,
            )?;
            for (xc, &ov) in x.iter_mut().zip(&o_i) {
                *xc += f32::from(ov) * hsc;
            }

            // Shared FFN
            let xf = normalize(&x, map[&format!("l{li}_rms_ffn")]);
            let (fq, fsc) = quantize_act_for_pack(&xf, cfg.pack)?;
            let (w1_q, w1_s) = q_mat(&format!("l{li}_w1_sh"), h, d)?;
            let (w3_q, w3_s) = q_mat(&format!("l{li}_w3_sh"), h, d)?;
            let (w2_q, w2_s) = q_mat(&format!("l{li}_w2_sh"), d, h)?;
            let g1 = packed_int_matvec(
                &w1_q,
                &w1_s,
                &fq,
                cfg.pack,
                RoundingRule::HalfUpCarry,
                &mut bounds,
            )?;
            let g3 = packed_int_matvec(
                &w3_q,
                &w3_s,
                &fq,
                cfg.pack,
                RoundingRule::HalfUpCarry,
                &mut bounds,
            )?;
            let mut mid = vec![0.0f32; h];
            for c in 0..h {
                let a = f32::from(g1[c]) * fsc;
                let mut u = f32::from(g3[c]) * fsc;
                if cfg.lookup.has_indexed_up() {
                    let key = match cfg.lookup {
                        LookupMode::BigramIndexedUp => b2,
                        _ => tok,
                    };
                    u += map[&format!("l{li}_idx_up")][key * h + c];
                }
                mid[c] = (a / (1.0 + (-a).exp())) * u;
            }
            let (mq, msc) = quantize_act_for_pack(&mid, cfg.pack)?;
            let d_i = packed_int_matvec(
                &w2_q,
                &w2_s,
                &mq,
                cfg.pack,
                RoundingRule::HalfUpCarry,
                &mut bounds,
            )?;
            for (xc, &dv) in x.iter_mut().zip(&d_i) {
                *xc += f32::from(dv) * msc;
            }

            // Routed MoE expert (#131) + float-vs-int route flip telemetry
            if cfg.routing != RoutingMode::Dense && e > 1 {
                let r_flat = map[&format!("l{li}_router")];
                let float_exp = match cfg.routing {
                    RoutingMode::HashBigram => b2 % pool,
                    _ => (0..pool)
                        .max_by(|&a, &b| {
                            let da: f32 = r_flat[a * d..(a + 1) * d]
                                .iter()
                                .zip(&xf)
                                .map(|(w, v)| w * v)
                                .sum();
                            let db: f32 = r_flat[b * d..(b + 1) * d]
                                .iter()
                                .zip(&xf)
                                .map(|(w, v)| w * v)
                                .sum();
                            da.total_cmp(&db)
                        })
                        .unwrap_or(0),
                };
                let int_exp = match cfg.routing {
                    RoutingMode::HashBigram => b2 % pool,
                    _ => {
                        let (rq, rs) = q_mat(&format!("l{li}_router"), e, d)?;
                        let r_i = packed_int_matvec(
                            &rq,
                            &rs,
                            &fq,
                            cfg.pack,
                            RoundingRule::HalfUpCarry,
                            &mut bounds,
                        )?;
                        r_i.iter()
                            .take(pool)
                            .enumerate()
                            .max_by_key(|&(_, &v)| v)
                            .map_or(0, |(i, _)| i)
                    }
                };
                if float_exp != int_exp {
                    float_vs_int_flips += 1;
                }
                route_counts[int_exp] += 1;
                total_routes += 1;

                let (wup_q, wup_s) = q_mat(&format!("l{li}_wup_e{int_exp}"), h, d)?;
                let (wdn_q, wdn_s) = q_mat(&format!("l{li}_wdown_e{int_exp}"), d, h)?;
                let u_i = packed_int_matvec(
                    &wup_q,
                    &wup_s,
                    &fq,
                    cfg.pack,
                    RoundingRule::HalfUpCarry,
                    &mut bounds,
                )?;
                let u_f: Vec<f32> = u_i
                    .iter()
                    .map(|&v| {
                        let a = f32::from(v) * fsc;
                        a / (1.0 + (-a).exp())
                    })
                    .collect();
                let (uq, usc) = quantize_act_for_pack(&u_f, cfg.pack)?;
                let dn_i = packed_int_matvec(
                    &wdn_q,
                    &wdn_s,
                    &uq,
                    cfg.pack,
                    RoundingRule::HalfUpCarry,
                    &mut bounds,
                )?;
                for (xc, &dv) in x.iter_mut().zip(&dn_i) {
                    *xc += f32::from(dv) * usc;
                }
            }

            if let LookupMode::LookupExperts(k) = cfg.lookup {
                let tbl = map[&format!("l{li}_lkp_exp")];
                let row = (b2 % k) * v + tok;
                for (c, xc) in x.iter_mut().enumerate() {
                    *xc += 0.25 * tbl[row * d + c];
                }
            }
        }

        let x_fin = normalize(&x, map["rms_final"]);
        let (fin_q, fin_sc) = quantize_act_for_pack(&x_fin, cfg.pack)?;
        let logits_i = packed_int_matvec(
            &whead_q,
            &whead_s,
            &fin_q,
            cfg.pack,
            RoundingRule::HalfUpCarry,
            &mut bounds,
        )?;
        let logits_f: Vec<f64> = logits_i
            .iter()
            .map(|&lv| f64::from(lv) * f64::from(fin_sc))
            .collect();
        let max_l = logits_f.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let lse = max_l
            + logits_f
                .iter()
                .map(|&lv| (lv - max_l).exp())
                .sum::<f64>()
                .ln();
        total_nll += lse - logits_f[tgt];
        scored += 1;

        prev2 = prev1;
        prev1 = tok;
    }

    let bpb = if scored > 0 {
        (total_nll / scored as f64) / std::f64::consts::LN_2
    } else {
        0.0
    };
    let uniform = (total_routes as f64) / (pool as f64).max(1.0);
    let under_q = route_counts
        .iter()
        .take(pool)
        .filter(|&&c| (c as f64) < 0.25 * uniform)
        .count();
    let under_quarter_uniform_pct = 100.0 * (under_q as f64) / (pool as f64).max(1.0);
    Ok(IntEvalReport {
        bpb,
        route_counts,
        float_vs_int_flips,
        total_routes,
        under_quarter_uniform_pct,
        bounds,
    })
}

// ============================================================================
// Direct `t4s-pkg-v1` Package Export (#104 + #130)
// ============================================================================

fn patterns_t3() -> [[i8; 3]; 27] {
    let mut gray = vec![[0i8; 3]];
    for lane in 0..3 {
        let prev = gray;
        gray = Vec::with_capacity(prev.len() * 3);
        for trit in [-1i8, 0, 1] {
            for i in 0..prev.len() {
                let rank = if trit == 0 { prev.len() - i - 1 } else { i };
                let mut pat = prev[rank];
                pat[lane] = trit;
                gray.push(pat);
            }
        }
    }
    gray.try_into().unwrap()
}

fn pack_t3_gray_bytes(rows: &[Vec<i8>], cols: usize) -> Vec<u8> {
    assert!(cols.is_multiple_of(3));
    let groups = cols / 3;
    let gray = patterns_t3();
    let mut out = Vec::with_capacity(rows.len() * groups);
    for row in rows {
        for g in 0..groups {
            let pat = [row[3 * g], row[3 * g + 1], row[3 * g + 2]];
            let rank = gray.iter().position(|p| *p == pat).unwrap();
            out.push((2 * rank) as u8);
        }
    }
    out
}

/// The run that produced the parameters handed to `export_recurrent_package`.
/// The manifest records these values instead of fixed literals.
pub struct RecurrentExportRun<'a> {
    /// Token sequences the parameters were trained on, in training order.
    pub train_seqs: &'a [Vec<usize>],
    /// Optimizer updates applied to the exported parameters.
    pub updates: u64,
    /// Backend the updates ran on.
    pub backend: &'a str,
    /// Seed passed to `init_params_host`.
    pub seed: u64,
}

/// Sealed set bound to exported `recurrent-text` packages. The binding names the
/// held-out file for this family; it does not claim the package was scored on it
/// (`eval_sealed_sha256` stays `none`).
pub const RECURRENT_SEALED_PATH: &str = "test/sealed/harbor-fact-families-v1.tsv";
pub const RECURRENT_SEALED_SHA256: &str =
    "06a05ffcdb9ccedac3ff764fcc47892851163d799da562444429161316aac53c";

/// Deterministic bytes for a list of token sequences in the order given:
/// `u32` LE sequence count, then per sequence a `u32` LE length and its ids as `u32` LE.
pub fn token_seqs_bytes(seqs: &[Vec<usize>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + seqs.iter().map(|s| 4 + 4 * s.len()).sum::<usize>());
    out.extend_from_slice(&(seqs.len() as u32).to_le_bytes());
    for seq in seqs {
        out.extend_from_slice(&(seq.len() as u32).to_le_bytes());
        for &tok in seq {
            out.extend_from_slice(&(tok as u32).to_le_bytes());
        }
    }
    out
}

/// Deterministic bytes for the anonymous token-id table `0..vocab`:
/// `u32` LE count, then each id as `u32` LE. The recurrent fixtures have no symbol names.
pub fn token_id_table_bytes(vocab: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 * vocab);
    out.extend_from_slice(&(vocab as u32).to_le_bytes());
    for id in 0..vocab {
        out.extend_from_slice(&(id as u32).to_le_bytes());
    }
    out
}

/// Export layer 0 + head of a trained 2-expert `RecurrentConfig` (`dim % 3 == 0`, `hidden % 3 == 0`)
/// directly to a verified `t4s-pkg-v1` package on disk (#104)!
pub fn export_recurrent_package(
    cfg: &RecurrentConfig,
    params: &[Vec<f32>],
    out_dir: &Path,
    name: &str,
    run: &RecurrentExportRun,
) -> Result<model_pkg::VerifiedPackage, String> {
    if !cfg.dim.is_multiple_of(3) || !cfg.hidden.is_multiple_of(3) {
        return Err("t4s-pkg-v1 T3 export requires dim and hidden multiples of 3".into());
    }
    fs::create_dir_all(out_dir.join("tensors"))
        .map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;
    let specs = cfg.param_specs();
    let mut map = std::collections::BTreeMap::new();
    for ((k, _), v) in specs.into_iter().zip(params.iter()) {
        map.insert(k, v.as_slice());
    }
    let (v, d, h) = (cfg.vocab, cfg.dim, cfg.hidden);
    let mut tensors = Vec::new();
    let mut layers = Vec::new();

    let mut write_t =
        |tname: &str, fmt: TensorFormat, shape: Vec<usize>, bytes: &[u8]| -> Result<(), String> {
            let rel = format!("tensors/{tname}.t4t");
            fs::write(out_dir.join(&rel), bytes).map_err(|e| format!("write {tname}: {e}"))?;
            tensors.push(TensorSpec {
                name: tname.to_string(),
                rel_path: rel,
                format: fmt,
                shape,
                bytes: bytes.len(),
                sha256: sha256_hex(bytes),
            });
            Ok(())
        };

    // Standard 1,152-byte LUT block matching src/pkg_runtime.s
    let mut luts = Vec::with_capacity(1152);
    for i in 0..128u16 {
        luts.extend_from_slice(&(i * i).to_le_bytes());
    }
    for idx in 0..256usize {
        let mean_sq = ((idx.max(1) * 8192) as f64) / (d as f64);
        luts.push((256.0 / mean_sq.sqrt()).round().clamp(1.0, 255.0) as u8);
    }
    for i in 0..256usize {
        let x = (i as f64 - 128.0) / 32.0;
        luts.push(
            ((1.0 / (1.0 + (-x).exp())) * 255.0)
                .round()
                .clamp(1.0, 254.0) as u8,
        );
    }
    for m in 0..128usize {
        luts.push(((m * m) >> 7).min(127) as u8);
    }
    for i in 0..256usize {
        let diff = (i as f64 - 255.0) / 32.0;
        luts.push((255.0 * diff.exp()).round().clamp(0.0, 255.0) as u8);
    }
    write_t("luts", TensorFormat::U8, vec![luts.len()], &luts)?;
    layers.push(LayerSpec {
        index: layers.len(),
        op: LayerOp::Lut,
        rows: 1,
        cols: luts.len(),
        format: TensorFormat::U8,
        shift: 0,
        accum_bound: 255,
        tensor_name: "luts".into(),
        scale_tensor: None,
    });
    write_t("input", TensorFormat::U8, vec![3], &[1, 2, 3])?;
    write_t(
        "init_state",
        TensorFormat::I16Le,
        vec![d * 2],
        &vec![0u8; d * 4],
    )?;

    let quant_i8_tbl = |raw: &[f32]| -> Vec<u8> {
        let max = raw.iter().map(|v| v.abs()).fold(1e-6f32, f32::max);
        let sc = max / 96.0;
        raw.iter()
            .map(|&v| ((v / sc).round().clamp(-96.0, 96.0) as i8) as u8)
            .collect()
    };
    write_t(
        "emb",
        TensorFormat::I8,
        vec![v, d],
        &quant_i8_tbl(map["emb"]),
    )?;
    layers.push(LayerSpec {
        index: layers.len(),
        op: LayerOp::Embed,
        rows: v,
        cols: d,
        format: TensorFormat::I8,
        shift: 0,
        accum_bound: 127,
        tensor_name: "emb".into(),
        scale_tensor: None,
    });
    for (tname, src) in [("ngram_bi", "ngram_bi"), ("ngram_tri", "ngram_tri")] {
        let bytes = map
            .get(src)
            .map(|s| quant_i8_tbl(s))
            .unwrap_or_else(|| vec![0u8; v * d]);
        write_t(tname, TensorFormat::I8, vec![v, d], &bytes)?;
        layers.push(LayerSpec {
            index: layers.len(),
            op: LayerOp::Ngram,
            rows: v,
            cols: d,
            format: TensorFormat::I8,
            shift: 0,
            accum_bound: 127,
            tensor_name: tname.into(),
            scale_tensor: None,
        });
    }

    let proj_list = [
        ("wz", "sz", "l0_wz", d, d, LayerOp::T3Proj),
        ("wv", "sv", "l0_wv", d, d, LayerOp::T3Proj),
        ("wo", "so", "l0_wo", d, d, LayerOp::T3Proj),
        (
            "wrouter",
            "sr",
            "l0_router",
            cfg.experts.max(2),
            d,
            LayerOp::T3Proj,
        ),
        ("wup_e0", "su0", "l0_wup_e0", h, d, LayerOp::T3Proj),
        ("wdown_e0", "sd0", "l0_wdown_e0", d, h, LayerOp::T3Proj),
        ("wup_e1", "su1", "l0_wup_e1", h, d, LayerOp::T3Proj),
        ("wdown_e1", "sd1", "l0_wdown_e1", d, h, LayerOp::T3Proj),
        ("whead", "shd", "whead", v, d, LayerOp::HeadT3),
    ];
    for (wn, sn, src_key, rows, cols, op) in proj_list {
        let flat = map.get(src_key).copied();
        let mut qrows = Vec::with_capacity(rows);
        let mut sbytes = Vec::with_capacity(rows * 3);
        for r in 0..rows {
            let row_slice: Vec<f32> = if let Some(s) = flat {
                if (r + 1) * cols <= s.len() {
                    s[r * cols..(r + 1) * cols].to_vec()
                } else {
                    vec![0.0; cols]
                }
            } else {
                vec![0.0; cols]
            };
            let (qr, num, sh) = quantize_ternary_row(&row_slice, PackMode::T3)?;
            qrows.push(qr);
            sbytes.extend_from_slice(&num.to_le_bytes());
            sbytes.push(sh);
        }
        let packed = pack_t3_gray_bytes(&qrows, cols);
        write_t(wn, TensorFormat::T3Gray, vec![rows, cols], &packed)?;
        write_t(sn, TensorFormat::RowScaleU16U8, vec![rows], &sbytes)?;
        layers.push(LayerSpec {
            index: layers.len(),
            op,
            rows,
            cols,
            format: TensorFormat::T3Gray,
            shift: 10,
            accum_bound: (cols as u64) * 127,
            tensor_name: wn.into(),
            scale_tensor: Some(sn.into()),
        });
    }

    let manifest = PackageManifest {
        family: ModelFamily::RecurrentText,
        name: name.to_string(),
        rounding: RoundingRule::HalfUpCarry,
        act_frac_bits: 6,
        logit_frac_bits: 6,
        accum_bits: 32,
        symbol_set_name: format!("synthetic-fixture-token-ids-{v}"),
        symbol_set_size: v,
        symbol_set_sha256: sha256_hex(&token_id_table_bytes(v)),
        emit_mode: EmitMode::RomPack,
        recipe: "recurrent-ternary-v1".into(),
        seed: run.seed,
        trainer_rev: option_env!("T4S_GIT_REV").unwrap_or("dev").into(),
        backend: run.backend.into(),
        optimizer: "sgd".into(),
        schedule: "constant".into(),
        updates: run.updates,
        parent_sha256: None,
        corpus_source: "synthetic-fixture-token-sequences".into(),
        corpus_rev: "v1".into(),
        corpus_license: "Apache-2.0".into(),
        corpus_role: CorpusRole::Synthetic,
        corpus_split_rule: "synthetic".into(),
        corpus_sha256: sha256_hex(&token_seqs_bytes(run.train_seqs)),
        teacher_spec: "none".into(),
        judge_rubric: "none".into(),
        eval_dev_summary: "recurrent-export-check".into(),
        eval_sealed_sha256: None,
        sealed: vec![SealedBinding {
            path: RECURRENT_SEALED_PATH.into(),
            sha256: RECURRENT_SEALED_SHA256.into(),
        }],
        corpus_docs: Vec::new(),
        layers,
        tensors,
    };
    let mpath = out_dir.join("manifest.t4s");
    fs::write(&mpath, manifest.render()).map_err(|e| format!("write manifest: {e}"))?;
    model_pkg::check_package(&mpath)
}

// ============================================================================
// Training Helper & Experiment Runners (recurrent-check, E4, X1/X2, P1/P2, E5)
// ============================================================================

fn train_steps(
    cfg: &RecurrentConfig,
    init_host: Vec<Vec<f32>>,
    seqs: &[Vec<usize>],
    steps: usize,
    lr: f64,
    dev: &Device,
) -> Result<(Vec<Vec<f32>>, f64), String> {
    train_segment(cfg, init_host, seqs, 0..steps, |_| lr, dev, seq_loss)
}

// SGD has no momentum state. A fork needs only weights and the absolute
// update index, which also selects the example and nested expert budget.
fn train_segment(
    cfg: &RecurrentConfig,
    init_host: Vec<Vec<f32>>,
    seqs: &[Vec<usize>],
    steps: std::ops::Range<usize>,
    rate: impl Fn(usize) -> f64,
    dev: &Device,
    objective: impl Fn(Tensor<2>, &[usize], &Device) -> Tensor<1>,
) -> Result<(Vec<Vec<f32>>, f64), String> {
    let mut flat: Vec<Tensor<1>> = init_host
        .into_iter()
        .map(|v| Tensor::from_data(TensorData::new(v.clone(), [v.len()]), dev).require_grad())
        .collect();
    let mut last_loss = 0.0f64;
    for step in steps {
        let lr = rate(step);
        let seq = &seqs[step % seqs.len()];
        let cap = if cfg.routing == RoutingMode::NestedDropout {
            let counts = [2usize, 4, 8];
            Some(counts[step % counts.len()].min(cfg.experts))
        } else {
            None
        };
        let (logits, _) = forward_sequence(cfg, &flat, &seq[..seq.len() - 1], None, cap, dev);
        let loss = objective(logits, &seq[1..], dev);
        last_loss = f64::from(loss.clone().into_scalar::<f32>());
        if !last_loss.is_finite() {
            return Err(format!("non-finite recurrent loss at step {step}"));
        }
        let grads = loss.backward();
        let mut next = Vec::with_capacity(flat.len());
        for p in flat {
            let updated = if let Some(g) = p.grad(&grads) {
                let g_t = Tensor::from_data(g.into_data(), dev);
                (p.detach() - g_t * lr).detach()
            } else {
                p.detach()
            };
            next.push(updated.require_grad());
        }
        flat = next;
    }
    let out: Vec<Vec<f32>> = flat
        .into_iter()
        .map(|t| t.into_data().try_to_vec::<f32>().unwrap())
        .collect();
    Ok((out, last_loss))
}

/// `recurrent-check`: finite-difference gradient check, exact resume check, state-blob
/// chunked==unchunked check, and `t4s-pkg-v1` export round-trip (#130, #104).
pub fn run_check(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or_else(|| default_backend().into());
    let dev = device(&backend)?;
    let cfg = RecurrentConfig::tiny_default();
    let init_seed = 130u64;
    let host_p = init_params_host(&cfg, init_seed);
    let seq = vec![1usize, 5, 9, 13, 17, 21, 9, 13];

    // 1. Central finite-difference gradient check across key families
    let flat: Vec<Tensor<1>> = host_p
        .iter()
        .map(|v| Tensor::from_data(TensorData::new(v.clone(), [v.len()]), &dev).require_grad())
        .collect();
    let (logits, full_state) =
        forward_sequence(&cfg, &flat, &seq[..seq.len() - 1], None, None, &dev);
    let loss = seq_loss(logits.clone(), &seq[1..], &dev);
    let base_loss = f64::from(loss.clone().into_scalar::<f32>());
    let grads = loss.backward();
    let specs = cfg.param_specs();
    let eps = 1e-3f32;
    let probe_names = [
        "emb",
        "l0_mu",
        "l0_canon_mix",
        "l0_wz",
        "l0_wv",
        "l1_rec_q",
        "whead",
    ];
    let mut max_err = 0.0f64;
    for pname in probe_names {
        let fam_idx = specs
            .iter()
            .position(|(n, _)| n == pname)
            .ok_or_else(|| format!("missing probe param {pname}"))?;
        let ad_g = flat[fam_idx]
            .grad(&grads)
            .ok_or_else(|| format!("missing gradient for {pname}"))?
            .into_data()
            .try_to_vec::<f32>()
            .unwrap()[0] as f64;
        let mut p_plus = host_p.clone();
        let mut p_minus = host_p.clone();
        p_plus[fam_idx][0] += eps;
        p_minus[fam_idx][0] -= eps;
        let eval_l = |hp: &[Vec<f32>]| -> f64 {
            let f: Vec<Tensor<1>> = hp
                .iter()
                .map(|v| Tensor::from_data(TensorData::new(v.clone(), [v.len()]), &dev))
                .collect();
            let (lg, _) = forward_sequence(&cfg, &f, &seq[..seq.len() - 1], None, None, &dev);
            f64::from(seq_loss(lg, &seq[1..], &dev).into_scalar::<f32>())
        };
        let fd_g = (eval_l(&p_plus) - eval_l(&p_minus)) / f64::from(2.0 * eps);
        let err = (ad_g - fd_g).abs();
        max_err = max_err.max(err);
        if err > 3e-3 {
            return Err(format!(
                "gradient check failed on {pname}: autodiff={ad_g:.6} fd={fd_g:.6} err={err:.6}"
            ));
        }
    }

    // 2. Fixed-size state export/import blob check: chunked (3 + 4) == unchunked (7)
    let flat_ng: Vec<Tensor<1>> = host_p
        .iter()
        .map(|v| Tensor::from_data(TensorData::new(v.clone(), [v.len()]), &dev))
        .collect();
    let (_, mid_state) = forward_sequence(&cfg, &flat_ng, &seq[..3], None, None, &dev);
    let blob_bytes = mid_state.to_bytes();
    let restored = RecurrentStateBlob::from_bytes(&blob_bytes, &cfg)?;
    let (tail_logits, tail_state) = forward_sequence(
        &cfg,
        &flat_ng,
        &seq[3..seq.len() - 1],
        Some(&restored),
        None,
        &dev,
    );
    let full_v: Vec<f32> = logits.into_data().try_to_vec::<f32>().unwrap();
    let tail_v: Vec<f32> = tail_logits.into_data().try_to_vec::<f32>().unwrap();
    let tail_start = 3 * cfg.vocab;
    let max_state_diff = full_v[tail_start..]
        .iter()
        .zip(&tail_v)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    let max_h_diff = full_state
        .h
        .iter()
        .flatten()
        .zip(tail_state.h.iter().flatten())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    if max_state_diff > 1e-5 || max_h_diff > 1e-5 || full_state.to_bytes().len() != blob_bytes.len()
    {
        return Err(format!(
            "state blob resume mismatch: max_logit_diff={max_state_diff} max_h_diff={max_h_diff}"
        ));
    }

    // 3. Exact training resume check: 4 straight steps == 2 steps + save/load + 2 steps
    let tmp_dir = std::env::temp_dir().join(format!("t4s-rec-check-{}", std::process::id()));
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("mkdir: {e}"))?;
    let ckpt_path = tmp_dir.join("step2.t4sr");
    let seqs = vec![seq.clone()];
    let straight_steps = 4usize;
    let (straight, loss_straight) =
        train_steps(&cfg, host_p.clone(), &seqs, straight_steps, 0.05, &dev)?;
    let (half1, _) = train_steps(&cfg, host_p.clone(), &seqs, 2, 0.05, &dev)?;
    save_checkpoint(&ckpt_path, &cfg, 2, &half1)?;
    let (step_r, loaded) = load_checkpoint(&ckpt_path, &cfg)?;
    if step_r != 2 {
        return Err(format!("resume step {step_r} != 2"));
    }
    let (resumed, loss_resumed) = train_steps(&cfg, loaded, &seqs, 2, 0.05, &dev)?;
    let max_resume_diff = straight
        .iter()
        .flat_map(|v| v.iter())
        .zip(resumed.iter().flat_map(|v| v.iter()))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    if max_resume_diff > 1e-6 {
        return Err(format!("resume mismatch: max param diff {max_resume_diff}"));
    }

    // 4. Direct `t4s-pkg-v1` export and validator round-trip (#104)
    let pkg_dir = tmp_dir.join("pkg");
    // The package is a synthetic fixture: one hand-written sequence, `straight_steps` SGD updates.
    let pkg = export_recurrent_package(
        &cfg,
        &straight,
        &pkg_dir,
        "recurrent-synthetic-fixture",
        &RecurrentExportRun {
            train_seqs: &seqs,
            updates: straight_steps as u64,
            backend: &backend,
            seed: init_seed,
        },
    );
    let _ = fs::remove_dir_all(&tmp_dir);
    let pkg = pkg?;

    Ok(format!(
        "recurrent-check passed (backend={backend}, params={}, base_loss={base_loss:.5}):\n  gradient check (7 probes incl. Canon+minGRU+GatedDelta): max_err={max_err:.6} <= 0.003\n  state blob ({} B): chunked==unchunked max_diff={max_state_diff:.2e}\n  exact resume (2+2==4 steps): loss {loss_straight:.6} vs {loss_resumed:.6}, max_param_diff={max_resume_diff:.2e}\n  t4s-pkg-v1 export verified (synthetic fixture {}, {} sequence, updates={}, backend={}, corpus_sha256={}): {} tensors ({} B), manifest_sha256={}",
        cfg.total_params(),
        blob_bytes.len(),
        pkg.manifest.name,
        seqs.len(),
        pkg.manifest.updates,
        pkg.manifest.backend,
        pkg.manifest.corpus_sha256,
        pkg.manifest.tensors.len(),
        pkg.total_tensor_bytes,
        pkg.manifest_sha256
    ))
}

/// Synthetic name-binding recall stream for E4 (#130).
fn make_name_binding_stream(seed: u64, count: usize, vocab: usize) -> Vec<Vec<usize>> {
    let mut rng = Rng64(seed | 1);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let key1 = 2 + (rng.next_u64() as usize % (vocab / 2 - 2));
        let val1 = vocab / 2 + (rng.next_u64() as usize % (vocab / 2));
        let key2 = 2 + (rng.next_u64() as usize % (vocab / 2 - 2));
        let val2 = vocab / 2 + (rng.next_u64() as usize % (vocab / 2));
        let mut seq = vec![1, key1, val1, key2, val2];
        for _ in 0..6 {
            seq.push(2 + (rng.next_u64() as usize % (vocab - 2)));
        }
        seq.push(key1);
        seq.push(val1); // recall target!
        out.push(seq);
    }
    out
}

mod recall;
pub use recall::run_e4;

// Hold every shared tensor fixed at initialization. Adding e.g. an input table
// would otherwise advance the generator before the first shared projection.
fn paired_init(cfg: &RecurrentConfig, seed: u64) -> Vec<Vec<f32>> {
    let base = RecurrentConfig {
        recall: RecallMode::None,
        lookup: LookupMode::None,
        ..cfg.clone()
    };
    let shared: std::collections::BTreeMap<_, _> = base
        .param_specs()
        .into_iter()
        .zip(init_params_host(&base, seed))
        .collect();
    cfg.param_specs()
        .into_iter()
        .zip(init_params_host(cfg, seed ^ 0xa51c_1280))
        .map(|(spec, extra)| shared.get(&spec).cloned().unwrap_or(extra))
        .collect()
}

fn study_number(
    args: &[String],
    name: &str,
    default: usize,
    range: std::ops::RangeInclusive<usize>,
) -> Result<usize, String> {
    if !args.iter().any(|arg| arg == name) {
        return Ok(default);
    }
    flag(args, name)
        .and_then(|s| s.parse().ok())
        .filter(|n| range.contains(n))
        .ok_or_else(|| format!("{name} requires an integer in {range:?}"))
}
/// Shared label for the three toy studies below. They train a few SGD steps on a
/// handful of synthetic sequences, so their numbers only show that the pipeline runs.
const TOY_STUDY_NOTE: &str = "pipeline smoke test only, not evidence about a real model";

/// Train and held-out dev streams for one toy study.
struct ToyStreams {
    train: Vec<Vec<usize>>,
    train_eval: Vec<usize>,
    dev_eval: Vec<usize>,
    dev_count: usize,
}

/// Build the synthetic train stream and a separately seeded dev stream, and refuse to
/// continue if any dev sequence also appears in the training stream.
fn toy_streams(
    train_seed: u64,
    dev_seed: u64,
    count: usize,
    vocab: usize,
) -> Result<ToyStreams, String> {
    let train = make_name_binding_stream(train_seed, count, vocab);
    let dev = make_name_binding_stream(dev_seed, count, vocab);
    if let Some(shared) = dev.iter().position(|d| train.contains(d)) {
        return Err(format!(
            "toy study dev stream (seed {dev_seed}) sequence {shared} also appears in the training stream (seed {train_seed})"
        ));
    }
    Ok(ToyStreams {
        train_eval: train.iter().flat_map(|s| s.iter().copied()).collect(),
        dev_eval: dev.iter().flat_map(|s| s.iter().copied()).collect(),
        dev_count: dev.len(),
        train,
    })
}

/// Second header line shared by the toy studies: what the data is and what the numbers mean.
fn toy_study_note(streams: &ToyStreams, train_seed: u64, dev_seed: u64, vocab: usize) -> String {
    format!(
        "  note: {TOY_STUDY_NOTE}; vocab {vocab}, {} train and {} dev synthetic name-binding sequences (seeds {train_seed}/{dev_seed}), train_int_bpb is a train-set fit, uniform_bpb={:.4}\n",
        streams.train.len(),
        streams.dev_count,
        (vocab as f64).log2()
    )
}

fn flip_pct(rep: &IntEvalReport) -> f64 {
    if rep.total_routes > 0 {
        100.0 * (rep.float_vs_int_flips as f64) / (rep.total_routes as f64)
    } else {
        0.0
    }
}

/// `moe-bakeoff`: X1/X2 routed MoE & nested member dropout bake-off (#131). Toy synthetic study.
pub fn run_moe_bakeoff(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or_else(|| default_backend().into());
    let dev = device(&backend)?;
    let steps: usize = flag(args, "--steps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let (train_seed, dev_seed, vocab) = (1310u64, 1312u64, 24usize);
    let streams = toy_streams(train_seed, dev_seed, 6, vocab)?;

    let mut out = format!(
        "moe-bakeoff (#131 X1/X2 + nested dropout, toy synthetic study, backend={backend}, steps={steps}):\n"
    );
    out.push_str(&toy_study_note(&streams, train_seed, dev_seed, vocab));
    out.push_str("  note: flip, load and route fields are measured on the dev stream\n");
    for (routing, lookup, experts) in [
        (RoutingMode::Dense, LookupMode::None, 1usize),
        (RoutingMode::HashBigram, LookupMode::None, 4),
        (RoutingMode::LearnedRouter, LookupMode::None, 4),
        (RoutingMode::Dense, LookupMode::LookupExperts(4), 1),
        (RoutingMode::NestedDropout, LookupMode::None, 8),
    ] {
        let cfg = RecurrentConfig {
            vocab,
            dim: 12,
            hidden: 18,
            layers: 2,
            experts,
            canon_taps: 0,
            recall: RecallMode::None,
            lookup,
            routing,
            pack: PackMode::T4,
        };
        let init = init_params_host(&cfg, 131);
        let (trained, _) = train_steps(&cfg, init, &streams.train, steps, 0.08, &dev)?;
        let arms: Vec<(String, Option<usize>)> = if routing == RoutingMode::NestedDropout {
            [2usize, 4, 8]
                .iter()
                .map(|&cap| (format!("nested-pool={cap}"), Some(cap)))
                .collect()
        } else {
            let label = if lookup != LookupMode::None {
                lookup.label()
            } else {
                routing.label()
            };
            vec![(label.to_string(), None)]
        };
        for (label, cap) in arms {
            let train_rep = eval_integer_sequence(&cfg, &trained, &streams.train_eval, cap)?;
            let dev_rep = eval_integer_sequence(&cfg, &trained, &streams.dev_eval, cap)?;
            let shown = cap.unwrap_or(dev_rep.route_counts.len());
            let _ = writeln!(
                &mut out,
                "  {label:<18} | rom={:>5} B | train_int_bpb={:.4} | dev_int_bpb={:.4} | float->int_flips={:.2}% | under_25%_load={:.1}% | routes={:?}",
                cfg.estimated_rom_bytes(),
                train_rep.bpb,
                dev_rep.bpb,
                flip_pct(&dev_rep),
                dev_rep.under_quarter_uniform_pct,
                &dev_rep.route_counts[..shown]
            );
        }
    }
    Ok(out.trim_end().to_string())
}

/// `pack-study`: #133 P1/P2 packing study comparing T3 vs T4 vs T5-P1 (L1<=127) vs T5-P2 (>=2 zeros/5).
/// Toy synthetic study.
pub fn run_pack_study(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or_else(|| default_backend().into());
    let dev = device(&backend)?;
    let steps: usize = flag(args, "--steps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let (train_seed, dev_seed, vocab) = (1330u64, 1332u64, 24usize);
    let streams = toy_streams(train_seed, dev_seed, 6, vocab)?;

    let mut out = format!(
        "pack-study (#133 P1/P2 ternary storage format, toy synthetic study, backend={backend}, steps={steps}):\n"
    );
    out.push_str(&toy_study_note(&streams, train_seed, dev_seed, vocab));
    out.push_str(
        "  note: bound fields are the extremes the integer checks saw over the train and dev streams; a violation aborts the study\n",
    );
    for (pack, experts) in [
        (PackMode::T3, 3usize),
        (PackMode::T4, 4),
        (PackMode::T5P1ActClip, 5),
        (PackMode::T5P2TwoZeros, 5),
    ] {
        let cfg = RecurrentConfig {
            vocab,
            dim: 15,    // divisible by 3 and 5!
            hidden: 20, // divisible by 4 and 5!
            layers: 2,
            experts,
            canon_taps: 0,
            recall: RecallMode::None,
            lookup: LookupMode::None,
            routing: RoutingMode::HashBigram,
            pack,
        };
        let init = init_params_host(&cfg, 133);
        let (trained, _) = train_steps(&cfg, init, &streams.train, steps, 0.08, &dev)?;
        let train_rep = eval_integer_sequence(&cfg, &trained, &streams.train_eval, None)?;
        let dev_rep = eval_integer_sequence(&cfg, &trained, &streams.dev_eval, None)?;
        let (tb, db) = (train_rep.bounds, dev_rep.bounds);
        let mut bounds = format!(
            "max_abs_accum={}/32767 over {} checked rows",
            tb.max_abs_accum.max(db.max_abs_accum),
            tb.rows_checked + db.rows_checked
        );
        if let Some(l1) = tb
            .p1_max_group_l1
            .into_iter()
            .chain(db.p1_max_group_l1)
            .max()
        {
            let _ = write!(&mut bounds, " | max_group5_l1={l1}/127");
        }
        if let Some(zeros) = tb
            .p2_min_group_zeros
            .into_iter()
            .chain(db.p2_min_group_zeros)
            .min()
        {
            let _ = write!(&mut bounds, " | min_group5_zeros={zeros} (floor 2)");
        }
        let _ = writeln!(
            &mut out,
            "  {:<28} | experts={experts} | rom={:>5} B | train_int_bpb={:.4} | dev_int_bpb={:.4} | {bounds}",
            pack.label(),
            cfg.estimated_rom_bytes(),
            train_rep.bpb,
            dev_rep.bpb
        );
    }
    Ok(out.trim_end().to_string())
}

mod cooldown;

/// `rom-capacity-study`: #132 E5 6-arm ROM lookup memory benchmark (arms a..f). Toy synthetic study.
pub fn run_rom_capacity_study(args: &[String]) -> Result<String, String> {
    if args.iter().any(|a| a == "--cooldowns") {
        return cooldown::run(args);
    }
    let backend = flag(args, "--backend").unwrap_or_else(|| default_backend().into());
    let dev = device(&backend)?;
    let steps: usize = flag(args, "--steps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let (train_seed, dev_seed, vocab) = (1320u64, 1322u64, 24usize);
    let streams = toy_streams(train_seed, dev_seed, 6, vocab)?;

    let mut out = format!(
        "rom-capacity-study (#132 E5 arms a..f, toy synthetic study, backend={backend}, steps={steps}):\n"
    );
    out.push_str(&toy_study_note(&streams, train_seed, dev_seed, vocab));
    for lookup in [
        LookupMode::None,
        LookupMode::HashedNgram,
        LookupMode::TokenIndexedUp,
        LookupMode::BigramIndexedUp,
        LookupMode::LookupExperts(4),
        LookupMode::NgramAndTokenUp,
    ] {
        let cfg = RecurrentConfig {
            vocab,
            dim: 12,
            hidden: 18,
            layers: 2,
            experts: 1,
            canon_taps: 0,
            recall: RecallMode::None,
            lookup,
            routing: RoutingMode::Dense,
            pack: PackMode::T3,
        };
        let init = paired_init(&cfg, 132);
        let (trained, _) = train_steps(&cfg, init, &streams.train, steps, 0.08, &dev)?;
        let train_rep = eval_integer_sequence(&cfg, &trained, &streams.train_eval, None)?;
        let dev_rep = eval_integer_sequence(&cfg, &trained, &streams.dev_eval, None)?;
        let _ = writeln!(
            &mut out,
            "  {:<20} | rom={:>5} B | train_int_bpb={:.4} | dev_int_bpb={:.4}",
            lookup.label(),
            cfg.estimated_rom_bytes(),
            train_rep.bpb,
            dev_rep.bpb
        );
    }
    Ok(out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_evaluation_uses_trained_norms_and_refuses_unimplemented_layers() {
        let mut cfg = RecurrentConfig::tiny_default();
        let tokens = [1, 5, 15, 2, 19, 6, 5, 15];
        for mode in [
            RecallMode::GatedDelta(6),
            RecallMode::WindowAttn(16),
            RecallMode::None,
        ] {
            cfg.recall = mode;
            assert!(
                eval_integer_sequence(&cfg, &init_params_host(&cfg, 13), &tokens, None).is_err()
            );
        }
        cfg.canon_taps = 0;
        cfg.routing = RoutingMode::Dense;
        let params = init_params_host(&cfg, 13);
        let score = |weights: &[Vec<f32>]| {
            eval_integer_sequence(&cfg, weights, &tokens, None)
                .unwrap()
                .bpb
        };
        let original = score(&params);
        for name in ["l0_rms_mix", "l0_rms_ffn", "rms_final"] {
            let index = cfg
                .param_specs()
                .iter()
                .position(|(n, _)| n == name)
                .unwrap();
            let mut changed = params.clone();
            changed[index].fill(0.0);
            assert_ne!(score(&changed), original, "ignored {name}");
        }
    }

    #[test]
    fn malformed_state_never_supplies_shape_or_window_history() {
        let cfg = RecurrentConfig {
            recall: RecallMode::WindowAttn(4),
            ..RecurrentConfig::tiny_default()
        };
        let valid = RecurrentStateBlob::zeros(&cfg).to_bytes();
        let decode = |bytes: &[u8]| RecurrentStateBlob::from_bytes(bytes, &cfg);
        assert!(decode(&valid).is_ok());
        for len in [0, 8, 70, 74, 80, 116, valid.len() - 4, valid.len() - 1] {
            assert!(decode(&valid[..len]).is_err());
        }
        for (at, value) in [
            (72, cfg.vocab as u32),
            (80, u32::MAX),
            (84, u32::MAX),
            (88, f32::NAN.to_bits()),
            (valid.len() - 4, 5),
            (valid.len() - 8, 1),
        ] {
            let mut bytes = valid.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert!(decode(&bytes).is_err(), "offset {at}");
        }
        let mut bytes = valid;
        bytes[..8].copy_from_slice(STATE_BLOB_MAGIC);
        assert!(decode(&bytes).is_err());
        bytes[..8].copy_from_slice(WINDOW_BLOB_MAGIC);
        bytes.extend_from_slice(&[0; 4]);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn window_state_survives_chunk_boundaries_before_and_after_eviction() {
        let cfg = RecurrentConfig {
            recall: RecallMode::WindowAttn(4),
            routing: RoutingMode::Dense,
            experts: 1,
            ..RecurrentConfig::tiny_default()
        };
        let dev = device("cpu").unwrap();
        let flat: Vec<Tensor<1>> = init_params_host(&cfg, 130)
            .into_iter()
            .map(|v| Tensor::from_data(TensorData::new(v.clone(), [v.len()]), &dev))
            .collect();
        let tokens = [1, 8, 14, 2, 17, 3, 9, 4, 10];
        let (logits, final_state) = forward_sequence(&cfg, &flat, &tokens, None, None, &dev);
        let full = logits.into_data().try_to_vec::<f32>().unwrap();
        for split in [1, 3, 4, 5, 8] {
            let (_, mid) = forward_sequence(&cfg, &flat, &tokens[..split], None, None, &dev);
            let bytes = mid.to_bytes();
            assert_eq!(bytes.len(), final_state.to_bytes().len());
            let restored = RecurrentStateBlob::from_bytes(&bytes, &cfg).unwrap();
            let (tail, state) =
                forward_sequence(&cfg, &flat, &tokens[split..], Some(&restored), None, &dev);
            let tail = tail.into_data().try_to_vec::<f32>().unwrap();
            assert!(
                tail == full[split * cfg.vocab..],
                "changed tail at split {split}"
            );
            assert_eq!(state.to_bytes(), final_state.to_bytes());
        }
    }

    #[test]
    fn recurrent_check_gradient_resume_state_and_pkg_export_pass() {
        let report =
            run_check(&["recurrent-check".into(), "--backend".into(), "cpu".into()]).unwrap();
        assert!(report.contains("gradient check"), "{report}");
        assert!(report.contains("t4s-pkg-v1 export verified"), "{report}");
    }

    #[test]
    fn packing_p1_and_p2_enforce_exact_bounds_and_reject_violations() {
        // P1: per-5-group activation L1 <= 127
        let big_act = vec![
            120.0f32, -120.0, 120.0, -120.0, 120.0, 10.0, 20.0, 30.0, 40.0, 50.0,
        ];
        let (q, _) = quantize_act_for_pack(&big_act, PackMode::T5P1ActClip).unwrap();
        for chunk in q.chunks(5) {
            let l1: i32 = chunk.iter().map(|&v| i32::from(v.unsigned_abs())).sum();
            assert!(l1 <= 127, "P1 L1={l1} > 127");
        }
        // Reject unclipped vector under T5P1ActClip
        let bad_x = vec![40i8; 5]; // L1 = 200 > 127
        let err = packed_int_matvec(
            &[vec![1i8; 5]],
            &[(1024, 10)],
            &bad_x,
            PackMode::T5P1ActClip,
            RoundingRule::HalfUpCarry,
            &mut BoundTrace::default(),
        )
        .unwrap_err();
        assert!(err.contains("T5-P1 accumulator bound"), "{err}");

        // P2: every 5-trit group has at least 2 zeros
        let dense_w = vec![0.9f32, -0.8, 0.7, -0.6, 0.5, -0.4, 0.3, -0.2, 0.1, 0.95];
        let (trits, _, _) = quantize_ternary_row(&dense_w, PackMode::T5P2TwoZeros).unwrap();
        for chunk in trits.chunks(5) {
            assert!(chunk.iter().filter(|&&t| t == 0).count() >= 2);
        }
        // Reject 5-trit group with fewer than 2 zeros
        let bad_w = vec![1i8, -1, 1, -1, 1];
        let err2 = packed_int_matvec(
            &[bad_w],
            &[(1024, 10)],
            &[10i8; 5],
            PackMode::T5P2TwoZeros,
            RoundingRule::HalfUpCarry,
            &mut BoundTrace::default(),
        )
        .unwrap_err();
        assert!(err2.contains("fewer than 2 zeros"), "{err2}");
    }

    #[test]
    fn e4_moe_pack_and_e5_experiment_runners_succeed_on_cpu() {
        let e4 = run_e4(&[
            "--backend".into(),
            "cpu".into(),
            "--steps".into(),
            "2".into(),
            "--cases".into(),
            "1".into(),
        ])
        .unwrap();
        assert!(e4.contains("gated-delta-6"), "{e4}");
        assert_eq!(e4.matches("correct_abstention=").count(), 15);
        assert!(e4.contains("distance=15 direct_value=in"));
        assert!(e4.contains("distance=16 direct_value=out"));
        let moe = run_moe_bakeoff(&[
            "--backend".into(),
            "cpu".into(),
            "--steps".into(),
            "2".into(),
        ])
        .unwrap();
        // Every arm reports computed fields only; no field is a fixed result.
        assert!(!moe.contains("trainer_vs_ref"), "{moe}");
        assert_eq!(
            moe.lines()
                .filter(|l| l.contains("float->int_flips=") && l.contains("routes=["))
                .count(),
            7,
            "{moe}"
        );
        assert!(moe.contains("nested-pool=8"), "{moe}");
        let pk = run_pack_study(&[
            "--backend".into(),
            "cpu".into(),
            "--steps".into(),
            "2".into(),
        ])
        .unwrap();
        assert!(pk.contains("t5-p2"), "{pk}");
        assert!(!pk.contains("bounds=OK"), "{pk}");
        assert_eq!(
            pk.lines().filter(|l| l.contains("max_abs_accum=")).count(),
            4,
            "{pk}"
        );
        // The reported extremes are the measured ones and sit inside their limits.
        let field = |line: &str, key: &str| -> i64 {
            let rest = &line[line
                .find(key)
                .unwrap_or_else(|| panic!("{key} missing in {line}"))
                + key.len()..];
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap()
        };
        for line in pk.lines().filter(|l| l.contains("max_abs_accum=")) {
            let acc = field(line, "max_abs_accum=");
            assert!(acc > 0 && acc <= 32_767, "{line}");
            assert!(field(line, " over ") > 0, "{line}");
        }
        let p1 = pk.lines().find(|l| l.contains("t5-p1")).unwrap();
        assert!((1..=127).contains(&field(p1, "max_group5_l1=")), "{p1}");
        let p2 = pk.lines().find(|l| l.contains("t5-p2")).unwrap();
        assert!(field(p2, "min_group5_zeros=") >= 2, "{p2}");
        let e5 = run_rom_capacity_study(&[
            "--backend".into(),
            "cpu".into(),
            "--steps".into(),
            "2".into(),
        ])
        .unwrap();
        assert!(e5.contains("f:ngram+token-up"), "{e5}");
        // All three are labelled as toy synthetic smoke tests and score a held-out dev stream.
        for report in [&moe, &pk, &e5] {
            assert!(
                report
                    .lines()
                    .next()
                    .unwrap()
                    .contains("toy synthetic study"),
                "{report}"
            );
            assert!(report.contains(TOY_STUDY_NOTE), "{report}");
            assert!(
                report.contains("train_int_bpb=") && report.contains("dev_int_bpb="),
                "{report}"
            );
            assert!(report.contains("uniform_bpb=4.5850"), "{report}");
        }
    }

    #[test]
    fn toy_study_dev_streams_are_disjoint_from_their_training_streams() {
        for (train_seed, dev_seed) in [(1310u64, 1312u64), (1330, 1332), (1320, 1322)] {
            let streams = toy_streams(train_seed, dev_seed, 6, 24).unwrap();
            assert_ne!(streams.train_eval, streams.dev_eval);
        }
        // `Rng64` sets the low seed bit, so an odd neighbour is the same stream and is refused.
        let err = toy_streams(1310, 1311, 6, 24).err().unwrap();
        assert!(err.contains("also appears in the training stream"), "{err}");
    }

    #[test]
    fn export_manifest_records_the_run_and_hashes_the_sequences_used() {
        let cfg = RecurrentConfig::tiny_default();
        let params = init_params_host(&cfg, 7);
        let dir = std::env::temp_dir().join(format!("t4s-rec-export-{}", std::process::id()));
        let export = |tag: &str, seqs: &[Vec<usize>], updates: u64| {
            export_recurrent_package(
                &cfg,
                &params,
                &dir.join(tag),
                "recurrent-synthetic-fixture",
                &RecurrentExportRun {
                    train_seqs: seqs,
                    updates,
                    backend: "cpu",
                    seed: 7,
                },
            )
            .unwrap()
            .manifest
        };
        let seqs_a = vec![vec![1usize, 2, 3], vec![4, 5]];
        let seqs_b = vec![vec![1usize, 2], vec![3, 4, 5]];
        let a = export("a", &seqs_a, 0);
        let b = export("b", &seqs_b, 3);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!((a.updates, a.seed, a.backend.as_str()), (0, 7, "cpu"));
        assert_eq!(b.updates, 3);
        assert_eq!(a.corpus_sha256, sha256_hex(&token_seqs_bytes(&seqs_a)));
        // Same tokens, different sequence boundaries: the length prefixes keep the digests apart.
        assert_ne!(a.corpus_sha256, b.corpus_sha256);
        assert_eq!(
            a.symbol_set_sha256,
            sha256_hex(&token_id_table_bytes(cfg.vocab))
        );
        assert!(
            a.symbol_set_name.starts_with("synthetic-fixture"),
            "{}",
            a.symbol_set_name
        );
        assert!(
            a.corpus_source.starts_with("synthetic-fixture"),
            "{}",
            a.corpus_source
        );
        // No sealed score is claimed; the binding only names the family's held-out file.
        assert_eq!(a.eval_sealed_sha256, None);
        assert_eq!(a.sealed[0].path, RECURRENT_SEALED_PATH);
    }

    #[test]
    fn sealed_binding_digest_matches_the_file_in_the_repository() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(RECURRENT_SEALED_PATH);
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert_eq!(sha256_hex(&bytes), RECURRENT_SEALED_SHA256);
    }
}
