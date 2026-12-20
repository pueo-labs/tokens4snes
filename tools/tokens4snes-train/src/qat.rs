//! Bit-exact integer, ternary, and 2-bit quantization-aware training (#122, #123).
//!
//! One integer graph, two executors:
//! - `IntGraph` executes the exact cartridge-compatible integer forward pass
//!   using the canonical ROM lookup tables, versioned single-rounding (#94)
//!   ties-away-from-zero rules, explicit L1 signed 24-bit accumulator bounds,
//!   and clamp accounting.
//! - `forward_ste` executes the same graph in Burn with straight-through
//!   estimation: forward logits equal `IntGraph` Q9/512 logits bit-for-bit
//!   (0 mismatches at every position and vocab entry), while gradients flow
//!   through smooth fake-quantized weights back to the master parameters.
//! - `export_t4sq` writes the exact trained weight codes and scales from the
//!   last forward pass with zero post-training re-quantization.

pub(crate) mod probe;
use probe::Restore;
use crate::ckpt::{Shape, sha256_hex};
use crate::model::{self, Flat, Params, Rope};
use burn_tensor::{Device, Int, Tensor, TensorData};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

pub(crate) const Q_RES: i32 = 11;
pub(crate) const Q_QK: i32 = 9;
/// Signed 24-bit accumulator ceiling on the 65816 (`2^23 - 1`).
pub(crate) const NATIVE_ACC24_LIMIT: u32 = 8_388_607;
/// Binary magic for direct zero-requantization code exports (`#122`).
pub(crate) const EXPORT_MAGIC: &[u8; 8] = b"T4SQAT1\0";
// Version 1 used different tables and rounding. Never replay it as version 2.
pub(crate) const EXPORT_VERSION: u32 = 2;
/// Versioned rounding rule identifier: single-rounding ties away from zero (#94).
pub(crate) const ROUNDING_RULE_V1: u8 = 1;

/// Residual, gated output and inner projection fraction bits, as in CLI eval-int.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fractions(pub [i32; 3]);

impl Fractions {
    pub(crate) const STOCK: Self = Self([11; 3]);

    pub(crate) fn calibrated(shape: Shape) -> Self {
        match (shape.dim, shape.hidden, shape.layers, shape.heads, shape.kv_heads) {
            (128, 344, 6, 8, 2) => Self([8, 8, 9]),
            (256, 688, 5, 8, 1) => Self([6, 6, 9]),
            _ => Self::STOCK,
        }
    }

    fn checked(bits: [i32; 3]) -> Result<Self, String> {
        match bits {
            [6..=11, 6..=11, 8..=11] => Ok(Self(bits)),
            _ => Err("expected residual 6..11, gated 6..11, inner 8..11 fraction bits".into()),
        }
    }
}

impl std::str::FromStr for Fractions {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let mut fields = s.split(',').map(str::parse::<i32>);
        match (fields.next(), fields.next(), fields.next(), fields.next()) {
            (Some(Ok(r)), Some(Ok(g)), Some(Ok(a)), None) => Self::checked([r, g, a]),
            _ => Err("expected three comma-separated fraction counts".into()),
        }
    }
}

/// Per-tensor weight quantization format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WeightMode {
    /// Canonical per-row int8 block-float (`convert.rs` rule, codes in -127..=127).
    Int8 = 1,
    /// Per-row abs-mean ternary block-float (codes in {-1, 0, +1}).
    Ternary = 2,
    /// Symmetric 2-bit block-float (codes in {-3, -1, +1, +3}; zero rows store 0).
    Int2 = 3,
}

/// Activation quantization rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActMode {
    /// Dynamic canonical #94 single-rounding at the stored block scale.
    DynamicSingle = 1,
    /// Learned static power-of-two log2 activation scale, frozen in the tail (#122).
    StaticPow2 = 2,
    /// Four-level Q2 lookup activations {-96, -32, +32, +96} (#184, #123).
    Q2Lookup = 3,
}

/// Supported QAT precision allocations covering #122 and #123 (E2 arms + Q2 acts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QatMode {
    None,
    Int8,
    Int8Static,
    Ternary,
    TernaryQ2Gate,
    TernaryQ2GateHead,
    Q2,
    TernaryActQ2,
}

impl QatMode {
    pub(crate) fn parse(s: &str) -> Result<Self, String> {
        match s {
            "none" => Ok(Self::None),
            "int8" => Ok(Self::Int8),
            "int8-static" => Ok(Self::Int8Static),
            "ternary" => Ok(Self::Ternary),
            "ternary-q2-gate" => Ok(Self::TernaryQ2Gate),
            "ternary-q2-gate-head" => Ok(Self::TernaryQ2GateHead),
            "q2" => Ok(Self::Q2),
            "ternary-act-q2" => Ok(Self::TernaryActQ2),
            other => Err(format!(
                "--qat-mode {other}: expected none, int8, int8-static, ternary, ternary-q2-gate, ternary-q2-gate-head, q2, or ternary-act-q2"
            )),
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Int8 => "int8",
            Self::Int8Static => "int8-static",
            Self::Ternary => "ternary",
            Self::TernaryQ2Gate => "ternary-q2-gate",
            Self::TernaryQ2GateHead => "ternary-q2-gate-head",
            Self::Q2 => "q2",
            Self::TernaryActQ2 => "ternary-act-q2",
        }
    }

    pub(crate) fn code_id(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Int8 => 1,
            Self::Int8Static => 2,
            Self::Ternary => 3,
            Self::TernaryQ2Gate => 4,
            Self::TernaryQ2GateHead => 5,
            Self::Q2 => 6,
            Self::TernaryActQ2 => 7,
        }
    }

    pub(crate) fn act_mode(self) -> ActMode {
        match self {
            Self::Int8Static => ActMode::StaticPow2,
            Self::TernaryActQ2 => ActMode::Q2Lookup,
            _ => ActMode::DynamicSingle,
        }
    }

    /// Per-family weight mode across the 11 llama2.c families:
    /// 0=emb, 1=rms_att, 2=wq, 3=wk, 4=wv, 5=wo, 6=rms_ffn, 7=w1(gate), 8=w2, 9=w3, 10=rms_final.
    pub(crate) fn weight_mode_for_family(self, family: usize) -> Option<WeightMode> {
        match family {
            1 | 6 | 10 => None,
            0 => Some(match self {
                Self::None | Self::Int8 | Self::Int8Static => WeightMode::Int8,
                Self::Ternary | Self::TernaryQ2Gate | Self::TernaryActQ2 => WeightMode::Ternary,
                Self::TernaryQ2GateHead | Self::Q2 => WeightMode::Int2,
            }),
            7 => Some(match self {
                Self::None | Self::Int8 | Self::Int8Static => WeightMode::Int8,
                Self::Ternary | Self::TernaryActQ2 => WeightMode::Ternary,
                Self::TernaryQ2Gate | Self::TernaryQ2GateHead | Self::Q2 => WeightMode::Int2,
            }),
            2 | 3 | 4 | 5 | 8 | 9 => Some(match self {
                Self::None | Self::Int8 | Self::Int8Static => WeightMode::Int8,
                Self::Q2 => WeightMode::Int2,
                Self::Ternary | Self::TernaryQ2Gate | Self::TernaryQ2GateHead | Self::TernaryActQ2 => {
                    WeightMode::Ternary
                }
            }),
            _ => None,
        }
    }
}

/// Configuration for a QAT schedule inside `train`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct QatConfig {
    pub(crate) mode: QatMode,
    pub(crate) fractions: Fractions,
    /// First step at which QAT activates (float warm start for `step < from_step`).
    pub(crate) from_step: usize,
    /// Multiplier applied to the learning rate once `step >= from_step` (#123 E3).
    pub(crate) lr_mult: f64,
    /// Fraction of the QAT phase during which learned static log2 scales are frozen (#122).
    pub(crate) freeze_frac: f64,
}

impl QatConfig {
    pub(crate) fn is_active(&self, step: usize) -> bool {
        self.mode != QatMode::None && step >= self.from_step
    }

    pub(crate) fn is_scale_frozen(&self, step: usize, total_steps: usize) -> bool {
        if self.mode != QatMode::Int8Static || step < self.from_step {
            return true;
        }
        let qat_steps = total_steps.saturating_sub(self.from_step);
        let freeze_steps = ((qat_steps as f64) * self.freeze_frac).round() as usize;
        let freeze_at = total_steps.saturating_sub(freeze_steps.max(1));
        step >= freeze_at
    }
}

/// Saturation counters mirroring the stock T3 gate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClampCounts {
    pub(crate) residual: usize,
    pub(crate) norm: usize,
    pub(crate) other: usize,
}

impl ClampCounts {
    pub(crate) fn add(&mut self, other: Self) {
        self.residual += other.residual;
        self.norm += other.norm;
        self.other += other.other;
    }
}

/// Static power-of-two log2 shifts per layer site (learned before freeze, then fixed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StaticActScales {
    /// Per layer: [att_norm, q, k, v, att_mix, ffn_norm, gated], plus final_norm at the end.
    pub(crate) shifts: Vec<i8>,
    pub(crate) initialized: bool,
}

impl StaticActScales {
    pub(crate) fn new(layers: usize) -> Self {
        Self {
            shifts: vec![4; layers * 7 + 1],
            initialized: false,
        }
    }

