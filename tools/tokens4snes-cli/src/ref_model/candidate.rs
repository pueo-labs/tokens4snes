//! Host-only int8 study for tied tok512 students. Float is confined to table
//! construction. The two modes differ only at the activation block quantizer.
use super::{
    FloatShape, FloatTransformer, IntTransformer, MAX_POS, Q_QK, Q_RES, QMatrix, VOCAB, av_pw,
    clamp_i16, convert, rescale_acc, rshift_round_signed,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Rounding {
    Legacy,
    Single,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Format {
    pub(crate) rounding: Rounding,
    /// Residual stream, SwiGLU output, V/attention/FFN input projections.
    pub(crate) fractions: [i32; 3],
    pub(crate) residual_guard: bool,
}

type Block = (Vec<i8>, u8, u8);

const RESIDUAL_FLOOR: i32 = 5;
/// Signed 24-bit accumulator ceiling on the 65816 (`2^23 - 1`).
pub(crate) const NATIVE_ACC24_LIMIT: u32 = 8_388_607;

#[derive(Clone, Debug, Default, PartialEq)]
struct ResidualSite {
    peak_q11: u32,
    overflowing_lanes: usize,
    clamps: usize,
    rescaled_vectors: usize,
    min_fraction_bits: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ResidualStats {
    embedding_clamps: usize,
    layers: Vec<[ResidualSite; 2]>,
}

impl ResidualStats {
    pub(crate) fn merge(&mut self, other: &Self) {
        if self.layers.is_empty() {
            self.layers.clone_from(&other.layers);
        } else if !other.layers.is_empty() {
            assert_eq!(self.layers.len(), other.layers.len());
            for (sites, rhs) in self.layers.iter_mut().zip(&other.layers) {
                for (site, rhs) in sites.iter_mut().zip(rhs) {
                    site.peak_q11 = site.peak_q11.max(rhs.peak_q11);
                    site.overflowing_lanes += rhs.overflowing_lanes;
                    site.clamps += rhs.clamps;
                    site.rescaled_vectors += rhs.rescaled_vectors;
                    if let Some(bits) = rhs.min_fraction_bits {
                        site.min_fraction_bits =
                            Some(site.min_fraction_bits.map_or(bits, |old| old.min(bits)));
                    }
                }
            }
        }
        self.embedding_clamps += other.embedding_clamps;
    }
}

impl std::fmt::Display for ResidualStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "residual embedding clamps {}", self.embedding_clamps)?;
        for (layer, sites) in self.layers.iter().enumerate() {
            for (name, s) in ["attention", "FFN"].into_iter().zip(sites) {
                write!(
                    f,
                    "\nresidual layer {layer} {name}: peak Q11 {}, overflowing lanes {}, clamps {}, rescaled vectors {}, minimum fraction bits ",
                    s.peak_q11, s.overflowing_lanes, s.clamps, s.rescaled_vectors
                )?;
                match s.min_fraction_bits {
                    Some(bits) => write!(f, "{bits}")?,
                    None => f.write_str("n/a")?,
                }
            }
        }
        Ok(())
    }
}

/// Tokens4NES single-round rule at the *stored* block scale. The normalized
/// magnitude is at most 65535 but adding the half-unit can exceed 16 bits.
fn single(x: &[i16], bits: i32, scales: &[u8; 128]) -> Block {
    let max = x.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    if max == 0 {
        return (vec![0; x.len()], 0, 0);
    }
    let shift = max.ilog2() as i32 - 7;
    let normalized = (u32::from(max) << (8 - shift)) >> 8;
    let m = scales[normalized as usize - 128];
    let q = x
        .iter()
        .map(|&v| {
            let n = i32::from(v).abs() << (8 - shift);
            let magnitude = ((n + i32::from(m)) / (2 * i32::from(m))).min(127);
            (magnitude * i32::from(v.signum())) as i8
        })
        .collect();
    (q, m, (bits + 7 - shift) as u8)
}

struct Kernel {
    tables: IntTransformer,
    rounding: Rounding,
    rotary: Vec<(i16, i16)>,
    qk_factor: i64,
    head: usize,
    inner: i32,
    peak_abs_dot: u32,
    acc24_overflows: usize,
}

impl Kernel {
    fn new(s: FloatShape, rounding: Rounding) -> Result<Self, String> {
        let head = s.dim / s.heads;
        let mut tables = IntTransformer::from_luts(&convert::build_luts())?;
        // Absorb sqrt(dim) into the original 768-entry RMS table.
        for (i, r) in tables.rsqrt.iter_mut().enumerate() {
            *r = (4096.0 * (s.dim as f64 / (256 + i) as f64).sqrt()).round_ties_even() as u16;
        }
        let mut rotary = Vec::with_capacity(s.context * head / 2);
        for pos in 0..s.context {
            for lane in (0..head).step_by(2) {
                let angle = pos as f64 * (1.0 / 10000f64.powf(lane as f64 / head as f64));
                let q14 = |v: f64| (16384.0 * v).round_ties_even() as i16;
                rotary.push((q14(angle.cos()), q14(angle.sin())));
            }
        }
        let qk_factor = (512.0 / (head as f64).sqrt()).round_ties_even() as i64;
        Ok(Self {
            tables,
            rounding,
            rotary,
            qk_factor,
            head,
            inner: Q_RES,
            peak_abs_dot: 0,
            acc24_overflows: 0,
        })
    }

