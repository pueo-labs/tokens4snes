//! The llama2.c forward pass as batched tensors, for any supported shape. It follows the
//! CLI's float reference (`ref_model::FloatTransformer`): RMSNorm with
//! epsilon 1e-5, adjacent-pair RoPE with base 10000, grouped-query attention
//! (heads / kv_heads query heads per key/value head), SwiGLU and a tied
//! classifier.
//! Weights keep the file's row-major [out, in] layout.

use crate::ckpt::Shape;
use burn::tensor::activation::{log_softmax, silu, softmax};
use burn::tensor::{Bool, Device, Int, Tensor, TensorData};

pub struct Params {
    pub shape: Shape,
    pub emb: Tensor<2>,
    pub rms_att: Tensor<2>,
    pub wq: Tensor<3>,
    pub wk: Tensor<3>,
    pub wv: Tensor<3>,
    pub wo: Tensor<3>,
    pub rms_ffn: Tensor<2>,
    pub w1: Tensor<3>,
    pub w2: Tensor<3>,
    pub w3: Tensor<3>,
    pub rms_final: Tensor<1>,
}

/// Tensor dimensions of the eleven families in file order.
#[cfg(test)]
pub fn family_dims(s: &Shape) -> [Vec<usize>; 11] {
    let (v, d, h, l, kv) = (s.vocab, s.dim, s.hidden, s.layers, s.kv());
    [
        vec![v, d],
        vec![l, d],
        vec![l, d, d],
        vec![l, kv, d],
        vec![l, kv, d],
        vec![l, d, d],
        vec![l, d],
        vec![l, h, d],
        vec![l, d, h],
        vec![l, h, d],
        vec![d],
    ]
}

/// Which families are matrices (weight decay applies) rather than gains.
pub const IS_MATRIX: [bool; 11] =
    [true, false, true, true, true, true, false, true, true, true, false];

/// A family held as a flat tensor; reshaped views feed the forward pass.
pub type Flat = Tensor<1>;

pub fn upload(families: &[Vec<f32>], device: &Device) -> Vec<Flat> {
    families
        .iter()
        .map(|v| Tensor::<1>::from_data(TensorData::new(v.clone(), [v.len()]), device))
        .collect()
}

pub fn download(flat: &[Flat]) -> Vec<Vec<f32>> {
    flat.iter().map(|t| t.clone().into_data().try_to_vec::<f32>().unwrap()).collect()
}

/// Packs all eleven parameter families into one contiguous `Vec<f32>`.
pub fn pack_families(families: &[Vec<f32>]) -> Vec<f32> {
    let total: usize = families.iter().map(Vec::len).sum();
    let mut out = Vec::with_capacity(total);
    for f in families {
        out.extend_from_slice(f);
    }
    out
}

/// Splits one contiguous parameter buffer back into the eleven families for `shape`.
pub fn unpack_families(buf: &[f32], shape: &Shape) -> Vec<Vec<f32>> {
    let mut out = Vec::with_capacity(11);
    let mut at = 0;
    for &(_, len) in &shape.families()[..11] {
        out.push(buf[at..at + len].to_vec());
        at += len;
    }
    out
}

/// Elementwise weight-decay mask for the contiguous flat buffer: `1.0` for
/// matrices and `0.0` for norm gains.
pub fn wd_mask_for(shape: &Shape, device: &Device) -> Tensor<1> {
    let total = shape.trainable();
    let mut mask = Vec::with_capacity(total);
    for (i, &(_, len)) in shape.families()[..11].iter().enumerate() {
        let val = if IS_MATRIX[i] { 1.0f32 } else { 0.0f32 };
        mask.resize(mask.len() + len, val);
    }
    Tensor::from_data(TensorData::new(mask, [total]), device)
}