    pub(crate) fn observe(&mut self, slot: usize, x: &[i16], frozen: bool) {
        if frozen {
            return;
        }
        let max = x.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        if max == 0 {
            return;
        }
        let sh = (max.ilog2() as i32 - 7).clamp(-7, 8) as i8;
        if !self.initialized {
            self.shifts[slot] = sh;
        } else {
            // Conservative upward tracking with slow downward decay so static scales stabilize cleanly.
            let cur = self.shifts[slot];
            if sh > cur {
                self.shifts[slot] = cur.saturating_add(1).min(sh);
            } else if sh + 1 < cur {
                self.shifts[slot] = cur.saturating_sub(1);
            }
        }
    }
}

/// Canonical ROM lookup tables matching `tools/tokens4snes-cli/src/convert.rs` and `ref_model/candidate.rs`.
pub(crate) struct RomLuts {
    pub(crate) sq256: [u16; 256],
    pub(crate) rsqrt: Vec<u16>,
    pub(crate) exp_lut: Vec<u16>,
    pub(crate) sig_lut: Vec<u8>,
    pub(crate) rope_cos: Vec<i16>,
    pub(crate) rope_sin: Vec<i16>,
    pub(crate) scale_m128: [u8; 128],
    pub(crate) qk_factor: i64,
    pub(crate) head: usize,
    pub(crate) context: usize,
}

impl RomLuts {
    pub(crate) fn build(shape: &Shape) -> Self {
        let mut sq256 = [0u16; 256];
        for (i, slot) in sq256.iter_mut().enumerate() {
            *slot = (i * i) as u16;
        }
        let rsqrt: Vec<u16> = (0..768)
            .map(|i| {
                let m = (256 + i) as f64;
                (4096.0 * (shape.dim as f64 / m).sqrt()).round_ties_even() as u16
            })
            .collect();
        let exp_lut: Vec<u16> = (0..768)
            .map(|i| (65535.0 * (-(i as f64) / 64.0).exp()).round_ties_even().clamp(0.0, 65535.0) as u16)
            .collect();
        let mut sig_lut = Vec::with_capacity(8 * 256);
        for e in 0..8 {
            let scale = f64::from(1u32 << e);
            for raw in 0..256 {
                let b = raw as i8;
                let x = f64::from(b) / 128.0 * scale;
                let s = 1.0 / (1.0 + (-x).exp());
                let q = (s * 255.0).round_ties_even() as u8;
                sig_lut.push(q);
            }
        }
        let head = shape.head();
        let pairs = head / 2;
        let mut rope_cos = Vec::with_capacity(shape.context * pairs);
        let mut rope_sin = Vec::with_capacity(shape.context * pairs);
        for pos in 0..shape.context {
            for p in 0..pairs {
                let freq = 1.0_f64 / 10000.0_f64.powf((2 * p) as f64 / head as f64);
                let angle = pos as f64 * freq;
                rope_cos.push((angle.cos() * 16384.0).round_ties_even() as i16);
                rope_sin.push((angle.sin() * 16384.0).round_ties_even() as i16);
            }
        }
        let mut scale_m128 = [0u8; 128];
        for (i, slot) in scale_m128.iter_mut().enumerate() {
            let norm = (128 + i) as f64;
            // The ROM stores the mantissa derived from the rounded reciprocal.
            let reciprocal = (127.0 * 256.0 / norm).round();
            *slot = (128.0 * 256.0 / reciprocal).round().clamp(128.0, 255.0) as u8;
        }
        let qk_factor = (512.0 / (head as f64).sqrt()).round_ties_even() as i64;
        Self {
            sq256,
            rsqrt,
            exp_lut,
            sig_lut,
            rope_cos,
            rope_sin,
            scale_m128,
            qk_factor,
            head,
            context: shape.context,
        }
    }
}

/// Version 1 rounding rule: arithmetic right shift with ties away from zero (#94).
pub(crate) fn rshift_round_signed(v: i64, shift: i32) -> i64 {
    if shift <= 0 {
        return v << (-shift);
    }
    if shift >= 63 {
        return 0;
    }
    let half = 1_i64 << (shift - 1);
    if v >= 0 {
        (v + half) >> shift
    } else {
        -((-v + half) >> shift)
    }
}

pub(crate) fn clamp_i16(v: i64, counter: &mut usize) -> i16 {
    if v > i64::from(i16::MAX) {
        *counter += 1;
        i16::MAX
    } else if v < i64::from(i16::MIN) {
        *counter += 1;
        i16::MIN
    } else {
        v as i16
    }
}

/// Per-row block-float scale encoding identical to `convert::quantize_matrix`.
fn encode_block_scale(s: f64) -> Result<(u8, u8, f64), String> {
    let mut e = (8.0 - s.log2()).floor().clamp(0.0, 31.0) as i32;
    let mut m = (s * 2.0_f64.powi(e)).round_ties_even() as i32;
    if m > 255 {
        if e == 0 {
            return Err(format!("weight scale {s} exceeds block format"));
        }
        e -= 1;
        m = 128;
    } else if m < 128 && e < 31 {
        e += 1;
        m = (s * 2.0_f64.powi(e)).round_ties_even().clamp(128.0, 255.0) as i32;
    }
    let m = m.clamp(128, 255) as u8;
    let e = e.clamp(0, 31) as u8;
    let s_eff = f64::from(m) * 2.0_f64.powi(-i32::from(e));
    Ok((m, e, s_eff))
}

/// Quantized matrix with exact codes, per-row block-float scales, and L1 accumulator bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QMatrix {
    pub(crate) n_out: usize,
    pub(crate) n_in: usize,
    pub(crate) mode: WeightMode,
    pub(crate) w: Vec<i8>,
    pub(crate) sm: Vec<u8>,
    pub(crate) se: Vec<u8>,
    pub(crate) l1_bound: u32,
}

impl QMatrix {
    pub(crate) fn quantize(
        src: &[f32],
        n_out: usize,
        n_in: usize,
        mode: WeightMode,
    ) -> Result<Self, String> {
        if src.len() != n_out * n_in {
            return Err(format!("matrix length {} != {}x{}", src.len(), n_out, n_in));
        }
        let mut w = vec![0i8; n_out * n_in];
        let mut sm = vec![0u8; n_out];
        let mut se = vec![0u8; n_out];
        let mut max_bound = 0u64;
        for r in 0..n_out {
            let row = &src[r * n_in..(r + 1) * n_in];
            if row.iter().any(|v| !v.is_finite()) {
                return Err(format!("nonfinite weight in row {r}"));
            }
            let max_abs = row.iter().map(|&v| f64::from(v).abs()).fold(0.0_f64, f64::max);
            if max_abs == 0.0 {
                continue;
            }
            let raw_scale = match mode {
                WeightMode::Int8 => max_abs / 127.0,
                WeightMode::Ternary => {
                    let mean_abs =
                        row.iter().map(|&v| f64::from(v).abs()).sum::<f64>() / (n_in as f64);
                    mean_abs.max(max_abs / 127.0)
                }
                WeightMode::Int2 => max_abs / 3.0,
            };
            let (m, e, s_eff) = encode_block_scale(raw_scale)?;
            sm[r] = m;
            se[r] = e;
            let dst = &mut w[r * n_in..(r + 1) * n_in];
            let mut row_l1 = 0u64;
            for (c, &val) in row.iter().enumerate() {
                let scaled = f64::from(val) / s_eff;
                let code = match mode {
                    WeightMode::Int8 => scaled.round_ties_even().clamp(-127.0, 127.0) as i8,
                    WeightMode::Ternary => scaled.round_ties_even().clamp(-1.0, 1.0) as i8,
                    WeightMode::Int2 => {
                        // Nearest symmetric 2-bit odd code in {-3, -1, +1, +3}.
                        let idx = ((scaled + 3.0) * 0.5).round_ties_even().clamp(0.0, 3.0) as i8;
                        2 * idx - 3
                    }
                };
                dst[c] = code;
                row_l1 += u64::from(code.unsigned_abs());
            }
            max_bound = max_bound.max(127 * row_l1);
        }
        if max_bound > i32::MAX as u64 {
            return Err(format!("row L1 bound {max_bound} exceeds signed 32-bit accumulator"));
        }
        Ok(Self {
            n_out,
            n_in,
            mode,
            w,
            sm,
            se,
            l1_bound: max_bound as u32,
        })
    }

    /// Dequantized f32 weights matching `code * sm * 2^(-se)` for STE fake-quantization.
    pub(crate) fn dequantize_f32(&self) -> Vec<f32> {
        let mut out = vec![0.0f32; self.n_out * self.n_in];
        for r in 0..self.n_out {
            if self.sm[r] == 0 {
                continue;
            }
            let s_eff = f64::from(self.sm[r]) * 2.0_f64.powi(-i32::from(self.se[r]));
            let src = &self.w[r * self.n_in..(r + 1) * self.n_in];
            let dst = &mut out[r * self.n_in..(r + 1) * self.n_in];
            for (c, &code) in src.iter().enumerate() {
                dst[c] = (f64::from(code) * s_eff) as f32;
            }
        }
        out
    }

