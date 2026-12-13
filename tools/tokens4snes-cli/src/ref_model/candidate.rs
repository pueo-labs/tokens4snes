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
}

type Block = (Vec<i8>, u8, u8);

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
        })
    }

    fn block(&self, x: &[i16], bits: i32) -> Block {
        match self.rounding {
            Rounding::Legacy => self.tables.quantize_vec_i16(x, bits),
            Rounding::Single => single(x, bits, &self.tables.scale_m128),
        }
    }

    fn norm(&mut self, x: &[i16], gain: &[i16]) -> Block {
        let y = self.tables.rmsnorm_q11(x, gain);
        self.block(&y, Q_RES)
    }

    fn project(&mut self, m: &QMatrix, x: &Block, bits: i32) -> Vec<i16> {
        assert_eq!(m.n_in, x.0.len());
        m.w.chunks_exact(m.n_in)
            .enumerate()
            .map(|(i, row)| {
                rescale_acc(
                    dot(row, &x.0),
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
                    let raw = dot(query, &k.0[start..start + self.head]) * scaled;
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

    fn residual(&mut self, x: &mut [i16], update: &[i16]) {
        for (a, &b) in x.iter_mut().zip(update) {
            *a = clamp_i16(i64::from(*a) + i64::from(b), &mut self.tables.residual_sat);
        }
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
        let [res, gated_bits, inner] = self.format.fractions;
        let mut x = self
            .emb
            .embedding_fixed(token, res, &mut t.tables.residual_sat);
        for layer in &mut self.layers {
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
            t.residual(&mut x, &out);

            let input = t.norm(&x, &layer.ffn);
            let gate = t.project(&layer.gate, &input, inner);
            let up = t.project(&layer.up, &input, inner);
            let gated = t.tables.swiglu_fixed(&gate, &up, inner, gated_bits);
            let out = t.project(&layer.down, &t.block(&gated, gated_bits), res);
            t.residual(&mut x, &out);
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
                let (_, old_m, old_e) = table.quantize_vec_i16(&[scale, v], Q_RES);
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
    fn stock_legacy_logits_and_cache_match_canonical_tables_when_present() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !model.is_file() || !tok.is_file() {
            return;
        }
        let tmp = crate::scratch::Scratch::new("candidate-parity").unwrap();
        convert::convert_stock(&model, &tok, tmp.path(), false, false).unwrap();
        let mut canonical = IntTransformer::load(tmp.path()).unwrap();
        let float =
            FloatTransformer::load_trainer_candidate(&model, crate::sfc::EXPECTED_MODEL_SHA256)
                .unwrap();
        let mut net = Candidate::build(&float, standard(Rounding::Legacy)).unwrap();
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
    }
}