impl Params {
    pub fn view(flat: &[Flat], shape: Shape) -> Self {
        let s = |i: usize| flat[i].clone();
        let (v, d, h, l, kv) = (shape.vocab, shape.dim, shape.hidden, shape.layers, shape.kv());
        Self {
            shape,
            emb: s(0).reshape([v, d]),
            rms_att: s(1).reshape([l, d]),
            wq: s(2).reshape([l, d, d]),
            wk: s(3).reshape([l, kv, d]),
            wv: s(4).reshape([l, kv, d]),
            wo: s(5).reshape([l, d, d]),
            rms_ffn: s(6).reshape([l, d]),
            w1: s(7).reshape([l, h, d]),
            w2: s(8).reshape([l, d, h]),
            w3: s(9).reshape([l, h, d]),
            rms_final: s(10),
        }
    }

    /// Slices all eleven families from one contiguous flat parameter buffer (#125).
    pub fn view_packed(buf: &Flat, shape: Shape) -> Self {
        let fams = shape.families();
        let mut at = 0usize;
        let mut next = |idx: usize| {
            let len = fams[idx].1;
            let s = buf.clone().slice(at..at + len);
            at += len;
            s
        };
        let (v, d, h, l, kv) = (shape.vocab, shape.dim, shape.hidden, shape.layers, shape.kv());
        Self {
            shape,
            emb: next(0).reshape([v, d]),
            rms_att: next(1).reshape([l, d]),
            wq: next(2).reshape([l, d, d]),
            wk: next(3).reshape([l, kv, d]),
            wv: next(4).reshape([l, kv, d]),
            wo: next(5).reshape([l, d, d]),
            rms_ffn: next(6).reshape([l, d]),
            w1: next(7).reshape([l, h, d]),
            w2: next(8).reshape([l, d, h]),
            w3: next(9).reshape([l, h, d]),
            rms_final: next(10),
        }
    }
}

fn layer(w: &Tensor<3>, l: usize, rows: usize, cols: usize) -> Tensor<2> {
    // Transposed so that x [N, cols] @ W^T [cols, rows] gives [N, rows].
    w.clone().slice(l..l + 1).reshape([rows, cols]).transpose()
}

fn gain(g: &Tensor<2>, l: usize) -> Tensor<2> {
    g.clone().slice(l..l + 1)
}

fn rmsnorm(x: Tensor<2>, g: Tensor<2>) -> Tensor<2> {
    let ms = x.clone().powf_scalar(2.0).mean_dim(1);
    x * (ms + 1e-5).sqrt().recip() * g
}

/// cos and sin for adjacent-pair RoPE at positions 0..t, shape [t, dim/2].
pub struct Rope {
    cos: Tensor<2>,
    sin: Tensor<2>,
}

impl Rope {
    pub fn new(t: usize, shape: &Shape, device: &Device) -> Self {
        assert!(t <= shape.context);
        let half = shape.dim / 2;
        let head = shape.head();
        let mut c = Vec::with_capacity(t * half);
        let mut s = Vec::with_capacity(t * half);
        for pos in 0..t {
            for pair in 0..half {
                let head_dim = (2 * pair) % head;
                let freq = 1.0_f64 / 10000.0_f64.powf(head_dim as f64 / head as f64);
                let val = pos as f64 * freq;
                c.push(val.cos() as f32);
                s.push(val.sin() as f32);
            }
        }
        Self {
            cos: Tensor::from_data(TensorData::new(c, [t, half]), device),
            sin: Tensor::from_data(TensorData::new(s, [t, half]), device),
        }
    }

    /// Rotate [b, t, width] where width is dim (queries) or kv (keys).
    pub(crate) fn apply_batched(&self, x: Tensor<3>) -> Tensor<3> {
        self.apply(x)
    }

    /// Rotate [b, t, width] where width is dim (queries) or kv (keys).
    fn apply(&self, x: Tensor<3>) -> Tensor<3> {
        let [b, t, width] = x.dims();
        let half = width / 2;
        let cos = self.cos.clone().slice([0..t, 0..half]).reshape([1, t, half, 1]);
        let sin = self.sin.clone().slice([0..t, 0..half]).reshape([1, t, half, 1]);
        let pairs = x.reshape([b, t, half, 2]);
        let x0 = pairs.clone().slice([0..b, 0..t, 0..half, 0..1]);
        let x1 = pairs.slice([0..b, 0..t, 0..half, 1..2]);
        let r0 = x0.clone() * cos.clone() - x1.clone() * sin.clone();
        let r1 = x0 * sin + x1 * cos;
        Tensor::cat(vec![r0, r1], 3).reshape([b, t, width])
    }
}