    fn block(&self, x: &[i16], bits: i32) -> Block {
        match self.rounding {
            Rounding::Legacy => self.tables.quantize_vec_i16_legacy(x, bits),
            Rounding::Single => single(x, bits, &self.tables.scale_m128),
        }
    }

    fn norm(&mut self, x: &[i16], gain: &[i16]) -> Block {
        let y = self.tables.rmsnorm_q11(x, gain);
        self.block(&y, Q_RES)
    }

    fn record_dot(&mut self, acc: i64) -> i64 {
        let mag = acc.unsigned_abs().min(u64::from(u32::MAX)) as u32;
        self.peak_abs_dot = self.peak_abs_dot.max(mag);
        if acc.abs() > i64::from(NATIVE_ACC24_LIMIT) {
            self.acc24_overflows += 1;
        }
        acc
    }

    fn project(&mut self, m: &QMatrix, x: &Block, bits: i32) -> Vec<i16> {
        assert_eq!(m.n_in, x.0.len());
        m.w.chunks_exact(m.n_in)
            .enumerate()
            .map(|(i, row)| {
                let acc = self.record_dot(dot(row, &x.0));
                rescale_acc(
                    acc,
                    x.1,
                    x.2,
                    m.sm[i],
                    m.se[i],
                    bits,
                    &mut self.tables.other_sat,
                )
            })
            .collect()
    }

    fn rotate(&mut self, x: &mut [i16], pos: usize) {
        for h in x.chunks_exact_mut(self.head) {
            for (p, pair) in h.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let (c, s) = self.rotary[(pos * self.head / 2) + p];
                let (c, s) = (i64::from(c), i64::from(s));
                let (a, b) = (i64::from(pair[0]), i64::from(pair[1]));
                pair[0] = clamp_i16(
                    rshift_round_signed(a * c - b * s, 14),
                    &mut self.tables.other_sat,
                );
                pair[1] = clamp_i16(
                    rshift_round_signed(a * s + b * c, 14),
                    &mut self.tables.other_sat,
                );
            }
        }
    }

    fn attend(&mut self, q: &Block, kv: &[(Block, Block)], group: usize) -> Vec<i16> {
        let mut out = vec![0; q.0.len()];
        let min_e = kv.iter().filter(|(_, v)| v.1 != 0).map(|(_, v)| v.2).min();
        for (h, query) in q.0.chunks_exact(self.head).enumerate() {
            let start = (h / group) * self.head;
            let scores: Vec<_> = kv
                .iter()
                .map(|(k, _)| {
                    let m = (i64::from(q.1) * i64::from(k.1) + 128) >> 8;
                    let scaled = (m * self.qk_factor + 128) >> 8;
                    let shift = i32::from(q.2) + i32::from(k.2) - 13;
                    let raw = self.record_dot(dot(query, &k.0[start..start + self.head])) * scaled;
                    clamp_i16(rshift_round_signed(raw, shift), &mut self.tables.other_sat)
                })
                .collect();
            // Count score clamps even when every value is zero.
            let Some(min_e) = min_e else {
                continue;
            };
            let mut sum = vec![0i64; self.head];
            for (p, (_, v)) in self.tables.softmax_u8(&scores).into_iter().zip(kv) {
                let pw = av_pw(i64::from(p), v.1, v.2, min_e);
                for (acc, &value) in sum.iter_mut().zip(&v.0[start..start + self.head]) {
                    *acc += pw * i64::from(value);
                }
            }
            for (lane, acc) in sum.into_iter().enumerate() {
                out[h * self.head + lane] = clamp_i16(
                    rshift_round_signed(acc, i32::from(min_e) - self.inner),
                    &mut self.tables.other_sat,
                );
            }
        }
        out
    }

    fn residual(
        &mut self,
        x: &mut [i16],
        update: &[i16],
        bits: i32,
        guard: bool,
        stats: &mut ResidualSite,
    ) -> i32 {
        debug_assert_eq!(x.len(), update.len());
        let sum = |a: i16, b: i16| i32::from(a) + i32::from(b);
        let mut overflowing = 0;
        for (&a, &b) in x.iter().zip(update) {
            let total = sum(a, b);
            stats.peak_q11 = stats.peak_q11.max(total.unsigned_abs() << (Q_RES - bits));
            overflowing += usize::from(i16::try_from(total).is_err());
        }
        stats.overflowing_lanes += overflowing;
        let rescale = guard && bits > RESIDUAL_FLOOR && overflowing != 0;
        stats.rescaled_vectors += usize::from(rescale);
        let old_clamps = self.tables.residual_sat;
        for (a, &b) in x.iter_mut().zip(update) {
            let total = i64::from(sum(*a, b));
            *a = clamp_i16(
                if rescale {
                    rshift_round_signed(total, 1)
                } else {
                    total
                },
                &mut self.tables.residual_sat,
            );
        }
        stats.clamps += self.tables.residual_sat - old_clamps;
        let bits = bits - i32::from(rescale);
        stats.min_fraction_bits = Some(stats.min_fraction_bits.map_or(bits, |old| old.min(bits)));
        bits
    }
}