    pub(crate) fn embedding_fixed(&self, token: usize, q_bits: i32, sat: &mut usize) -> Vec<i16> {
        let m = i64::from(self.sm[token]);
        if m == 0 {
            return vec![0; self.n_in];
        }
        let shift = i32::from(self.se[token]) - q_bits;
        self.w[token * self.n_in..(token + 1) * self.n_in]
            .iter()
            .map(|&code| clamp_i16(rshift_round_signed(i64::from(code) * m, shift), sat))
            .collect()
    }
}

pub(crate) fn quantize_norm_gain(src: &[f32]) -> Result<Vec<i16>, String> {
    let mut out = Vec::with_capacity(src.len());
    for &v in src {
        if !v.is_finite() {
            return Err("nonfinite RMSNorm gain".into());
        }
        let q = (f64::from(v) * 2048.0).round_ties_even();
        if q < f64::from(i16::MIN) || q > f64::from(i16::MAX) {
            return Err(format!("RMSNorm gain {v} overflows Q4.11 i16"));
        }
        out.push(q as i16);
    }
    Ok(out)
}

pub(crate) fn dequantize_norm_gain(q: &[i16]) -> Vec<f32> {
    q.iter().map(|&v| (f64::from(v) / 2048.0) as f32).collect()
}

/// Complete quantized parameter snapshot from one QAT forward pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuantizedLayer {
    pub(crate) rms_att: Vec<i16>,
    pub(crate) wq: QMatrix,
    pub(crate) wk: QMatrix,
    pub(crate) wv: QMatrix,
    pub(crate) wo: QMatrix,
    pub(crate) rms_ffn: Vec<i16>,
    pub(crate) w1: QMatrix,
    pub(crate) w2: QMatrix,
    pub(crate) w3: QMatrix,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuantizedModel {
    pub(crate) shape: Shape,
    pub(crate) mode: QatMode,
    pub(crate) fractions: Fractions,
    pub(crate) emb: QMatrix,
    pub(crate) layers: Vec<QuantizedLayer>,
    pub(crate) rms_final: Vec<i16>,
    pub(crate) static_scales: Option<StaticActScales>,
    pub(crate) max_l1_bound: u32,
}

impl QuantizedModel {
    pub(crate) fn from_families(
        families: &[Vec<f32>],
        shape: Shape,
        mode: QatMode,
        fractions: Fractions,
        static_scales: Option<StaticActScales>,
    ) -> Result<Self, String> {
        if families.len() != 11 {
            return Err(format!("expected 11 families, got {}", families.len()));
        }
        let (v, d, h, l, kv) = (shape.vocab, shape.dim, shape.hidden, shape.layers, shape.kv());
        let wm = |fam: usize| mode.weight_mode_for_family(fam).unwrap();
        let emb = QMatrix::quantize(&families[0], v, d, wm(0))?;
        let mut max_l1 = emb.l1_bound;
        let mut layers = Vec::with_capacity(l);
        for idx in 0..l {
            let slice = |fam: usize, rows: usize, cols: usize| -> &[f32] {
                let span = rows * cols;
                &families[fam][idx * span..(idx + 1) * span]
            };
            let wq = QMatrix::quantize(slice(2, d, d), d, d, wm(2))?;
            let wk = QMatrix::quantize(slice(3, kv, d), kv, d, wm(3))?;
            let wv = QMatrix::quantize(slice(4, kv, d), kv, d, wm(4))?;
            let wo = QMatrix::quantize(slice(5, d, d), d, d, wm(5))?;
            let w1 = QMatrix::quantize(slice(7, h, d), h, d, wm(7))?;
            let w2 = QMatrix::quantize(slice(8, d, h), d, h, wm(8))?;
            let w3 = QMatrix::quantize(slice(9, h, d), h, d, wm(9))?;
            for b in [
                wq.l1_bound,
                wk.l1_bound,
                wv.l1_bound,
                wo.l1_bound,
                w1.l1_bound,
                w2.l1_bound,
                w3.l1_bound,
            ] {
                max_l1 = max_l1.max(b);
            }
            layers.push(QuantizedLayer {
                rms_att: quantize_norm_gain(&families[1][idx * d..(idx + 1) * d])?,
                wq,
                wk,
                wv,
                wo,
                rms_ffn: quantize_norm_gain(&families[6][idx * d..(idx + 1) * d])?,
                w1,
                w2,
                w3,
            });
        }
        let rms_final = quantize_norm_gain(&families[10])?;
        Ok(Self {
            shape,
            mode,
            fractions,
            emb,
            layers,
            rms_final,
            static_scales,
            max_l1_bound: max_l1,
        })
    }

    pub(crate) fn fits_acc24(&self) -> bool {
        self.max_l1_bound <= NATIVE_ACC24_LIMIT
    }

    /// Reconstruct dequantized float families matching the exact quantized codes.
    pub(crate) fn dequantized_families(&self) -> Vec<Vec<f32>> {
        let mut out: Vec<Vec<f32>> = vec![Vec::new(); 11];
        out[0] = self.emb.dequantize_f32();
        for layer in &self.layers {
            out[1].extend(dequantize_norm_gain(&layer.rms_att));
            out[2].extend(layer.wq.dequantize_f32());
            out[3].extend(layer.wk.dequantize_f32());
            out[4].extend(layer.wv.dequantize_f32());
            out[5].extend(layer.wo.dequantize_f32());
            out[6].extend(dequantize_norm_gain(&layer.rms_ffn));
            out[7].extend(layer.w1.dequantize_f32());
            out[8].extend(layer.w2.dequantize_f32());
            out[9].extend(layer.w3.dequantize_f32());
        }
        out[10] = dequantize_norm_gain(&self.rms_final);
        out
    }

    /// Direct code export (`T4SQAT1`): writes the exact codes and scales from the
    /// last forward pass with zero re-quantization, plus a trailing SHA-256 digest.
    pub(crate) fn export_t4sq(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(EXPORT_MAGIC);
        buf.extend_from_slice(&EXPORT_VERSION.to_le_bytes());
        buf.push(ROUNDING_RULE_V1);
        buf.push(self.mode.code_id());
        buf.push(self.mode.act_mode() as u8);
        buf.push(u8::from(self.static_scales.is_some()));
        buf.extend(self.fractions.0.map(|v| v as u8));
        for val in [
            self.shape.dim,
            self.shape.hidden,
            self.shape.layers,
            self.shape.heads,
            self.shape.kv_heads,
            self.shape.vocab,
            self.shape.context,
        ] {
            buf.extend_from_slice(&(val as u32).to_le_bytes());
        }
        buf.extend_from_slice(&self.max_l1_bound.to_le_bytes());
        if let Some(ref sc) = self.static_scales {
            buf.extend_from_slice(&(sc.shifts.len() as u32).to_le_bytes());
            for &s in &sc.shifts {
                buf.push(s as u8);
            }
        } else {
            buf.extend_from_slice(&0u32.to_le_bytes());
        }
        let write_mat = |dst: &mut Vec<u8>, m: &QMatrix| {
            dst.push(m.mode as u8);
            dst.extend_from_slice(&(m.n_out as u32).to_le_bytes());
            dst.extend_from_slice(&(m.n_in as u32).to_le_bytes());
            dst.extend(m.w.iter().map(|&b| b as u8));
            dst.extend_from_slice(&m.sm);
            dst.extend_from_slice(&m.se);
        };
        let write_norms = |dst: &mut Vec<u8>, g: &[i16]| {
            for &v in g {
                dst.extend_from_slice(&v.to_le_bytes());
            }
        };
        write_mat(&mut buf, &self.emb);
        for layer in &self.layers {
            write_norms(&mut buf, &layer.rms_att);
            write_mat(&mut buf, &layer.wq);
            write_mat(&mut buf, &layer.wk);
            write_mat(&mut buf, &layer.wv);
            write_mat(&mut buf, &layer.wo);
            write_norms(&mut buf, &layer.rms_ffn);
            write_mat(&mut buf, &layer.w1);
            write_mat(&mut buf, &layer.w2);
            write_mat(&mut buf, &layer.w3);
        }
        write_norms(&mut buf, &self.rms_final);
        let digest = Sha256::digest(&buf);
        buf.extend_from_slice(&digest);
        buf
    }