/// Logits [b*t, vocab] for token IDs [b, t], every row starting at position 0.
pub fn forward(p: &Params, tokens: Tensor<2, Int>, rope: &Rope) -> Tensor<2> {
    let s = p.shape;
    let (dim, hidden, heads, kv_heads, head, kv) = (s.dim, s.hidden, s.heads, s.kv_heads, s.head(), s.kv());
    let [b, t] = tokens.dims();
    let n = b * t;
    let device = tokens.device();
    let mut x = p.emb.clone().select(0, tokens.reshape([n]));
    let rep = heads / kv_heads;
    let scale = 1.0 / (head as f64).sqrt();
    // Burn's tril_mask is true outside the lower triangle: exactly the future keys.
    let future: Tensor<4, Bool> = Tensor::<2, Bool>::tril_mask([t, t], 0, &device).reshape([1, 1, t, t]);
    for l in 0..s.layers {
        let h = rmsnorm(x.clone(), gain(&p.rms_att, l));
        let q = h.clone().matmul(layer(&p.wq, l, dim, dim)).reshape([b, t, dim]);
        let k = h.clone().matmul(layer(&p.wk, l, kv, dim)).reshape([b, t, kv]);
        let v = h.matmul(layer(&p.wv, l, kv, dim));
        let q = rope.apply(q).reshape([b, t, heads, head]).swap_dims(1, 2);
        let k = rope.apply(k).reshape([b, t, kv_heads, head]).swap_dims(1, 2);
        let v = v.reshape([b, t, kv_heads, head]).swap_dims(1, 2);
        // Query head h reads key/value head h / rep.
        let widen = |m: Tensor<4>| {
            m.unsqueeze_dim::<5>(2).repeat_dim(2, rep).reshape([b, heads, t, head])
        };
        let (k, v) = (widen(k), widen(v));
        let scores = q.matmul(k.swap_dims(2, 3)) * scale;
        let scores = scores.mask_fill(future.clone().expand([b, heads, t, t]), -1.0e9);
        let att = softmax(scores, 3).matmul(v).swap_dims(1, 2).reshape([n, dim]);
        x = x + att.matmul(layer(&p.wo, l, dim, dim));
        let h = rmsnorm(x.clone(), gain(&p.rms_ffn, l));
        let a = h.clone().matmul(layer(&p.w1, l, hidden, dim));
        let g = h.matmul(layer(&p.w3, l, hidden, dim));
        x = x + (silu(a) * g).matmul(layer(&p.w2, l, dim, hidden));
    }
    let xf = rmsnorm(x, p.rms_final.clone().reshape([1, dim]));
    xf.matmul(p.emb.clone().transpose())
}

/// Weighted negative log-likelihood: sum over rows of -w * log p(target).
/// The caller sets each target's weight; padding and context get 0.
pub fn loss(logits: Tensor<2>, targets: Tensor<1, Int>, weights: Tensor<1>) -> Tensor<1> {
    let n = targets.dims()[0];
    let logp = log_softmax(logits, 1).gather(1, targets.reshape([n, 1])).reshape([n]);
    (logp * weights).sum().neg()
}

#[cfg(test)]
mod tests {
    use crate::ckpt::Shape;

    #[test]
    fn shapes_match_the_checkpoint_families() {
        let other = Shape::parse("96,256,3,6,3", 128).unwrap();
        for s in [Shape::STOCK, other] {
            for (dims, (name, n)) in super::family_dims(&s).iter().zip(s.families().iter()) {
                assert_eq!(dims.iter().product::<usize>(), *n, "{name}");
            }
        }
    }
}