// Legal widths and the L1 bound are checked once at conversion. Attention
// has head <= 4096 and uses the same [-127,127] operand contract.
fn dot(a: &[i8], b: &[i8]) -> i64 {
    debug_assert_eq!(a.len(), b.len());
    i64::from(
        a.iter()
            .zip(b)
            .map(|(&x, &y)| i32::from(x) * i32::from(y))
            .sum::<i32>(),
    )
}

fn matrix(source: &[f32], width: usize, rows: usize, layer: usize) -> Result<QMatrix, String> {
    let start = layer * rows * width;
    let quant = convert::quantize_matrix(&source[start..start + rows * width], rows, width)?;
    Ok(QMatrix {
        n_in: width,
        n_out: rows,
        w: quant.w,
        sm: quant.sm,
        se: quant.se,
    })
}

fn bound(m: &QMatrix) -> Result<u32, String> {
    let largest =
        m.w.chunks_exact(m.n_in)
            .map(|row| 127 * row.iter().map(|x| u64::from(x.unsigned_abs())).sum::<u64>())
            .max()
            .unwrap_or(0);
    if largest > i32::MAX as u64 {
        return Err("candidate row exceeds signed 32-bit partial-sum bound".into());
    }
    Ok(largest as u32)
}

struct Layer {
    att: Vec<i16>,
    ffn: Vec<i16>,
    q: QMatrix,
    k: QMatrix,
    v: QMatrix,
    o: QMatrix,
    gate: QMatrix,
    up: QMatrix,
    down: QMatrix,
    cache: Vec<(Block, Block)>,
}

pub(crate) struct Candidate {
    shape: FloatShape,
    format: Format,
    kernel: Kernel,
    layers: Vec<Layer>,
    emb: QMatrix,
    final_gain: Vec<i16>,
    pub(crate) row_bounds: Vec<u32>,
    residual_stats: ResidualStats,
}

impl Candidate {
    pub(crate) fn build(model: &FloatTransformer, format: Format) -> Result<Self, String> {
        let s = model.shape;
        let [6..=11, 6..=11, inner @ 8..=11] = format.fractions else {
            return Err(
                "--fraction-bits needs residual 6..11, gate output 6..11, inner 8..11".into(),
            );
        };
        if s.dim > 4096 || s.hidden > 65536 || s.layers > 256 || model.classifier.is_some() {
            return Err(
                "int8 study requires a tied model with dim <= 4096, hidden <= 65536, layers <= 256"
                    .into(),
            );
        }
        let (d, h, kv) = (s.dim, s.hidden, s.dim / s.heads * s.kv_heads);
        let emb = matrix(&model.emb, d, VOCAB, 0)?;
        let mut row_bounds = vec![bound(&emb)?];
        let mut layers = Vec::with_capacity(s.layers);
        for l in 0..s.layers {
            let gain = |w: &[f32]| convert::quantize_norm_gain(&w[l * d..(l + 1) * d]);
            let layer = Layer {
                att: gain(&model.rms_att)?,
                ffn: gain(&model.rms_ffn)?,
                q: matrix(&model.wq, d, d, l)?,
                k: matrix(&model.wk, d, kv, l)?,
                v: matrix(&model.wv, d, kv, l)?,
                o: matrix(&model.wo, d, d, l)?,
                gate: matrix(&model.w1, d, h, l)?,
                up: matrix(&model.w3, d, h, l)?,
                down: matrix(&model.w2, h, d, l)?,
                cache: Vec::new(),
            };
            let mut worst = 0;
            for m in [
                &layer.q,
                &layer.k,
                &layer.v,
                &layer.o,
                &layer.gate,
                &layer.up,
                &layer.down,
            ] {
                worst = worst.max(bound(m)?);
            }
            row_bounds.push(worst);
            layers.push(layer);
        }
        let mut kernel = Kernel::new(s, format.rounding)?;
        kernel.inner = inner;
        Ok(Self {
            shape: s,
            kernel,
            format,
            layers,
            emb,
            final_gain: convert::quantize_norm_gain(&model.rms_final)?,
            row_bounds,
            residual_stats: ResidualStats {
                layers: vec![[ResidualSite::default(), ResidualSite::default()]; s.layers],
                ..ResidualStats::default()
            },
        })
    }

    pub(crate) fn kv_bytes(&self) -> usize {
        let s = self.shape;
        s.layers * (2 * (s.dim / s.heads * s.kv_heads) + 4)
    }