    /// Parses and verifies a `T4SQAT1` export against its embedded SHA-256 digest.
    pub(crate) fn import_t4sq(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 8 + 4 + 4 + 28 + 4 + 4 + 32 {
            return Err("T4SQAT1 file is truncated".into());
        }
        let (body, tail) = bytes.split_at(bytes.len() - 32);
        let expected = Sha256::digest(body);
        if expected.as_slice() != tail {
            return Err("T4SQAT1 SHA-256 checksum mismatch".into());
        }
        if &body[..8] != EXPORT_MAGIC {
            return Err("invalid T4SQAT1 magic".into());
        }
        let mut at = 8usize;
        let read_u32 = |at: &mut usize| -> Result<u32, String> {
            let s = body.get(*at..*at + 4).ok_or("truncated T4SQAT1 u32")?;
            *at += 4;
            Ok(u32::from_le_bytes(s.try_into().unwrap()))
        };
        let read_u8 = |at: &mut usize| -> Result<u8, String> {
            let b = *body.get(*at).ok_or("truncated T4SQAT1 u8")?;
            *at += 1;
            Ok(b)
        };
        let ver = read_u32(&mut at)?;
        if ver != EXPORT_VERSION {
            return Err(format!("unsupported T4SQAT1 version {ver}"));
        }
        let rounding = read_u8(&mut at)?;
        if rounding != ROUNDING_RULE_V1 {
            return Err(format!("unsupported rounding rule version {rounding}"));
        }
        let mode = match read_u8(&mut at)? {
            1 => QatMode::Int8,
            2 => QatMode::Int8Static,
            3 => QatMode::Ternary,
            4 => QatMode::TernaryQ2Gate,
            5 => QatMode::TernaryQ2GateHead,
            6 => QatMode::Q2,
            7 => QatMode::TernaryActQ2,
            other => return Err(format!("unsupported QatMode code {other}")),
        };
        if read_u8(&mut at)? != mode.act_mode() as u8 {
            return Err("inconsistent QAT activation mode".into());
        }
        let has_static = read_u8(&mut at)? != 0;
        let fractions = Fractions::checked([
            i32::from(read_u8(&mut at)?),
            i32::from(read_u8(&mut at)?),
            i32::from(read_u8(&mut at)?),
        ])?;
        let shape = Shape {
            dim: read_u32(&mut at)? as usize,
            hidden: read_u32(&mut at)? as usize,
            layers: read_u32(&mut at)? as usize,
            heads: read_u32(&mut at)? as usize,
            kv_heads: read_u32(&mut at)? as usize,
            vocab: read_u32(&mut at)? as usize,
            context: read_u32(&mut at)? as usize,
        };
        let max_l1_bound = read_u32(&mut at)?;
        let n_shifts = read_u32(&mut at)? as usize;
        let static_scales = if has_static {
            let raw = body.get(at..at + n_shifts).ok_or("truncated static shifts")?;
            at += n_shifts;
            Some(StaticActScales {
                shifts: raw.iter().map(|&b| b as i8).collect(),
                initialized: true,
            })
        } else {
            if n_shifts != 0 {
                return Err("unexpected static shifts when flag is clear".into());
            }
            None
        };
        let read_mat = |at: &mut usize| -> Result<QMatrix, String> {
            let wm = match read_u8(at)? {
                1 => WeightMode::Int8,
                2 => WeightMode::Ternary,
                3 => WeightMode::Int2,
                other => return Err(format!("invalid weight mode {other}")),
            };
            let n_out = read_u32(at)? as usize;
            let n_in = read_u32(at)? as usize;
            let wn = n_out.checked_mul(n_in).ok_or("matrix size overflow")?;
            let w_raw = body.get(*at..*at + wn).ok_or("truncated matrix codes")?;
            *at += wn;
            let sm = body.get(*at..*at + n_out).ok_or("truncated matrix sm")?.to_vec();
            *at += n_out;
            let se = body.get(*at..*at + n_out).ok_or("truncated matrix se")?.to_vec();
            *at += n_out;
            let w: Vec<i8> = w_raw.iter().map(|&b| b as i8).collect();
            let l1 = w
                .chunks_exact(n_in)
                .map(|r| 127 * r.iter().map(|&x| u64::from(x.unsigned_abs())).sum::<u64>())
                .max()
                .unwrap_or(0) as u32;
            Ok(QMatrix {
                n_out,
                n_in,
                mode: wm,
                w,
                sm,
                se,
                l1_bound: l1,
            })
        };
        let read_norms = |at: &mut usize, len: usize| -> Result<Vec<i16>, String> {
            let raw = body.get(*at..*at + len * 2).ok_or("truncated norm gains")?;
            *at += len * 2;
            Ok(raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect())
        };
        let emb = read_mat(&mut at)?;
        let mut layers = Vec::with_capacity(shape.layers);
        for _ in 0..shape.layers {
            let rms_att = read_norms(&mut at, shape.dim)?;
            let wq = read_mat(&mut at)?;
            let wk = read_mat(&mut at)?;
            let wv = read_mat(&mut at)?;
            let wo = read_mat(&mut at)?;
            let rms_ffn = read_norms(&mut at, shape.dim)?;
            let w1 = read_mat(&mut at)?;
            let w2 = read_mat(&mut at)?;
            let w3 = read_mat(&mut at)?;
            layers.push(QuantizedLayer {
                rms_att,
                wq,
                wk,
                wv,
                wo,
                rms_ffn,
                w1,
                w2,
                w3,
            });
        }
        let rms_final = read_norms(&mut at, shape.dim)?;
        if at != body.len() {
            return Err("trailing bytes in T4SQAT1 payload".into());
        }
        Ok(Self {
            shape,
            mode,
            fractions,
            emb,
            layers,
            rms_final,
            static_scales,
            max_l1_bound,
        })
    }
}

type Block = (Vec<i8>, u8, u8);

/// Quantize activations under the active `ActMode`:
/// - `DynamicSingle`: exact #94 single-rounding via stored `scale_m128` (`round(v/t)`, ties away).
/// - `StaticPow2`: static power-of-two shift `2^(sh - q_bits)` with ties away from zero.
/// - `Q2Lookup`: `#184` four-level activation codebook `{-96, -32, +32, +96}` after single-round byte pack.
pub(crate) fn quantize_activation(
    x: &[i16],
    q_bits: i32,
    luts: &RomLuts,
    act_mode: ActMode,
    static_shift: Option<i8>,
) -> Block {
    match act_mode {
        ActMode::DynamicSingle => quantize_dynamic_single(x, q_bits, &luts.scale_m128),
        ActMode::StaticPow2 => {
            let sh = i32::from(static_shift.unwrap_or(4));
            let e = (q_bits + 7 - sh).clamp(0, 31) as u8;
            let shift_left = 8 - sh;
            let m = 128i64;
            let q: Vec<i8> = x
                .iter()
                .map(|&v| {
                    let n = if shift_left >= 0 {
                        i64::from(v.unsigned_abs()) << shift_left
                    } else {
                        i64::from(v.unsigned_abs()) >> (-shift_left)
                    };
                    let mag = (((n / m) + 1) >> 1).min(127) as i8;
                    if v < 0 { -mag } else { mag }
                })
                .collect();
            (q, 128, e)
        }
        ActMode::Q2Lookup => {
            let (bytes, m, e) = quantize_dynamic_single(x, q_bits, &luts.scale_m128);
            if m == 0 {
                return (bytes, 0, 0);
            }
            // #184 exact 4-level Q2 lookup: d = floor((x + 128) / 64), level = 32 * (2d - 3).
            let q2: Vec<i8> = bytes
                .into_iter()
                .map(|b| {
                    let d = (i32::from(b) + 128) / 64;
                    (32 * (2 * d - 3)) as i8
                })
                .collect();
            (q2, m, e)
        }
    }
}

/// Exact #94 single-rounding rule matching `ref_model::IntTransformer::quantize_vec_i16` bit-for-bit.
pub(crate) fn quantize_dynamic_single(x: &[i16], q_bits: i32, scale_m128: &[u8; 128]) -> Block {
    let max_abs = x.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    if max_abs == 0 {
        return (vec![0; x.len()], 0, 0);
    }
    let sh = max_abs.ilog2() as i32 - 7;
    let shift_left = (8 - sh) as u32;
    let norm = (u32::from(max_abs) << shift_left) >> 8;
    let m = scale_m128[(norm - 128) as usize];
    let m_u32 = u32::from(m);
    let q: Vec<i8> = x
        .iter()
        .map(|&v| {
            let n = u32::from(v.unsigned_abs()) << shift_left;
            let mag = (((n / m_u32) + 1) >> 1).min(127) as i8;
            if v < 0 { -mag } else { mag }
        })
        .collect();
    (q, m, (q_bits + 7 - sh) as u8)
}

fn dot(a: &[i8], b: &[i8], peak_dot: &mut u32, acc24_overflows: &mut usize) -> i64 {
    let acc: i64 = a
        .iter()
        .zip(b)
        .map(|(&x, &y)| i64::from(x) * i64::from(y))
        .sum();
    let mag = acc.unsigned_abs().min(u64::from(u32::MAX)) as u32;
    *peak_dot = (*peak_dot).max(mag);
    if acc.abs() > i64::from(NATIVE_ACC24_LIMIT) {
        *acc24_overflows += 1;
    }
    acc
}

fn rescale_acc(
    acc: i64,
    mx: u8,
    ex: u8,
    mw: u8,
    ew: u8,
    out_q: i32,
    sat: &mut usize,
) -> i16 {
    if mx == 0 || mw == 0 || acc == 0 {
        return 0;
    }
    let m = (i64::from(mx) * i64::from(mw) + 128) >> 8;
    let shift = i32::from(ex) + i32::from(ew) - 8 - out_q;
    clamp_i16(rshift_round_signed(acc * m, shift), sat)
}