    /// Serialize the live stock cache in position, layer, key, value order.
    /// The trainer decoder caps the live context at MAX_POS. Callers check
    /// the checkpoint's original 512-position geometry before decoding it.
    pub(crate) fn stock_cache(&self) -> Result<Vec<u8>, String> {
        use convert::{DIM, HIDDEN, N_HEADS, N_KV_HEADS, N_LAYERS};
        const LANES: usize = DIM / N_HEADS * N_KV_HEADS;

        let s = self.shape;
        if (s.dim, s.hidden, s.layers, s.heads, s.kv_heads, s.context)
            != (DIM, HIDDEN, N_LAYERS, N_HEADS, N_KV_HEADS, MAX_POS)
            || self.layers.len() != N_LAYERS
        {
            return Err("stock cache requires the stock geometry and live context".into());
        }
        let len = self.layers[0].cache.len();
        if !(1..=MAX_POS).contains(&len) {
            return Err(format!("stock cache length {len} is outside 1 to {MAX_POS}"));
        }
        if self.layers.iter().any(|layer| layer.cache.len() != len) {
            return Err("stock cache layers have different lengths".into());
        }

        let mut packed = Vec::with_capacity(len * N_LAYERS * 2 * (LANES + 2));
        for pos in 0..len {
            for layer in &self.layers {
                let (key, value) = &layer.cache[pos];
                for (codes, mantissa, exponent) in [key, value] {
                    if codes.len() != LANES {
                        return Err(format!("stock cache block at position {pos} has wrong width"));
                    }
                    packed.extend(codes.iter().map(|&code| code as u8));
                    packed.extend([*mantissa, *exponent]);
                }
            }
        }
        Ok(packed)
    }

    pub(crate) fn clamps(&self) -> [usize; 3] {
        let t = &self.kernel.tables;
        [t.residual_sat, t.norm_sat, t.other_sat - t.norm_sat]
    }

    pub(crate) fn fits_acc24(&self) -> bool {
        self.row_bounds.iter().all(|&b| b <= NATIVE_ACC24_LIMIT)
    }

    pub(crate) fn max_row_bound(&self) -> u32 {
        self.row_bounds.iter().copied().max().unwrap_or(0)
    }

    pub(crate) fn peak_abs_dot(&self) -> u32 {
        self.kernel.peak_abs_dot
    }

    pub(crate) fn acc24_overflows(&self) -> usize {
        self.kernel.acc24_overflows
    }

    pub(crate) fn residual_stats(&self) -> &ResidualStats {
        &self.residual_stats
    }

    pub(crate) fn reset_window(&mut self) {
        for layer in &mut self.layers {
            layer.cache.clear();
        }
    }

    pub(crate) fn forward(&mut self, token: usize) -> Result<Vec<i16>, String> {
        let pos = self.layers[0].cache.len();
        if pos >= self.shape.context || token >= VOCAB {
            return Err(format!(
                "invalid candidate token {token} or cache position {pos}"
            ));
        }
        let t = &mut self.kernel;
        let [mut res, gated_bits, inner] = self.format.fractions;
        let guard = self.format.residual_guard;
        let old_clamps = t.tables.residual_sat;
        let mut x = self
            .emb
            .embedding_fixed(token, res, &mut t.tables.residual_sat);
        self.residual_stats.embedding_clamps += t.tables.residual_sat - old_clamps;
        for (layer, [attention_site, ffn_site]) in
            self.layers.iter_mut().zip(&mut self.residual_stats.layers)
        {
            let input = t.norm(&x, &layer.att);
            let mut q = t.project(&layer.q, &input, Q_QK);
            let mut k = t.project(&layer.k, &input, Q_QK);
            let v = t.project(&layer.v, &input, inner);
            t.rotate(&mut q, pos);
            t.rotate(&mut k, pos);
            layer.cache.push((t.block(&k, Q_QK), t.block(&v, inner)));
            let mix = t.attend(
                &t.block(&q, Q_QK),
                &layer.cache,
                self.shape.heads / self.shape.kv_heads,
            );
            let out = t.project(&layer.o, &t.block(&mix, inner), res);
            res = t.residual(&mut x, &out, res, guard, attention_site);

            let input = t.norm(&x, &layer.ffn);
            let gate = t.project(&layer.gate, &input, inner);
            let up = t.project(&layer.up, &input, inner);
            let gated = t.tables.swiglu_fixed(&gate, &up, inner, gated_bits);
            let out = t.project(&layer.down, &t.block(&gated, gated_bits), res);
            res = t.residual(&mut x, &out, res, guard, ffn_site);
        }
        let xf = t.norm(&x, &self.final_gain);
        Ok(t.project(&self.emb, &xf, Q_QK))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard(rounding: Rounding) -> Format {
        Format {
            rounding,
            fractions: [11; 3],
            residual_guard: false,
        }
    }

    fn fixture() -> FloatTransformer {
        let mut raw: Vec<u8> = [4i32, 2, 1, 2, 1, 512, 2]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        let mut weights = vec![0f32; 512 * 4];
        weights[4] = 1.0;
        weights.extend([0.; 4 + 16 + 8 + 8 + 16 + 4 + 8 + 8 + 8]);
        weights.extend([1.; 4]);
        weights.extend([0.; 4]);
        raw.extend(weights.into_iter().flat_map(f32::to_le_bytes));
        FloatTransformer::decode_trainer_candidate(&raw).unwrap()
    }

    #[test]
    fn qat_reference_logits_and_clamps() {
        use crate::qat_fixture::{TOKENS, checkpoint};
        let model = FloatTransformer::decode_trainer_candidate(&checkpoint()).unwrap();
        for (fractions, digest, clamps) in crate::qat_fixture::RECEIPTS {
            let mut net = Candidate::build(&model, Format {
                fractions,
                ..standard(Rounding::Single)
            }).unwrap();
            let mut bytes = Vec::new();
            for token in TOKENS {
                bytes.extend(net.forward(token as usize).unwrap().into_iter().flat_map(i16::to_le_bytes));
            }
            assert_eq!(crate::sfc::sha256_hex(&bytes), digest, "{fractions:?}");
            assert_eq!(net.clamps(), clamps);
        }
    }

    #[test]
    fn residual_guard_rounds_the_whole_vector_and_stops_at_the_floor() {
        let mut kernel = Kernel::new(fixture().shape, Rounding::Legacy).unwrap();
        let sums = [32767, -32768, 3, -3];
        let delta = [32767, -32768, 0, 0];
        let mut guarded = sums;
        let mut stats = ResidualSite::default();
        let bits = kernel.residual(&mut guarded, &delta, 6, true, &mut stats);
        assert_eq!(bits, 5);
        assert_eq!(guarded, [32767, -32768, 2, -2]);
        assert_eq!(
            stats,
            ResidualSite {
                peak_q11: 65536 << 5,
                overflowing_lanes: 2,
                clamps: 0,
                rescaled_vectors: 1,
                min_fraction_bits: Some(5),
            }
        );
        let bits = kernel.residual(&mut guarded, &delta, bits, true, &mut stats);
        assert_eq!(bits, 5);
        assert_eq!(guarded, [32767, -32768, 2, -2]);
        assert_eq!(stats.peak_q11, 65536 << 6);
        assert_eq!(stats.overflowing_lanes, 4);
        assert_eq!(stats.rescaled_vectors, 1);
        assert_eq!(stats.clamps, 2);
        assert_eq!(kernel.tables.residual_sat, 2);

        let mut unguarded = sums;
        let mut stats = ResidualSite::default();
        let bits = kernel.residual(&mut unguarded, &delta, 11, false, &mut stats);
        assert_eq!(bits, 11);
        assert_eq!(unguarded, sums);
        assert_eq!(stats.clamps, 2);
        assert_eq!(stats.rescaled_vectors, 0);
        assert_eq!(stats.min_fraction_bits, Some(11));
    }

    #[test]
    fn residual_diagnostics_merge_counts_peaks_and_observed_minima() {
        let mut a = ResidualStats {
            embedding_clamps: 2,
            layers: vec![[ResidualSite::default(), ResidualSite::default()]],
        };
        a.layers[0][0] = ResidualSite {
            peak_q11: 60000,
            overflowing_lanes: 2,
            clamps: 1,
            rescaled_vectors: 1,
            min_fraction_bits: Some(9),
        };
        let mut b = a.clone();
        b.layers[0][0].peak_q11 = 50000;
        b.layers[0][0].min_fraction_bits = Some(8);
        let mut merged = ResidualStats::default();
        merged.merge(&a);
        merged.merge(&b);
        assert_eq!(merged.embedding_clamps, 4);
        assert_eq!(
            merged.layers[0][0],
            ResidualSite {
                peak_q11: 60000,
                overflowing_lanes: 4,
                clamps: 2,
                rescaled_vectors: 2,
                min_fraction_bits: Some(8),
            }
        );
        assert!(merged.to_string().contains("layer 0 FFN"));
        assert!(!merged.to_string().ends_with('\n'));
    }

    #[test]
    fn guarded_forward_carries_bits_to_ffn_and_restarts_for_each_token() {
        let mut model = fixture();
        model.emb[4] = 15.0;
        model.rms_att[0] = 1.0;
        model.wv[0] = 2.0;
        model.wo[0] = 1.0;
        let format = Format {
            residual_guard: true,
            ..standard(Rounding::Legacy)
        };
        let mut net = Candidate::build(&model, format).unwrap();
        for expected_rescales in 1..=2 {
            net.reset_window();
            net.forward(1).unwrap();
            let stats = net.residual_stats();
            let [attention, ffn] = &stats.layers[0];
            assert_eq!(attention.rescaled_vectors, expected_rescales);
            assert_eq!(attention.min_fraction_bits, Some(10));
            assert_eq!(ffn.min_fraction_bits, Some(10));
            assert_eq!(
                stats.embedding_clamps + attention.clamps + ffn.clamps,
                net.clamps()[0]
            );
        }
    }

    #[test]
    fn stock_cache_packs_position_layer_and_key_value_order() {
        let model = FloatTransformer::decode_trainer_candidate(&convert::synthetic_model()).unwrap();
        let mut net = Candidate::build(&model, standard(Rounding::Legacy)).unwrap();
        assert!(net.stock_cache().is_err());
        for (layer, data) in net.layers.iter_mut().enumerate() {
            for pos in 0..2 {
                let marker = (10 * pos + 2 * layer) as i8;
                let key = ((0..32).map(|lane| marker - lane).collect(), 65, 11);
                let value = (vec![marker + 1; 32], 98, 17);
                data.cache.push((key, value));
            }
        }
        let packed = net.stock_cache().unwrap();
        assert_eq!(packed.len(), 680);
        for (index, slot) in packed.as_chunks::<68>().0.iter().enumerate() {
            let marker = (index * 2) as i8;
            for (lane, &code) in slot[..32].iter().enumerate() {
                assert_eq!(code as i8, marker - lane as i8);
            }
            assert_eq!(&slot[32..34], &[65, 11]);
            assert_eq!(&slot[34..66], &[(marker + 1) as u8; 32]);
            assert_eq!(&slot[66..], &[98, 17]);
        }
        net.reset_window();
        assert!(net.stock_cache().is_err());
    }

    #[test]
    fn stock_cache_rejects_nonstock_and_corrupt_shapes() {
        let mut nonstock = Candidate::build(&fixture(), standard(Rounding::Legacy)).unwrap();
        nonstock.forward(1).unwrap();
        assert!(nonstock.stock_cache().unwrap_err().contains("geometry"));

        let model = FloatTransformer::decode_trainer_candidate(&convert::synthetic_model()).unwrap();
        let mut net = Candidate::build(&model, standard(Rounding::Legacy)).unwrap();
        let key = (vec![0; 32], 0, 0);
        for layer in &mut net.layers {
            layer.cache.resize(MAX_POS, (key.clone(), key.clone()));
        }
        assert_eq!(net.stock_cache().unwrap().len(), MAX_POS * 340);
        net.layers[0].cache.push((key.clone(), key.clone()));
        assert!(net.stock_cache().unwrap_err().contains("outside"));
        net.layers[0].cache.pop();
        net.layers[1].cache.pop();
        assert!(net.stock_cache().unwrap_err().contains("different lengths"));
        net.layers[1].cache.push((key.clone(), key));
        net.layers[2].cache[0].1.0.pop();
        assert!(net.stock_cache().unwrap_err().contains("wrong width"));
        net.layers.pop();
        assert!(net.stock_cache().unwrap_err().contains("geometry"));
    }

    #[test]
    fn tied_two_head_fixture_has_one_nonzero_logit() {
        let mut model = fixture();
        for rounding in [Rounding::Legacy, Rounding::Single] {
            let mut net = Candidate::build(&model, standard(rounding)).unwrap();
            assert_eq!(net.kv_bytes(), 8);
            assert_eq!(net.row_bounds, [127 * 127, 0]);
            // Unit embedding -> 2048. RMS over four lanes doubles it.
            // Both block codes are 127, combined m=65, shift=10.
            let mut expected = vec![0; 512];
            expected[1] = 1024;
            assert!(net.forward(512).is_err());
            assert_eq!(net.forward(1).unwrap(), expected);
            assert_eq!(net.forward(0).unwrap(), vec![0; 512]);
            assert!(net.forward(1).is_err());
            net.reset_window();
            assert_eq!(net.forward(1).unwrap(), expected);
            assert_eq!(net.clamps(), [0; 3]);
        }
        model.rms_final[0] = 16.;
        assert!(Candidate::build(&model, standard(Rounding::Single)).is_err());
        model.shape.hidden = 65537;
        assert!(Candidate::build(&model, standard(Rounding::Single)).is_err());
    }

    #[test]
    fn signed_endpoints_and_normalization_boundaries_round_once() {
        let table = IntTransformer::from_luts(&convert::build_luts()).unwrap();
        for v in i16::MIN..=i16::MAX {
            for scale in [v, i16::MIN, i16::MAX] {
                let (codes, m, e) = single(&[scale, v], Q_RES, &table.scale_m128);
                if m == 0 {
                    assert_eq!((v, scale, e, codes), (0, 0, 0, vec![0, 0]));
                    continue;
                }
                let unit = f64::from(m) * 2f64.powi(Q_RES - i32::from(e));
                assert_eq!(
                    codes[1],
                    (f64::from(v) / unit).round().clamp(-127., 127.) as i8
                );
                let (_, old_m, old_e) = table.quantize_vec_i16_legacy(&[scale, v], Q_RES);
                assert_eq!((m, e), (old_m, old_e));
            }
        }
    }

    #[test]
    fn fractional_bits_change_range_without_changing_the_units() {
        let model = fixture();
        let make = |fractions| {
            Candidate::build(
                &model,
                Format {
                    rounding: Rounding::Single,
                    fractions,
                    residual_guard: false,
                },
            )
        };
        for bad in [[5, 11, 11], [11, 12, 11], [11, 11, 7]] {
            assert!(make(bad).is_err());
        }
        for bits in [[11, 11, 11], [8, 8, 9], [6, 6, 9], [6, 11, 8]] {
            let mut net = make(bits).unwrap();
            assert_eq!(net.forward(1).unwrap()[1], 1024);
            let [_, g, a] = bits;
            // Real-valued gate=2, up=-2. sigmoid(2) lookup rounds to 225.
            let output = net.kernel.tables.swiglu_fixed(&[2 << a], &[-2 << a], a, g);
            assert_eq!(output, [(-225i16) << (g - 6)]);
        }
    }

    #[test]
    fn zero_values_preserve_score_clamps() {
        let mut t = Kernel::new(fixture().shape, Rounding::Single).unwrap();
        let kv = [((vec![127; 2], 130, 8), (vec![0; 2], 0, 0))];
        assert_eq!(t.attend(&(vec![127; 4], 130, 8), &kv, 2), [0; 4]);
        assert_eq!(t.tables.other_sat, 2);
    }

    #[test]
    fn grouped_heads_share_values_and_keep_time_order() {
        let mut t = Kernel::new(fixture().shape, Rounding::Single).unwrap();
        let zero = (vec![0, 0], 0, 0);
        let kv = [
            (zero.clone(), (vec![2, -4], 128, 11)),
            (zero, (vec![6, 2], 128, 11)),
        ];
        // Equal scores -> p=128 for both, giving a weight of 64 each.
        assert_eq!(
            t.attend(&(vec![0; 4], 0, 0), &kv, 2),
            [512, -128, 512, -128]
        );
        assert_eq!(
            t.attend(&(vec![0; 4], 0, 0), &kv[..1], 2),
            [256, -512, 256, -512]
        );
        let mut x = [0, 1024, 1024, 0];
        t.rotate(&mut x, 1);
        assert_eq!(x, [-862, 553, 553, 862]);
    }

    #[test]
    fn stock_single_logits_and_cache_match_canonical_tables_when_present() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let tmp = crate::scratch::Scratch::new("candidate-parity").unwrap();
        convert::convert_stock(&model, &tok, tmp.path(), false, false).unwrap();
        let mut canonical = IntTransformer::load(tmp.path()).unwrap();
        let float =
            FloatTransformer::load_trainer_candidate(&model, crate::sfc::EXPECTED_MODEL_SHA256)
                .unwrap();
        let mut net = Candidate::build(&float, standard(Rounding::Single)).unwrap();
        assert_eq!(net.kv_bytes(), 340);
        for (pos, id) in [1, 403, 407, 261, 278, 277, 511, 0].into_iter().enumerate() {
            assert_eq!(net.forward(id).unwrap(), canonical.forward(id, pos));
            assert_eq!(
                net.stock_cache().unwrap(),
                canonical.pack_prefix_kv(pos + 1).unwrap()
            );
            for (l, layer) in net.layers.iter().enumerate() {
                let (k, v) = &layer.cache[pos];
                let slot = l * super::super::MAX_POS + pos;
                assert_eq!(k.0, canonical.k_cache_q[32 * slot..32 * slot + 32]);
                assert_eq!(v.0, canonical.v_cache_q[32 * slot..32 * slot + 32]);
                assert_eq!(
                    [k.1, k.2, v.1, v.2],
                    [
                        canonical.k_cache_m[slot],
                        canonical.k_cache_e[slot],
                        canonical.v_cache_m[slot],
                        canonical.v_cache_e[slot]
                    ]
                );
            }
        }
        assert_eq!(
            net.clamps(),
            [
                canonical.residual_sat,
                canonical.norm_sat,
                canonical.other_sat - canonical.norm_sat
            ]
        );
        assert!(net.fits_acc24());
        assert_eq!(net.acc24_overflows(), 0);
        assert!(net.peak_abs_dot() > 0 && net.peak_abs_dot() <= NATIVE_ACC24_LIMIT);
    }