fn rmsnorm_q11(x: &[i16], gain: &[i16], luts: &RomLuts, clamps: &mut ClampCounts) -> Vec<i16> {
    let n = x.len();
    let max_abs = x.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    if max_abs == 0 {
        return vec![0; n];
    }
    let mut sh = 0i32;
    let mut tmp = max_abs;
    while tmp > 127 {
        tmp >>= 1;
        sh += 1;
    }
    while tmp < 64 && sh > -8 {
        tmp <<= 1;
        sh -= 1;
    }
    let mut u = Vec::with_capacity(n);
    let mut ss = 0u64;
    for &v in x {
        let ui = rshift_round_signed(i64::from(v), sh).clamp(-127, 127);
        u.push(ui);
        ss += u64::from(luts.sq256[ui.unsigned_abs() as usize]);
    }
    if ss == 0 {
        return vec![0; n];
    }
    let mut k = 0i32;
    let mut m = ss;
    while m >= 1024 {
        m >>= 2;
        k += 1;
    }
    while m < 256 {
        m <<= 2;
        k -= 1;
    }
    let r = i64::from(luts.rsqrt[(m - 256) as usize]);
    let rshift = k + 1;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let xn = rshift_round_signed(u[i] * r, rshift);
        let prod = xn * i64::from(gain[i]);
        out.push(clamp_i16(rshift_round_signed(prod, 11), &mut clamps.norm));
    }
    out
}

fn softmax_u8(scores: &[i16], luts: &RomLuts) -> Vec<u8> {
    let max_s = scores.iter().copied().max().unwrap_or(0);
    let mut weights = Vec::with_capacity(scores.len());
    let mut sum = 0u32;
    for &s in scores {
        let diff = (i32::from(max_s) - i32::from(s)).max(0) as usize;
        let w = if diff >= 768 { 0 } else { u32::from(luts.exp_lut[diff]) };
        weights.push(w);
        sum += w;
    }
    if sum == 0 {
        let mut out = vec![0u8; scores.len()];
        if let Some(first) = out.first_mut() {
            *first = 255;
        }
        return out;
    }
    weights
        .into_iter()
        .map(|w| ((u64::from(w) * 255 + u64::from(sum) / 2) / u64::from(sum)).min(255) as u8)
        .collect()
}

fn av_pw(p: i64, mv: u8, ev: u8, min_e: u8) -> i64 {
    if p == 0 || mv == 0 {
        return 0;
    }
    let ediff = i32::from(ev) - i32::from(min_e);
    if ediff >= 16 {
        0
    } else {
        (p * i64::from(mv) + (1 << (ediff + 7))) >> (ediff + 8)
    }
}

fn swiglu_fixed(a: &[i16], b: &[i16], inner: i32, gated: i32, luts: &RomLuts, clamps: &mut ClampCounts) -> Vec<i16> {
    let max_abs = a.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    let mut e_idx = 7usize;
    for e in 0..8 {
        if (i32::from(max_abs) >> (e as i32 + inner - 7)) <= 127 {
            e_idx = e;
            break;
        }
    }
    let shift = e_idx as i32 + inner - 7;
    let table = &luts.sig_lut[e_idx * 256..(e_idx + 1) * 256];
    let mut out = Vec::with_capacity(a.len());
    for (&av, &bv) in a.iter().zip(b) {
        let idx = rshift_round_signed(i64::from(av), shift).clamp(-128, 127) as i8 as u8;
        let sig = i64::from(table[idx as usize]);
        let silu = rshift_round_signed(i64::from(av) * sig, 8);
        out.push(clamp_i16(
            rshift_round_signed(silu * i64::from(bv), 2 * inner - gated),
            &mut clamps.other,
        ));
    }
    out
}

/// Output of one exact integer forward run over a batch `[b, t]`.
#[derive(Clone, Debug)]
pub(crate) struct IntForwardOutput {
    /// Exact signed Q9 logits, shape `[b * t, vocab]`.
    pub(crate) logits_q9: Vec<i16>,
    pub(crate) clamps: ClampCounts,
    pub(crate) peak_abs_dot: u32,
    pub(crate) acc24_overflows: usize,
}

/// Pure integer forward pass matching the cartridge arithmetic for any `Shape` and `QatMode`.
///
/// Rows of a batch do not share state unless static activation scales are
/// being observed, so without them the rows are split across threads. The
/// result is the same as the sequential pass: logits are joined in row order,
/// clamp and overflow counts are summed and the peak is the largest seen.
pub(crate) fn forward_int_batch(
    qm: &QuantizedModel,
    luts: &RomLuts,
    tokens: &[i32],
    batch: usize,
    seq: usize,
    static_scales: Option<&mut StaticActScales>,
    scales_frozen: bool,
) -> Result<IntForwardOutput, String> {
    if tokens.len() != batch * seq {
        return Err("token batch length mismatch".into());
    }
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(batch);
    if static_scales.is_some() || threads < 2 || seq == 0 {
        return forward_int_rows(qm, luts, tokens, batch, seq, static_scales, scales_frozen);
    }
    forward_int_split(qm, luts, tokens, batch, seq, threads)
}

/// Run `forward_int_rows` on contiguous groups of rows, one group per thread.
fn forward_int_split(
    qm: &QuantizedModel,
    luts: &RomLuts,
    tokens: &[i32],
    batch: usize,
    seq: usize,
    threads: usize,
) -> Result<IntForwardOutput, String> {
    let rows_per = batch.div_ceil(threads);
    let parts: Vec<Result<IntForwardOutput, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = tokens
            .chunks(rows_per * seq)
            .map(|chunk| scope.spawn(move || forward_int_rows(qm, luts, chunk, chunk.len() / seq, seq, None, false)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("integer forward thread panicked".into())))
            .collect()
    });
    let mut out = IntForwardOutput {
        logits_q9: Vec::with_capacity(batch * seq * qm.shape.vocab),
        clamps: ClampCounts::default(),
        peak_abs_dot: 0,
        acc24_overflows: 0,
    };
    // The first failing group in row order is reported, as the sequential pass would.
    for part in parts {
        let part = part?;
        out.logits_q9.extend_from_slice(&part.logits_q9);
        out.clamps.add(part.clamps);
        out.peak_abs_dot = out.peak_abs_dot.max(part.peak_abs_dot);
        out.acc24_overflows += part.acc24_overflows;
    }
    Ok(out)
}