    #[test]
    fn hand_computed_nonstock_shape_matches_attention_and_swiglu() {
        // Non-stock geometry: dim=8, hidden=12, layers=2, heads=2 (head=4), kv_heads=1,
        // vocab=512, context=4. Hand-verifiable nonzero embedding, attention, SwiGLU,
        // final RMSNorm, and tied classifier across positions 0 and 1.
        let (d, h, l, nh, nkv, ctx) = (8usize, 12, 2, 2, 1, 4);
        let kv_dim = d / nh * nkv; // 4
        let mut raw: Vec<u8> = [d as i32, h as i32, l as i32, nh as i32, nkv as i32, 512, ctx as i32]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        let mut emb = vec![0.0f32; 512 * d];
        // Token 1: [1, 0, 0, 0, 0, 0, 0, 0]; Token 2: [0, 0, 0, 0, 1, 0, 0, 0].
        emb[d] = 1.0;
        emb[2 * d + 4] = 1.0;
        let rms_att = vec![1.0f32; l * d];
        let mut wq = vec![0.0f32; l * d * d];
        let mut wk = vec![0.0f32; l * kv_dim * d];
        let mut wv = vec![0.0f32; l * kv_dim * d];
        let mut wo = vec![0.0f32; l * d * d];
        // Layer 0 identity-like routing: lane 0 -> Q0, K0, V0 -> O4.
        wq[0] = 1.0;
        wk[0] = 1.0;
        wv[0] = 1.0;
        wo[4 * d] = 0.5;
        let rms_ffn = vec![1.0f32; l * d];
        let mut w1 = vec![0.0f32; l * h * d];
        let mut w3 = vec![0.0f32; l * h * d];
        let mut w2 = vec![0.0f32; l * d * h];
        // Layer 0 FFN: lane 0 drives gate/up lane 0, down maps back into lane 0.
        w1[0] = 0.5;
        w3[0] = 0.5;
        w2[0] = 0.5;
        let rms_final = vec![1.0f32; d];
        let rope_legacy = vec![0.0f32; ctx * (d / nh)];
        // llama2.c tensor order puts w2 before w3.
        for slice in [
            &emb, &rms_att, &wq, &wk, &wv, &wo, &rms_ffn, &w1, &w2, &w3, &rms_final, &rope_legacy,
        ] {
            raw.extend(slice.iter().copied().flat_map(f32::to_le_bytes));
        }
        let mut float = FloatTransformer::decode_trainer_candidate(&raw).unwrap();
        let mut net = Candidate::build(&float, standard(Rounding::Single)).unwrap();
        // KV payload per position: 2 layers * (2 * 4 lanes + 4 scale bytes) = 24 bytes.
        assert_eq!(net.kv_bytes(), 24);
        assert!(net.fits_acc24());

        // Position 0 (token 1): emb[1] = [1, 0..0], rmsnorm(dim=8) gives lane 0 = sqrt(8) ~= 2.828.
        // Attention routes V0 through wo[4,0]=0.5 -> residual becomes [1.0, 0, 0, 0, 1.414, 0, 0, 0].
        // FFN RMSNorm gives lane 0 = 1.633; gate=up=0.8165 -> SiLU(0.8165)*0.8165*0.5 ~= 0.231 ->
        // residual becomes [1.231, 0, 0, 0, 1.414, 0, 0, 0]. Final RMSNorm scales by ~1.508 ->
        // logits[1] ~= 1.86 (Q9 ~958) and logits[2] ~= 2.13 (Q9 ~1087), so logits[2] > logits[1] > 0.
        let f0 = float.forward(1, 0);
        let q0 = net.forward(1).unwrap();
        assert_eq!(q0.len(), 512);
        assert!(q0[2] > q0[1] && q0[1] > 0 && q0[0] == 0, "pos 0 logits: {:?}", &q0[..4]);
        assert_eq!((q0[1], q0[2]), (958, 1087));
        for tid in [0usize, 1, 2, 3] {
            let diff = (f64::from(f0[tid]) - f64::from(q0[tid]) / 512.0).abs();
            assert!(diff < 0.05, "pos 0 token {tid} float {} vs int {}", f0[tid], f64::from(q0[tid]) / 512.0);
        }
        // Position 1 (token 2): residual starts at lane 4 (1.0), attention attends to pos 0 V0,
        // adding into lane 4, so token 2 becomes the unambiguous winner.
        let f1 = float.forward(2, 1);
        let q1 = net.forward(2).unwrap();
        assert!(q1[2] > q1[1] && q1[2] > 0, "pos 1 logits: {:?}", &q1[..4]);
        for tid in [0usize, 1, 2, 3] {
            let diff = (f64::from(f1[tid]) - f64::from(q1[tid]) / 512.0).abs();
            assert!(diff < 0.05, "pos 1 token {tid} float {} vs int {}", f1[tid], f64::from(q1[tid]) / 512.0);
        }
        assert_eq!(net.acc24_overflows(), 0);
        assert_eq!(net.clamps(), [0, 0, 0]);
    }

    #[test]
    fn acc24_bound_flags_wide_layers_above_signed_24bit_limit() {
        // Width 688 with dense unit entries gives 127 * (688 * 127) = 11,096,752 > 8,388,607.
        let (d, h, l, nh, nkv, ctx) = (4usize, 688, 1, 2, 1, 2);
        let kv_dim = d / nh * nkv;
        let mut raw: Vec<u8> = [d as i32, h as i32, l as i32, nh as i32, nkv as i32, 512, ctx as i32]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        let emb = vec![0.0f32; 512 * d];
        let rms_att = vec![1.0f32; l * d];
        let wq = vec![0.0f32; l * d * d];
        let wk = vec![0.0f32; l * kv_dim * d];
        let wv = vec![0.0f32; l * kv_dim * d];
        let wo = vec![0.0f32; l * d * d];
        let rms_ffn = vec![1.0f32; l * d];
        let w1 = vec![0.0f32; l * h * d];
        let w3 = vec![0.0f32; l * h * d];
        // Every lane of row 0 of w2 is 1.0 -> quantized to 127 across all 688 columns.
        let mut w2 = vec![0.0f32; l * d * h];
        w2[..h].fill(1.0);
        let rms_final = vec![1.0f32; d];
        let rope_legacy = vec![0.0f32; ctx * (d / nh)];
        // llama2.c tensor order puts w2 before w3.
        for slice in [
            &emb, &rms_att, &wq, &wk, &wv, &wo, &rms_ffn, &w1, &w2, &w3, &rms_final, &rope_legacy,
        ] {
            raw.extend(slice.iter().copied().flat_map(f32::to_le_bytes));
        }
        let float = FloatTransformer::decode_trainer_candidate(&raw).unwrap();
        let net = Candidate::build(&float, standard(Rounding::Single)).unwrap();
        assert_eq!(net.max_row_bound(), 688 * 127 * 127);
        assert!(net.max_row_bound() > NATIVE_ACC24_LIMIT);
        assert!(!net.fits_acc24());
    }
}