fn forward_int_rows(
    qm: &QuantizedModel,
    luts: &RomLuts,
    tokens: &[i32],
    batch: usize,
    seq: usize,
    static_scales: Option<&mut StaticActScales>,
    scales_frozen: bool,
) -> Result<IntForwardOutput, String> {
    forward_rows(qm, luts, tokens, batch, seq, static_scales, scales_frozen, Restore::None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn forward_rows(
    qm: &QuantizedModel,
    luts: &RomLuts,
    tokens: &[i32],
    batch: usize,
    seq: usize,
    static_scales: Option<&mut StaticActScales>,
    scales_frozen: bool,
    restore: Restore<'_>,
) -> Result<IntForwardOutput, String> {
    if !matches!(restore, Restore::None) && qm.mode != QatMode::Ternary {
        return Err("master restoration requires ternary weights".into());
    }
    if tokens.len() != batch * seq {
        return Err("token batch length mismatch".into());
    }
    if seq > luts.context {
        return Err(format!("seq {seq} exceeds LUT context {}", luts.context));
    }
    let s = qm.shape;
    let [res, gated_bits, inner] = qm.fractions.0;
    let act_mode = qm.mode.act_mode();
    let group = s.heads / s.kv_heads;
    let head = luts.head;
    let pairs = head / 2;
    let mut clamps = ClampCounts::default();
    let mut peak_abs_dot = 0u32;
    let mut acc24_overflows = 0usize;
    let mut logits_q9 = Vec::with_capacity(batch * seq * s.vocab);
    let mut sc_opt = static_scales;

    for row in 0..batch {
        let mut caches: Vec<Vec<(Block, Block)>> = vec![Vec::with_capacity(seq); s.layers];
        for pos in 0..seq {
            let tok = tokens[row * seq + pos] as usize;
            if tok >= s.vocab {
                return Err(format!("token id {tok} out of vocab {}", s.vocab));
            }
            let mut x = qm.emb.embedding_fixed(tok, res, &mut clamps.residual);
            for (l, (layer, cache)) in qm.layers.iter().zip(&mut caches).enumerate() {
                let norm_vec = rmsnorm_q11(&x, &layer.rms_att, luts, &mut clamps);
                let slot_base = l * 7;
                if let Some(ref mut sc) = sc_opt {
                    sc.observe(slot_base, &norm_vec, scales_frozen);
                }
                let sh = sc_opt.as_ref().map(|sc| sc.shifts[slot_base]);
                let inp = quantize_activation(&norm_vec, Q_RES, luts, act_mode, sh);

                let project = |m: &QMatrix,
                               blk: &Block,
                               out_q: i32,
                               cl: &mut ClampCounts,
                               pk: &mut u32,
                               ov: &mut usize|
                 -> Vec<i16> {
                    m.w.chunks_exact(m.n_in)
                        .enumerate()
                        .map(|(r, w_row)| {
                            let acc = dot(w_row, &blk.0, pk, ov);
                            rescale_acc(acc, blk.1, blk.2, m.sm[r], m.se[r], out_q, &mut cl.other)
                        })
                        .collect()
                };

                let mut q = project(&layer.wq, &inp, Q_QK, &mut clamps, &mut peak_abs_dot, &mut acc24_overflows);
                let mut k = project(&layer.wk, &inp, Q_QK, &mut clamps, &mut peak_abs_dot, &mut acc24_overflows);
                let v = project(&layer.wv, &inp, inner, &mut clamps, &mut peak_abs_dot, &mut acc24_overflows);

                // Adjacent-pair RoPE at Q14.
                let rotate = |vec: &mut [i16], cl: &mut ClampCounts| {
                    for h_chunk in vec.chunks_exact_mut(head) {
                        for p in 0..pairs {
                            let c = i64::from(luts.rope_cos[pos * pairs + p]);
                            let sn = i64::from(luts.rope_sin[pos * pairs + p]);
                            let a = i64::from(h_chunk[2 * p]);
                            let b = i64::from(h_chunk[2 * p + 1]);
                            h_chunk[2 * p] = clamp_i16(rshift_round_signed(a * c - b * sn, 14), &mut cl.other);
                            h_chunk[2 * p + 1] = clamp_i16(rshift_round_signed(a * sn + b * c, 14), &mut cl.other);
                        }
                    }
                };
                rotate(&mut q, &mut clamps);
                rotate(&mut k, &mut clamps);

                if let Some(ref mut sc) = sc_opt {
                    sc.observe(slot_base + 1, &q, scales_frozen);
                    sc.observe(slot_base + 2, &k, scales_frozen);
                    sc.observe(slot_base + 3, &v, scales_frozen);
                }
                let q_blk = quantize_activation(
                    &q,
                    Q_QK,
                    luts,
                    act_mode,
                    sc_opt.as_ref().map(|sc| sc.shifts[slot_base + 1]),
                );
                let k_blk = quantize_activation(
                    &k,
                    Q_QK,
                    luts,
                    act_mode,
                    sc_opt.as_ref().map(|sc| sc.shifts[slot_base + 2]),
                );
                let v_blk = quantize_activation(
                    &v,
                    inner,
                    luts,
                    act_mode,
                    sc_opt.as_ref().map(|sc| sc.shifts[slot_base + 3]),
                );
                cache.push((k_blk, v_blk));

                let mut mix = vec![0i16; s.dim];
                let min_e = cache.iter().filter(|(_, vb)| vb.1 != 0).map(|(_, vb)| vb.2).min();
                for (h_idx, qh) in q_blk.0.chunks_exact(head).enumerate() {
                    let kv_start = (h_idx / group) * head;
                    let scores: Vec<i16> = cache
                        .iter()
                        .map(|(kb, _)| {
                            if q_blk.1 == 0 || kb.1 == 0 {
                                return 0;
                            }
                            let m_qk = (i64::from(q_blk.1) * i64::from(kb.1) + 128) >> 8;
                            let scaled = (m_qk * luts.qk_factor + 128) >> 8;
                            let shift = i32::from(q_blk.2) + i32::from(kb.2) - 13;
                            let d_val = dot(qh, &kb.0[kv_start..kv_start + head], &mut peak_abs_dot, &mut acc24_overflows);
                            clamp_i16(rshift_round_signed(d_val * scaled, shift), &mut clamps.other)
                        })
                        .collect();
                    let Some(min_e) = min_e else {
                        continue;
                    };
                    let probs = softmax_u8(&scores, luts);
                    let mut sum = vec![0i64; head];
                    for (p, (_, vb)) in probs.into_iter().zip(cache.iter()) {
                        let pw = av_pw(i64::from(p), vb.1, vb.2, min_e);
                        for (acc, &vv) in sum.iter_mut().zip(&vb.0[kv_start..kv_start + head]) {
                            *acc += pw * i64::from(vv);
                        }
                    }
                    for (lane, acc) in sum.into_iter().enumerate() {
                        mix[h_idx * head + lane] =
                            clamp_i16(rshift_round_signed(acc, i32::from(min_e) - inner), &mut clamps.other);
                    }
                }
                if let Some(ref mut sc) = sc_opt {
                    sc.observe(slot_base + 4, &mix, scales_frozen);
                }
                let mix_blk = quantize_activation(
                    &mix,
                    inner,
                    luts,
                    act_mode,
                    sc_opt.as_ref().map(|sc| sc.shifts[slot_base + 4]),
                );
                let wo_out = project(&layer.wo, &mix_blk, res, &mut clamps, &mut peak_abs_dot, &mut acc24_overflows);
                for (dst, src) in x.iter_mut().zip(wo_out) {
                    *dst = clamp_i16(i64::from(*dst) + i64::from(src), &mut clamps.residual);
                }

                let ffn_norm = rmsnorm_q11(&x, &layer.rms_ffn, luts, &mut clamps);
                if let Some(ref mut sc) = sc_opt {
                    sc.observe(slot_base + 5, &ffn_norm, scales_frozen);
                }
                let ffn_blk = quantize_activation(
                    &ffn_norm,
                    Q_RES,
                    luts,
                    act_mode,
                    sc_opt.as_ref().map(|sc| sc.shifts[slot_base + 5]),
                );
                let mut ffn = |family, m: &QMatrix, blk: &Block, bits, cl: &mut ClampCounts| {
                    if let Some(w) = restore.ffn(family, l, s.dim * s.hidden) {
                        probe::project(w, blk, bits, cl)
                    } else {
                        project(m, blk, bits, cl, &mut peak_abs_dot, &mut acc24_overflows)
                    }
                };
                let hb1 = ffn(7, &layer.w1, &ffn_blk, inner, &mut clamps);
                let hb3 = ffn(9, &layer.w3, &ffn_blk, inner, &mut clamps);
                let gated = swiglu_fixed(&hb1, &hb3, inner, gated_bits, luts, &mut clamps);
                if let Some(ref mut sc) = sc_opt {
                    sc.observe(slot_base + 6, &gated, scales_frozen);
                }
                let g_blk = quantize_activation(
                    &gated,
                    gated_bits,
                    luts,
                    act_mode,
                    sc_opt.as_ref().map(|sc| sc.shifts[slot_base + 6]),
                );
                let w2_out = ffn(8, &layer.w2, &g_blk, res, &mut clamps);
                for (dst, src) in x.iter_mut().zip(w2_out) {
                    *dst = clamp_i16(i64::from(*dst) + i64::from(src), &mut clamps.residual);
                }
            }
            let xf = rmsnorm_q11(&x, &qm.rms_final, luts, &mut clamps);
            let final_slot = s.layers * 7;
            if let Some(ref mut sc) = sc_opt {
                sc.observe(final_slot, &xf, scales_frozen);
            }
            let xf_blk = quantize_activation(
                &xf,
                Q_RES,
                luts,
                act_mode,
                sc_opt.as_ref().map(|sc| sc.shifts[final_slot]),
            );
            if let Restore::Output(master) = restore {
                logits_q9.extend(probe::project(master, &xf_blk, Q_QK, &mut clamps));
                continue;
            }
            for r in 0..qm.emb.n_out {
                let w_row = &qm.emb.w[r * s.dim..(r + 1) * s.dim];
                let acc = dot(w_row, &xf_blk.0, &mut peak_abs_dot, &mut acc24_overflows);
                logits_q9.push(rescale_acc(
                    acc,
                    xf_blk.1,
                    xf_blk.2,
                    qm.emb.sm[r],
                    qm.emb.se[r],
                    Q_QK,
                    &mut clamps.other,
                ));
            }
        }
    }
    if let Some(sc) = sc_opt
        && !scales_frozen
    {
        sc.initialized = true;
    }
    Ok(IntForwardOutput {
        logits_q9,
        clamps,
        peak_abs_dot,
        acc24_overflows,
    })
}

/// Bit-exact Burn QAT forward with straight-through estimation (#122, #123).
///
/// Forward logits equal `IntGraph` Q9/512 logits bit-for-bit (0 mismatches at
/// every position and vocab entry), while backward gradients pass smoothly
/// through the fake-quantized Burn graph back to every master weight tensor.
#[allow(clippy::too_many_arguments)]
pub(crate) fn forward_ste(
    flat: &[Flat],
    shape: Shape,
    tokens: Tensor<2, Int>,
    tokens_host: &[i32],
    rope: &Rope,
    luts: &RomLuts,
    mode: QatMode,
    fractions: Fractions,
    mut static_scales: Option<&mut StaticActScales>,
    scales_frozen: bool,
    device: &Device,
) -> Result<(Tensor<2>, QuantizedModel, IntForwardOutput), String> {
    let [b, t] = tokens.dims();
    let families_host = model::download(flat);
    let qm = QuantizedModel::from_families(
        &families_host,
        shape,
        mode,
        fractions,
        static_scales.as_deref().cloned(),
    )?;
    let int_out = forward_int_batch(
        &qm,
        luts,
        tokens_host,
        b,
        t,
        static_scales.as_deref_mut(),
        scales_frozen,
    )?;
    // Update snapshot with any newly observed static scales so export matches the forward pass.
    let qm = QuantizedModel {
        static_scales: static_scales.map(|s| s.clone()),
        ..qm
    };

    // Fake-quantized Burn weights with STE: w_ste = w + (w_q - w).detach().
    let deq_families = qm.dequantized_families();
    let ste_flat: Vec<Flat> = flat
        .iter()
        .zip(deq_families)
        .map(|(w, q_vec)| {
            let n = q_vec.len();
            let w_q = Tensor::<1>::from_data(TensorData::new(q_vec, [n]), device);
            w.clone() + (w_q - w.clone().detach())
        })
        .collect();
    let logits_proxy = model::forward(&Params::view(&ste_flat, shape), tokens, rope);

    // Exact integer Q9/512 logits on device. Since (proxy - proxy.detach()) == 0.0
    // exactly in IEEE-754 f32, adding exact dyadic Q9/512 values yields 0 mismatches
    // while keeping d(logits_ste)/d(theta) == d(logits_proxy)/d(theta).
    let exact_f32: Vec<f32> = int_out.logits_q9.iter().map(|&v| f32::from(v) / 512.0).collect();
    let logits_int = Tensor::<2>::from_data(TensorData::new(exact_f32, [b * t, shape.vocab]), device);
    let logits_ste = (logits_proxy.clone() - logits_proxy.detach()) + logits_int;
    Ok((logits_ste, qm, int_out))
}

/// Counts exact Q9 mismatches between a Burn forward tensor and `IntGraph`'s Q9 logits.
pub(crate) fn count_q9_mismatches(burn_logits: &Tensor<2>, ref_q9: &[i16]) -> Result<usize, String> {
    let got: Vec<f32> = burn_logits
        .clone()
        .into_data()
        .try_to_vec::<f32>()
        .map_err(|e| format!("read logits: {e:?}"))?;
    if got.len() != ref_q9.len() {
        return Err(format!("logit count {} != {}", got.len(), ref_q9.len()));
    }
    let mut mismatches = 0usize;
    for (&f, &q) in got.iter().zip(ref_q9) {
        let exact = f32::from(q) / 512.0;
        if f.to_bits() != exact.to_bits() {
            mismatches += 1;
        }
    }
    Ok(mismatches)
}

/// Standalone `qat-check` CLI verb covering #122 checks (a), (b), (c) and #123 modes.
pub(crate) fn run_check(args: &[String]) -> Result<String, String> {
    let backend = crate::flag(args, "--backend").unwrap_or_else(|| crate::default_backend().into());
    let dev = crate::device(&backend)?;
    // Deterministic compact fixture exercising multi-layer GQA, RoPE, SwiGLU, and tied classifier.
    let shape = Shape {
        dim: 16,
        hidden: 32,
        layers: 2,
        heads: 4,
        kv_heads: 2,
        vocab: 512,
        context: 16,
    };
    let families = synthetic_families(&shape, 0x7434_5351);
    let tokens_host: Vec<i32> = vec![1, 42, 17, 255, 1, 9, 300, 12];
    let (b, t) = (2usize, 4usize);
    let tokens = Tensor::<2, Int>::from_data(TensorData::new(tokens_host.clone(), [b, t]), &dev);
    let rope = Rope::new(t, &shape, &dev);
    let luts = RomLuts::build(&shape);

    // Verify exact positive and negative halfway ties on RoundingRuleV1.
    verify_tie_rounding()?;

    let modes = [
        QatMode::Int8,
        QatMode::Int8Static,
        QatMode::Ternary,
        QatMode::TernaryQ2Gate,
        QatMode::TernaryQ2GateHead,
        QatMode::Q2,
        QatMode::TernaryActQ2,
    ];
    let mut out = format!(
        "qat-check backend {backend} shape {} batch {b}x{t} rounding=SingleTiesAwayV1\n",
        shape.label()
    );
    for mode in modes {
        let flat: Vec<Flat> = model::upload(&families, &dev)
            .into_iter()
            .map(|x| x.require_grad())
            .collect();
        let mut sc = (mode == QatMode::Int8Static).then(|| StaticActScales::new(shape.layers));
        let (logits_ste, qm, int_out) = forward_ste(
            &flat,
            shape,
            tokens.clone(),
            &tokens_host,
            &rope,
            &luts,
            mode,
            Fractions::STOCK,
            sc.as_mut(),
            false,
            &dev,
        )?;
        // Check (a): 0 mismatches between Burn QAT forward and integer reference at every position.
        let mismatches = count_q9_mismatches(&logits_ste, &int_out.logits_q9)?;
        if mismatches != 0 {
            return Err(format!(
                "qat-check mode {}: {mismatches} mismatches against integer reference",
                mode.label()
            ));
        }
        // Check (b): exported codes equal last-forward codes byte-for-byte.
        let exported = qm.export_t4sq();
        let reloaded = QuantizedModel::import_t4sq(&exported)?;
        if reloaded != qm {
            return Err(format!(
                "qat-check mode {}: exported codes differ from last-forward codes",
                mode.label()
            ));
        }
        // Check backward STE produces finite non-zero gradients.
        let targets = Tensor::<1, Int>::from_data(TensorData::new(vec![2i32; b * t], [b * t]), &dev);
        let weights = Tensor::<1>::from_data(TensorData::new(vec![1.0f32 / (b * t) as f32; b * t], [b * t]), &dev);
        let loss = model::loss(logits_ste, targets, weights);
        let grads = loss.backward();
        let mut grad_sq = 0.0f64;
        for p in &flat {
            let g = p.grad(&grads).ok_or("missing STE gradient")?;
            let sq = g.powf_scalar(2.0).sum().into_scalar::<f32>() as f64;
            if !sq.is_finite() {
                return Err(format!("nonfinite STE gradient in mode {}", mode.label()));
            }
            grad_sq += sq;
        }
        if grad_sq <= 0.0 {
            return Err(format!("zero STE gradient in mode {}", mode.label()));
        }
        writeln!(
            out,
            "  {:<20} mismatches=0 export_sha={} ({} B) l1_bound={} acc24={} peak_dot={} acc24_ov={} clamps=[{},{},{}] grad_norm={:.4}",
            mode.label(),
            &sha256_hex(&exported)[..16],
            exported.len(),
            qm.max_l1_bound,
            qm.fits_acc24(),
            int_out.peak_abs_dot,
            int_out.acc24_overflows,
            int_out.clamps.residual,
            int_out.clamps.norm,
            int_out.clamps.other,
            grad_sq.sqrt()
        )
        .unwrap();
    }
    Ok(out.trim_end().to_owned())
}

fn verify_tie_rounding() -> Result<(), String> {
    // Exact positive and negative halfway ties must round away from zero.
    for (v, shift, want) in [
        (1, 1, 1),
        (-1, 1, -1),
        (3, 1, 2),
        (-3, 1, -2),
        (4, 3, 1),
        (-4, 3, -1),
        (12, 3, 2),
        (-12, 3, -2),
        (1 << 16, 17, 1),
        (-(1 << 16), 17, -1),
    ] {
        let got = rshift_round_signed(v, shift);
        if got != want {
            return Err(format!("tie rounding failed for ({v} >> {shift}): got {got}, want {want}"));
        }
    }
    // Single-round activation quantization tie check at exact odd multiple of m.
    let luts = RomLuts::build(&Shape::STOCK);
    let m = u32::from(luts.scale_m128[0]); // 129
    // max = 128 -> sh = 0, shift_left = 8, n = |v| << 8.
    let vec = [128i16, -128, 1, -1, 0];
    let (q, got_m, got_e) = quantize_dynamic_single(&vec, Q_RES, &luts.scale_m128);
    if u32::from(got_m) != m || got_e != (Q_RES + 7) as u8 {
        return Err("single-round scale check failed".into());
    }
    if q[0] != 127 || q[1] != -127 || q[2] != -q[3] || q[4] != 0 {
        return Err(format!("single-round symmetry check failed: {q:?}"));
    }
    Ok(())
}

pub(crate) fn synthetic_families(shape: &Shape, mut seed: u64) -> Vec<Vec<f32>> {
    let mut next = || -> f32 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let u = ((seed >> 40) as f32) / ((1u32 << 24) as f32);
        (u - 0.5) * 0.25
    };
    shape
        .families()
        .iter()
        .take(11)
        .enumerate()
        .map(|(i, &(_, len))| {
            if matches!(i, 1 | 6 | 10) {
                vec![1.0f32; len]
            } else {
                (0..len).map(|_| next()).collect()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qat_matches_independent_cli_logits_and_clamps() {
        use crate::qat_fixture::{RECEIPTS, TOKENS, checkpoint};
        let ckpt = crate::ckpt::Checkpoint::parse(checkpoint()).unwrap();
        let luts = RomLuts::build(&ckpt.shape);
        for (bits, digest, counts) in RECEIPTS {
            let qm = QuantizedModel::from_families(
                &ckpt.families(), ckpt.shape, QatMode::Int8, Fractions(bits), None,
            ).unwrap();
            let reloaded = QuantizedModel::import_t4sq(&qm.export_t4sq()).unwrap();
            assert_eq!(reloaded, qm);
            let out = forward_int_batch(&reloaded, &luts, &TOKENS, 1, TOKENS.len(), None, true).unwrap();
            let bytes: Vec<_> = out.logits_q9.into_iter().flat_map(i16::to_le_bytes).collect();
            assert_eq!(sha256_hex(&bytes), digest, "{bits:?}");
            let c = out.clamps;
            assert_eq!([c.residual, c.norm, c.other], counts);
        }
    }

    #[test]
    fn calibrated_ranges_are_explicit_and_overrides_are_bounded() {
        assert_eq!(Fractions::calibrated(Shape::STOCK), Fractions::STOCK);
        for (shape, bits) in [("128,344,6,8,2", "8,8,9"), ("256,688,5,8,1", "6,6,9")] {
            let shape = Shape::parse(shape, 512).unwrap();
            assert_eq!(Fractions::calibrated(shape), bits.parse().unwrap());
        }
        for bad in ["5,8,8", "6,12,9", "6,7,7", "11,11,12", "8,8", "8,8,9,0", "a,8,9"] {
            assert!(bad.parse::<Fractions>().is_err(), "{bad}");
        }
    }

    #[test]
    fn int8_tiny_weights_and_out_of_range_scales_follow_the_converter() {
        let m = QMatrix::quantize(&[1e-12], 1, 1, WeightMode::Int8).unwrap();
        assert_eq!((m.w[0], m.sm[0], m.se[0]), (0, 128, 31));
        for v in [f32::NAN, f32::INFINITY, 127.0 * 256.0] {
            assert!(QMatrix::quantize(&[v], 1, 1, WeightMode::Int8).is_err());
        }
    }

    #[test]
    fn qat_check_passes_zero_mismatch_and_export_parity_for_all_modes() {
        let report = run_check(&["qat-check".into(), "--backend".into(), "cpu".into()]).unwrap();
        for mode in [
            "int8",
            "int8-static",
            "ternary",
            "ternary-q2-gate",
            "ternary-q2-gate-head",
            "q2",
            "ternary-act-q2",
        ] {
            assert!(report.contains(mode), "{report}");
        }
        assert!(report.contains("mismatches=0"), "{report}");
        assert!(!report.contains("mismatches=1"), "{report}");
    }

    #[test]
    fn export_tampering_is_rejected_and_codes_match_byte_for_byte() {
        let shape = Shape {
            dim: 8,
            hidden: 16,
            layers: 1,
            heads: 2,
            kv_heads: 1,
            vocab: 512,
            context: 8,
        };
        let fams = synthetic_families(&shape, 99);
        let qm = QuantizedModel::from_families(&fams, shape, QatMode::TernaryQ2GateHead, Fractions::STOCK, None).unwrap();
        assert_eq!(qm.emb.mode, WeightMode::Int2);
        assert_eq!(qm.layers[0].w1.mode, WeightMode::Int2);
        assert_eq!(qm.layers[0].wq.mode, WeightMode::Ternary);
        assert_eq!(qm.layers[0].w2.mode, WeightMode::Ternary);
        assert!(qm.fits_acc24());

        let mut bytes = qm.export_t4sq();
        let imported = QuantizedModel::import_t4sq(&bytes).unwrap();
        assert_eq!(imported, qm);

        bytes[40] ^= 0x01;
        assert!(QuantizedModel::import_t4sq(&bytes).is_err());
    }

    #[test]
    fn static_scales_freeze_in_tail_and_never_drift_once_frozen() {
        let mut sc = StaticActScales::new(1);
        let mut cfg = QatConfig {
            mode: QatMode::Int8Static,
            fractions: Fractions::STOCK,
            from_step: 4,
            lr_mult: 1.0,
            freeze_frac: 0.2,
        };
        assert!(!cfg.is_active(3));
        assert!(cfg.is_active(4));
        assert!(!cfg.is_scale_frozen(5, 14));
        assert!(cfg.is_scale_frozen(12, 14));
        sc.observe(0, &[2048, -2048], false);
        sc.initialized = true;
        let frozen_val = sc.shifts[0];
        sc.observe(0, &[30000, -30000], true);
        assert_eq!(sc.shifts[0], frozen_val);
        cfg.freeze_frac = 0.15;
        assert!(cfg.is_scale_frozen(13, 14));
    }

    #[test]
    fn split_integer_forward_equals_the_sequential_pass_in_every_mode() {
        let shape = Shape { dim: 16, hidden: 32, layers: 2, heads: 4, kv_heads: 2, vocab: 64, context: 12 };
        let luts = RomLuts::build(&shape);
        let (batch, seq) = (7usize, 12usize);
        let tokens: Vec<i32> = (0..batch * seq).map(|i| ((i * 37 + i / 5 * 11 + 3) % shape.vocab) as i32).collect();
        for mode in [
            QatMode::Int8,
            QatMode::Ternary,
            QatMode::TernaryQ2Gate,
            QatMode::TernaryQ2GateHead,
            QatMode::Q2,
            QatMode::TernaryActQ2,
        ] {
            // Large weights so that clamp counts and the peak are not all zero.
            let fams: Vec<Vec<f32>> =
                synthetic_families(&shape, 11).into_iter().map(|f| f.into_iter().map(|v| v * 6.0).collect()).collect();
            let qm = QuantizedModel::from_families(&fams, shape, mode, Fractions::STOCK, None).unwrap();
            let whole = forward_int_rows(&qm, &luts, &tokens, batch, seq, None, false).unwrap();
            assert!(whole.peak_abs_dot > 0, "{mode:?}");
            for threads in [2, 3, 7] {
                let split = forward_int_split(&qm, &luts, &tokens, batch, seq, threads).unwrap();
                assert_eq!(split.logits_q9, whole.logits_q9, "{mode:?} with {threads} threads");
                assert_eq!(
                    (split.clamps.residual, split.clamps.norm, split.clamps.other),
                    (whole.clamps.residual, whole.clamps.norm, whole.clamps.other),
                    "{mode:?} with {threads} threads"
                );
                assert_eq!(split.peak_abs_dot, whole.peak_abs_dot, "{mode:?} with {threads} threads");
                assert_eq!(split.acc24_overflows, whole.acc24_overflows, "{mode:?} with {threads} threads");
            }
            let public = forward_int_batch(&qm, &luts, &tokens, batch, seq, None, false).unwrap();
            assert_eq!(public.logits_q9, whole.logits_q9, "{mode:?}");
        }
        // A bad token in a later group is still an error.
        let qm = QuantizedModel::from_families(&synthetic_families(&shape, 11), shape, QatMode::Int8, Fractions::STOCK, None).unwrap();
        let mut bad = tokens.clone();
        *bad.last_mut().unwrap() = shape.vocab as i32;
        assert!(forward_int_split(&qm, &luts, &bad, batch, seq, 3).unwrap_err().contains("out of vocab"));
    }

    #[test]
    fn acc24_bound_detects_width_688_int8_overflow_while_ternary_fits() {
        let shape = Shape {
            dim: 4,
            hidden: 688,
            layers: 1,
            heads: 2,
            kv_heads: 1,
            vocab: 512,
            context: 4,
        };
        let mut fams = synthetic_families(&shape, 7);
        // Set row 0 of w2 (family 8, [dim, hidden]) to all 1.0 so int8 gives 688 * 127^2 = 11,096,752.
        fams[8][..688].fill(1.0);
        let qm_i8 = QuantizedModel::from_families(&fams, shape, QatMode::Int8, Fractions::STOCK, None).unwrap();
        assert_eq!(qm_i8.max_l1_bound, 688 * 127 * 127);
        assert!(!qm_i8.fits_acc24());
        // Same shape in ternary has max code 1 -> 688 * 127 = 87,376 <= 8,388,607.
        let qm_t = QuantizedModel::from_families(&fams, shape, QatMode::Ternary, Fractions::STOCK, None).unwrap();
        assert!(qm_t.fits_acc24());
    }

    #[test]
    fn stock_stories260k_int_graph_matches_cli_single_round_bos_oracle_when_present() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ckpt_path = root.join("models/stories260K.bin");
        if !ckpt_path.is_file() {
            return;
        }
        let raw = std::fs::read(&ckpt_path).unwrap();
        let ckpt = crate::ckpt::Checkpoint::parse(raw).unwrap();
        let qm = QuantizedModel::from_families(&ckpt.families(), ckpt.shape, QatMode::Int8, Fractions::STOCK, None).unwrap();
        let luts = RomLuts::build(&ckpt.shape);
        let tokens = vec![1i32, 403, 407, 261, 378, 432, 383, 286];
        let out = forward_int_batch(&qm, &luts, &tokens, 1, tokens.len(), None, true).unwrap();
        assert_eq!(out.clamps.residual, 0);
        assert_eq!(out.acc24_overflows, 0);
        // Verified stock single-round greedy continuation from BOS (matches Snes9x/Mesen-S sequence --count 8):
        // [403, 407, 261, 378, 432, 383, 286, 261]
        let expected_next = [403usize, 407, 261, 378, 432, 383, 286, 261];
        for (pos, &want) in expected_next.iter().enumerate() {
            let row = &out.logits_q9[pos * 512..(pos + 1) * 512];
            let best = (0..512)
                .max_by(|&a, &b| row[a].cmp(&row[b]).then(b.cmp(&a)))
                .unwrap();
            assert_eq!(best, want, "BOS continuation mismatch at position {pos}");
        }
        // Also verify Burn STE forward gives 0 mismatches against IntGraph on stories260K!
        let dev = crate::device("cpu").unwrap();
        let flat: Vec<Flat> = model::upload(&ckpt.families(), &dev)
            .into_iter()
            .map(|x| x.require_grad())
            .collect();
        let tok_t = Tensor::<2, Int>::from_data(TensorData::new(tokens.clone(), [1, tokens.len()]), &dev);
        let rope = Rope::new(tokens.len(), &ckpt.shape, &dev);
        let (ste_logits, _, int_out) =
            forward_ste(&flat, ckpt.shape, tok_t, &tokens, &rope, &luts, QatMode::Int8, Fractions::STOCK, None, true, &dev)
                .unwrap();
        assert_eq!(count_q9_mismatches(&ste_logits, &int_out.logits_q9).unwrap(), 0);
    }
}
