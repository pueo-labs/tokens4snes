//! Hashed-bag MLP with masked softmax heads, trained in plain f32 on the
//! CPU, and its integer form (int8 or ternary weights, int8 activations,
//! i64 dense accumulators, fixed-point requantization).
//!
//! Layout: `e` is the bucket table [buckets][d]. The dense block `p`
//! holds W1 [h][d], b1 [h], W2 [h][h], b2 [h], Wh [o][h], bh [o], all
//! row-major [out][in], then the optional wide path Ws [o][d] from the
//! bucket sum straight to the heads, then the optional vote table
//! V [buckets][k] and vote biases [k]. A vote pair (absent, present) of
//! output logits is not computed by the MLP: absent is 0 and present is
//! its bias plus the largest vote of any active bucket, so one word's
//! evidence for a concept cannot be cancelled by other words.
use super::Rng;
use std::collections::BTreeMap;

/// One softmax head of the output: `len` logits at `off`, legal entries in
/// `mask` (bit j set when entry j is legal), and the target entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Head {
    pub off: u16,
    pub len: u8,
    pub mask: u32,
    pub target: u8,
}

/// Hashed feature bucket and the word-dropout group it belongs to
/// (`NO_GROUP` for features that are never dropped).
pub(crate) type Feat = (u32, u8);
pub(crate) const NO_GROUP: u8 = 0xff;

pub(crate) struct Sample {
    pub feats: Vec<Feat>,
    pub heads: Vec<Head>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Quant {
    Float,
    Int8,
    Ternary,
}

/// Optional parts beyond the MLP.
#[derive(Clone, Default)]
pub(crate) struct Extras {
    pub wide: bool,
    pub votes: Vec<(usize, usize)>,
    pub mix: bool,
    pub sum: bool,
}

#[derive(Clone)]
pub(crate) struct Net {
    pub d: usize,
    pub h: usize,
    pub o: usize,
    pub wide: bool,
    pub buckets: usize,
    /// (absent, present) output pairs decided by votes.
    pub votes: Vec<(usize, usize)>,
    /// Add the vote to the MLP's logits instead of replacing them.
    pub mix: bool,
    /// Pool votes by sum (a linear model per concept) instead of max.
    pub sum: bool,
    pub e: Vec<f32>,
    pub p: Vec<f32>,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn affine(w: &[f32], b: &[f32], x: &[f32], out: &mut [f32]) {
    for ((o, row), bias) in out.iter_mut().zip(w.chunks_exact(x.len())).zip(b) {
        *o = bias + dot(row, x);
    }
}

/// dW += dz x^T, db += dz, and dx = W^T dz when asked.
fn affine_back(w: &[f32], x: &[f32], dz: &[f32], dw: &mut [f32], db: &mut [f32], mut dx: Option<&mut [f32]>) {
    if let Some(dx) = dx.as_deref_mut() {
        dx.fill(0.0);
    }
    let n = x.len();
    for (((row, drow), &g), dbi) in w.chunks_exact(n).zip(dw.chunks_exact_mut(n)).zip(dz).zip(db.iter_mut()) {
        if g == 0.0 {
            continue;
        }
        *dbi += g;
        for (d, xi) in drow.iter_mut().zip(x) {
            *d += g * xi;
        }
        if let Some(dx) = dx.as_deref_mut() {
            for (d, wi) in dx.iter_mut().zip(row) {
                *d += g * wi;
            }
        }
    }
}

/// Masked softmax cross-entropy over every head. Writes dL/dlogit times
/// `scale` into `dlog` and returns the loss.
pub(crate) fn head_loss(logits: &[f32], heads: &[Head], dlog: &mut [f32], scale: f32) -> f32 {
    let mut loss = 0.0;
    for hd in heads {
        let off = usize::from(hd.off);
        let s = &logits[off..off + usize::from(hd.len)];
        let legal = |j: usize| hd.mask >> j & 1 == 1;
        let max = s.iter().enumerate().filter(|(j, _)| legal(*j)).map(|(_, v)| *v).fold(f32::MIN, f32::max);
        let z: f32 = s.iter().enumerate().filter(|(j, _)| legal(*j)).map(|(_, v)| (v - max).exp()).sum();
        let t = usize::from(hd.target);
        loss += max + z.ln() - s[t];
        for (j, v) in s.iter().enumerate() {
            if legal(j) {
                let p = (v - max).exp() / z;
                dlog[off + j] += scale * (p - if j == t { 1.0 } else { 0.0 });
            }
        }
    }
    loss
}

/// Per-row ternary weights: {-1, 0, +1} times the mean magnitude of the
/// kept weights, with the usual 0.7 mean-magnitude threshold.
pub(crate) fn ternary_row(row: &[f32]) -> (Vec<i8>, f32) {
    let mean = row.iter().map(|w| w.abs()).sum::<f32>() / row.len() as f32;
    let th = 0.7 * mean;
    let kept: Vec<f32> = row.iter().filter(|w| w.abs() > th).map(|w| w.abs()).collect();
    let alpha = if kept.is_empty() { 0.0 } else { kept.iter().sum::<f32>() / kept.len() as f32 };
    (row.iter().map(|&w| if w > th { 1 } else if w < -th { -1 } else { 0 }).collect(), alpha)
}

/// Per-row symmetric int8: scale = max |w| / 127.
pub(crate) fn int8_row(row: &[f32]) -> (Vec<i8>, f32) {
    let max = row.iter().fold(0f32, |m, w| m.max(w.abs()));
    let s = if max > 0.0 { max / 127.0 } else { 1.0 };
    (row.iter().map(|&w| (w / s).round().clamp(-127.0, 127.0) as i8).collect(), s)
}

/// Per-table int8 scale for the bucket table: sums of rows stay integer.
pub(crate) fn table_scale(e: &[f32]) -> f32 {
    let max = e.iter().fold(0f32, |m, w| m.max(w.abs()));
    if max > 0.0 { max / 127.0 } else { 1.0 }
}

/// Weights the forward pass uses: shadow weights, or their fake-quantized
/// copy during quantization-aware training (straight-through gradients).
struct View<'a> {
    e: &'a [f32],
    escale: Option<f32>,
    p: std::borrow::Cow<'a, [f32]>,
}

pub(crate) struct Acts {
    e: Vec<f32>,
    z1: Vec<f32>,
    a1: Vec<f32>,
    z2: Vec<f32>,
    a2: Vec<f32>,
    pub logits: Vec<f32>,
}

impl Net {
    pub fn new(buckets: usize, d: usize, h: usize, o: usize, x: Extras, seed: u64) -> Net {
        let Extras { wide, votes, mix, sum } = x;
        let mut r = Rng::new(seed ^ 0x006e_6574);
        let mut uni = |n: usize, a: f32| -> Vec<f32> { (0..n).map(|_| a * (2.0 * r.unit() as f32 - 1.0)).collect() };
        let e = uni(buckets * d, 0.1);
        let mut p = Vec::new();
        p.extend(uni(h * d, (6.0 / d as f32).sqrt()));
        p.extend(vec![0.0; h]);
        p.extend(uni(h * h, (6.0 / h as f32).sqrt()));
        p.extend(vec![0.0; h]);
        p.extend(uni(o * h, (3.0 / h as f32).sqrt()));
        p.extend(vec![0.0; o]);
        if wide {
            p.extend(vec![0.0; o * d]);
        }
        p.extend(vec![0.0; buckets * votes.len()]);
        p.extend(vec![-1.0; votes.len()]);
        Net { d, h, o, wide, buckets, votes, mix, sum, e, p }
    }

    fn sizes(&self) -> [usize; 9] {
        let ws = if self.wide { self.o * self.d } else { 0 };
        let k = self.votes.len();
        [self.h * self.d, self.h, self.h * self.h, self.h, self.o * self.h, self.o, ws, self.buckets * k, k]
    }

    fn split<'a>(&self, p: &'a [f32]) -> [&'a [f32]; 9] {
        let mut rest = p;
        self.sizes().map(|n| {
            let (a, b) = rest.split_at(n);
            rest = b;
            a
        })
    }

    pub fn params(&self) -> usize {
        self.e.len() + self.p.len()
    }

    pub fn acts(&self) -> Acts {
        Acts {
            e: vec![0.0; self.d],
            z1: vec![0.0; self.h],
            a1: vec![0.0; self.h],
            z2: vec![0.0; self.h],
            a2: vec![0.0; self.h],
            logits: vec![0.0; self.o],
        }
    }

    fn view(&self, q: Quant) -> View<'_> {
        if q == Quant::Float {
            return View { e: &self.e, escale: None, p: std::borrow::Cow::Borrowed(&self.p) };
        }
        let mut p = self.p.clone();
        let sizes = self.sizes();
        let mut at = 0;
        for (k, n) in sizes.iter().enumerate() {
            if k == 7 && *n > 0 {
                // The vote table is a lookup table: int8, one scale.
                let s = table_scale(&p[at..at + n]);
                p[at..at + n].iter_mut().for_each(|w| *w = (*w / s).round().clamp(-127.0, 127.0) * s);
            } else if k % 2 == 0 && k < 7 {
                let cols = if k == 0 || k == 6 { self.d } else { self.h };
                for row in p[at..at + n].chunks_exact_mut(cols) {
                    let (w, s) = if q == Quant::Ternary { ternary_row(row) } else { int8_row(row) };
                    for (x, qv) in row.iter_mut().zip(w) {
                        *x = f32::from(qv) * s;
                    }
                }
            }
            at += n;
        }
        View { e: &self.e, escale: Some(table_scale(&self.e)), p: std::borrow::Cow::Owned(p) }
    }

    fn fwd(&self, v: &View, feats: &[u32], a: &mut Acts) {
        a.e.fill(0.0);
        for &f in feats {
            let row = &v.e[f as usize * self.d..(f as usize + 1) * self.d];
            match v.escale {
                None => a.e.iter_mut().zip(row).for_each(|(x, w)| *x += w),
                Some(s) => a.e.iter_mut().zip(row).for_each(|(x, w)| *x += (w / s).round().clamp(-127.0, 127.0) * s),
            }
        }
        let [w1, b1, w2, b2, wh, bh, ws, vt, vb] = self.split(&v.p);
        affine(w1, b1, &a.e, &mut a.z1);
        a.a1.iter_mut().zip(&a.z1).for_each(|(o, z)| *o = z.max(0.0));
        affine(w2, b2, &a.a1, &mut a.z2);
        a.a2.iter_mut().zip(&a.z2).for_each(|(o, z)| *o = z.max(0.0));
        affine(wh, bh, &a.a2, &mut a.logits);
        for (o, row) in a.logits.iter_mut().zip(ws.chunks_exact(self.d)) {
            *o += dot(row, &a.e);
        }
        let k = self.votes.len();
        for (j, &(absent, present)) in self.votes.iter().enumerate() {
            let votes = feats.iter().map(|&f| vt[f as usize * k + j]);
            let best = if self.sum { votes.sum() } else { votes.fold(f32::MIN, f32::max) };
            let vote = vb[j] + if feats.is_empty() { 0.0 } else { best };
            if self.mix {
                a.logits[present] += vote;
            } else {
                a.logits[absent] = 0.0;
                a.logits[present] = vote;
            }
        }
    }

    /// Logits for many inputs, in parallel, under a weight format.
    pub fn logits(&self, inputs: &[Vec<u32>], q: Quant, threads: usize) -> Vec<Vec<f32>> {
        let v = self.view(q);
        let chunk = inputs.len().div_ceil(threads.max(1)).max(1);
        std::thread::scope(|s| {
            let jobs: Vec<_> = inputs
                .chunks(chunk)
                .map(|part| {
                    let v = &v;
                    s.spawn(move || {
                        let mut a = self.acts();
                        part.iter()
                            .map(|f| {
                                self.fwd(v, f, &mut a);
                                a.logits.clone()
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        })
    }
}

pub(crate) struct TrainCfg {
    pub epochs: usize,
    pub batch: usize,
    pub lr: f32,
    pub threads: usize,
    pub seed: u64,
    pub dropout: f64,
    pub quant: Quant,
}

struct Grads {
    p: Vec<f32>,
    rows: BTreeMap<u32, Vec<f32>>,
    loss: f64,
}

fn drop_word(seed: u64, epoch: usize, idx: usize, group: u8, p: f64) -> bool {
    if group == NO_GROUP || p <= 0.0 {
        return false;
    }
    let mut r = Rng::new(seed ^ ((epoch as u64) << 40) ^ ((idx as u64) << 8) ^ u64::from(group));
    r.unit() < p
}

impl Net {
    fn grads(&self, v: &View, samples: &[Sample], idx: &[usize], epoch: usize, cfg: &TrainCfg, scale: f32) -> Grads {
        let mut g = Grads { p: vec![0.0; self.p.len()], rows: BTreeMap::new(), loss: 0.0 };
        let mut a = self.acts();
        let mut dlog = vec![0.0; self.o];
        let mut da2 = vec![0.0; self.h];
        let mut da1 = vec![0.0; self.h];
        let mut de = vec![0.0; self.d];
        let [w1, _, w2, _, wh, _, ws, vt, _] = self.split(&v.p);
        let mut feats = Vec::new();
        for &i in idx {
            let s = &samples[i];
            feats.clear();
            feats.extend(s.feats.iter().filter(|f| !drop_word(cfg.seed, epoch, i, f.1, cfg.dropout)).map(|f| f.0));
            self.fwd(v, &feats, &mut a);
            dlog.fill(0.0);
            g.loss += f64::from(head_loss(&a.logits, &s.heads, &mut dlog, scale));
            let sizes = self.sizes();
            let (gw1, rest) = g.p.split_at_mut(sizes[0]);
            let (gb1, rest) = rest.split_at_mut(sizes[1]);
            let (gw2, rest) = rest.split_at_mut(sizes[2]);
            let (gb2, rest) = rest.split_at_mut(sizes[3]);
            let (gwh, rest) = rest.split_at_mut(sizes[4]);
            let (gbh, rest) = rest.split_at_mut(sizes[5]);
            let (gws, rest) = rest.split_at_mut(sizes[6]);
            let (gvt, gvb) = rest.split_at_mut(sizes[7]);
            let k = self.votes.len();
            for (j, &(absent, present)) in self.votes.iter().enumerate() {
                let gr = dlog[present];
                if !self.mix {
                    dlog[absent] = 0.0;
                    dlog[present] = 0.0;
                }
                gvb[j] += gr;
                if self.sum {
                    for &f in &feats {
                        gvt[f as usize * k + j] += gr;
                    }
                } else if gr != 0.0 && !feats.is_empty() {
                    // Hard max forward, softmax-weighted gradient back
                    // (straight-through), so votes do not lock onto the
                    // first bucket that happened to win.
                    let at = |f: u32| f as usize * k + j;
                    let m = feats.iter().map(|&f| vt[at(f)]).fold(f32::MIN, f32::max);
                    let z: f32 = feats.iter().map(|&f| (vt[at(f)] - m).exp()).sum();
                    for &f in &feats {
                        gvt[at(f)] += gr * (vt[at(f)] - m).exp() / z;
                    }
                }
            }
            affine_back(wh, &a.a2, &dlog, gwh, gbh, Some(&mut da2));
            da2.iter_mut().zip(&a.z2).for_each(|(d, z)| if *z <= 0.0 { *d = 0.0 });
            affine_back(w2, &a.a1, &da2, gw2, gb2, Some(&mut da1));
            da1.iter_mut().zip(&a.z1).for_each(|(d, z)| if *z <= 0.0 { *d = 0.0 });
            affine_back(w1, &a.e, &da1, gw1, gb1, Some(&mut de));
            for ((row, grow), &g) in ws.chunks_exact(self.d).zip(gws.chunks_exact_mut(self.d)).zip(&dlog) {
                if g != 0.0 {
                    grow.iter_mut().zip(&a.e).for_each(|(w, x)| *w += g * x);
                    de.iter_mut().zip(row).for_each(|(d, w)| *d += g * w);
                }
            }
            for &f in &feats {
                let row = g.rows.entry(f).or_insert_with(|| vec![0.0; self.d]);
                row.iter_mut().zip(&de).for_each(|(r, d)| *r += d);
            }
        }
        g
    }

    /// Adam with lazy updates of the touched bucket rows, cosine decay to
    /// 5 percent after a short warm-up. Batches are split into fixed
    /// contiguous parts per thread and reduced in thread order, so a run
    /// is deterministic for a given seed and thread count.
    pub fn train(&mut self, samples: &[Sample], cfg: &TrainCfg, mut log: impl FnMut(usize, f64)) {
        let (mut m, mut vv) = (vec![0f32; self.p.len()], vec![0f32; self.p.len()]);
        let (mut me, mut ve) = (vec![0f32; self.e.len()], vec![0f32; self.e.len()]);
        let steps_per = samples.len().div_ceil(cfg.batch);
        let total = (steps_per * cfg.epochs).max(1);
        let warm = 200.min(total / 10).max(1);
        let (b1, b2, eps) = (0.9f32, 0.999f32, 1e-8f32);
        let mut t = 0usize;
        let mut order: Vec<usize> = (0..samples.len()).collect();
        for epoch in 0..cfg.epochs {
            let mut r = Rng::new(cfg.seed ^ 0x5eed ^ ((epoch as u64) << 32));
            for i in (1..order.len()).rev() {
                order.swap(i, r.below(i + 1));
            }
            let mut loss = 0.0;
            for batch in order.chunks(cfg.batch) {
                t += 1;
                let frac = t as f32 / total as f32;
                let lr = if t < warm {
                    cfg.lr * t as f32 / warm as f32
                } else {
                    cfg.lr * (0.05 + 0.95 * 0.5 * (1.0 + (std::f32::consts::PI * frac).cos()))
                };
                let scale = 1.0 / batch.len() as f32;
                let v = self.view(cfg.quant);
                let part = batch.len().div_ceil(cfg.threads.max(1)).max(1);
                let grads: Vec<Grads> = std::thread::scope(|s| {
                    let jobs: Vec<_> = batch
                        .chunks(part)
                        .map(|idx| {
                            let v = &v;
                            let net = &*self;
                            s.spawn(move || net.grads(v, samples, idx, epoch, cfg, scale))
                        })
                        .collect();
                    jobs.into_iter().map(|j| j.join().unwrap()).collect()
                });
                drop(v);
                let mut gp = vec![0f32; self.p.len()];
                let mut rows: BTreeMap<u32, Vec<f32>> = BTreeMap::new();
                for g in grads {
                    loss += g.loss;
                    gp.iter_mut().zip(&g.p).for_each(|(a, b)| *a += b);
                    for (k, row) in g.rows {
                        match rows.get_mut(&k) {
                            Some(acc) => acc.iter_mut().zip(&row).for_each(|(a, b)| *a += b),
                            None => {
                                rows.insert(k, row);
                            }
                        }
                    }
                }
                let c1 = 1.0 - b1.powi(t as i32);
                let c2 = 1.0 - b2.powi(t as i32);
                let step = |p: &mut f32, g: f32, m: &mut f32, v: &mut f32| {
                    *m = b1 * *m + (1.0 - b1) * g;
                    *v = b2 * *v + (1.0 - b2) * g * g;
                    *p -= lr * (*m / c1) / ((*v / c2).sqrt() + eps);
                };
                for (((p, g), m), v) in self.p.iter_mut().zip(&gp).zip(m.iter_mut()).zip(vv.iter_mut()) {
                    step(p, *g, m, v);
                }
                for (k, row) in rows {
                    let at = k as usize * self.d;
                    let span = at..at + self.d;
                    for (((p, g), m), v) in
                        self.e[span.clone()].iter_mut().zip(&row).zip(me[span.clone()].iter_mut()).zip(ve[span].iter_mut())
                    {
                        step(p, *g, m, v);
                    }
                }
            }
            log(epoch, loss / samples.len() as f64);
        }
    }
}

/// One integer layer: int8 (or ternary) weights, per-row real scale, bias
/// in accumulator units and a Q16 requantization multiplier.
pub(crate) struct IntLayer {
    pub w: Vec<i8>,
    pub scale: Vec<f32>,
    pub bias: Vec<i32>,
    pub mult: Vec<i64>,
    pub cols: usize,
}

impl IntLayer {
    fn new(w: &[f32], b: &[f32], cols: usize, in_scale: f32, q: Quant) -> IntLayer {
        let (mut qw, mut scale, mut bias) = (Vec::new(), Vec::new(), Vec::new());
        for (row, &bv) in w.chunks_exact(cols).zip(b) {
            let (r, s) = if q == Quant::Ternary { ternary_row(row) } else { int8_row(row) };
            let s = s.max(1e-12);
            qw.extend(r);
            scale.push(s);
            bias.push((bv / (s * in_scale)).round() as i32);
        }
        IntLayer { w: qw, scale, bias, mult: Vec::new(), cols }
    }

    fn acc(&self, x: &[i32], out: &mut [i64]) {
        for ((o, row), b) in out.iter_mut().zip(self.w.chunks_exact(self.cols)).zip(&self.bias) {
            *o = i64::from(*b) + row.iter().zip(x).map(|(w, x)| i64::from(*w) * i64::from(*x)).sum::<i64>();
        }
    }

    /// Requantize ReLU outputs into 0..=127.
    fn requant(&self, acc: &[i64], out: &mut [i32]) {
        for ((o, a), m) in out.iter_mut().zip(acc).zip(&self.mult) {
            *o = ((a.max(&0) * m + (1 << 15)) >> 16).min(127) as i32;
        }
    }

    pub fn nonzero(&self) -> usize {
        self.w.iter().filter(|w| **w != 0).count()
    }
}

/// The whole planner in integers. Logits come out as Q24 fixed point.
pub(crate) struct IntNet {
    pub q: Quant,
    pub d: usize,
    pub h: usize,
    pub o: usize,
    pub e: Vec<i8>,
    pub escale: f32,
    pub l1: IntLayer,
    pub l2: IntLayer,
    pub lh: IntLayer,
    /// Wide path from the bucket sum to the heads (no rows when absent).
    pub ls: IntLayer,
    pub votes: Vec<(usize, usize)>,
    pub mix: bool,
    pub sum: bool,
    pub vt: Vec<i8>,
    pub vbias: Vec<i32>,
    pub vmult: i64,
}

impl IntNet {
    /// Quantize, then calibrate the two activation scales on `calib`.
    pub fn new(net: &Net, q: Quant, calib: &[Vec<u32>]) -> IntNet {
        let escale = table_scale(&net.e);
        let e = net.e.iter().map(|&w| (w / escale).round().clamp(-127.0, 127.0) as i8).collect();
        let [w1, b1, w2, b2, wh, bh, ws, vt, vb] = net.split(&net.p);
        let vscale = table_scale(vt);
        let mut n = IntNet {
            q,
            d: net.d,
            h: net.h,
            o: net.o,
            e,
            escale,
            l1: IntLayer::new(w1, b1, net.d, escale, q),
            l2: IntLayer::new(w2, b2, net.h, 1.0, q),
            lh: IntLayer::new(wh, bh, net.h, 1.0, q),
            ls: IntLayer::new(ws, &vec![0.0; ws.len() / net.d], net.d, escale, q),
            votes: net.votes.clone(),
            mix: net.mix,
            sum: net.sum,
            vt: vt.iter().map(|&w| (w / vscale).round().clamp(-127.0, 127.0) as i8).collect(),
            vbias: vb.iter().map(|&b| (b / vscale).round() as i32).collect(),
            vmult: (f64::from(vscale) * 16_777_216.0).round() as i64,
        };
        // Layer 1 output scale from the calibration maximum.
        let mut acc = vec![0i64; n.h];
        let mut max1 = 0f32;
        for f in calib {
            n.l1.acc(&n.embed(f), &mut acc);
            for (a, s) in acc.iter().zip(&n.l1.scale) {
                max1 = max1.max(*a as f32 * s * escale);
            }
        }
        let t1 = (max1 / 127.0).max(1e-9);
        n.l1.mult = n.l1.scale.iter().map(|s| (f64::from(s * escale / t1) * 65536.0).round() as i64).collect();
        n.l2 = IntLayer::new(w2, b2, net.h, t1, q);
        let mut x1 = vec![0i32; n.h];
        let mut max2 = 0f32;
        for f in calib {
            n.l1.acc(&n.embed(f), &mut acc);
            n.l1.requant(&acc, &mut x1);
            n.l2.acc(&x1, &mut acc);
            for (a, s) in acc.iter().zip(&n.l2.scale) {
                max2 = max2.max(*a as f32 * s * t1);
            }
        }
        let t2 = (max2 / 127.0).max(1e-9);
        n.l2.mult = n.l2.scale.iter().map(|s| (f64::from(s * t1 / t2) * 65536.0).round() as i64).collect();
        n.lh = IntLayer::new(wh, bh, net.h, t2, q);
        n.lh.mult = n.lh.scale.iter().map(|s| (f64::from(s * t2) * 16_777_216.0).round() as i64).collect();
        n.ls.mult = n.ls.scale.iter().map(|s| (f64::from(s * escale) * 16_777_216.0).round() as i64).collect();
        n
    }

    fn embed(&self, feats: &[u32]) -> Vec<i32> {
        let mut x = vec![0i32; self.d];
        for &f in feats {
            let row = &self.e[f as usize * self.d..(f as usize + 1) * self.d];
            x.iter_mut().zip(row).for_each(|(a, w)| *a += i32::from(*w));
        }
        x
    }

    /// Q24 logits as f64 (exact: every value is below 2^53).
    pub fn logits(&self, feats: &[u32]) -> Vec<f64> {
        let x0 = self.embed(feats);
        let mut acc = vec![0i64; self.h];
        let mut x1 = vec![0i32; self.h];
        let mut x2 = vec![0i32; self.h];
        self.l1.acc(&x0, &mut acc);
        self.l1.requant(&acc, &mut x1);
        self.l2.acc(&x1, &mut acc);
        self.l2.requant(&acc, &mut x2);
        let mut out = vec![0i64; self.o];
        self.lh.acc(&x2, &mut out);
        let mut wide = vec![0i64; self.ls.bias.len()];
        self.ls.acc(&x0, &mut wide);
        let mut logits: Vec<f64> = out.iter().zip(&self.lh.mult).map(|(a, m)| (a * m) as f64).collect();
        for ((l, a), m) in logits.iter_mut().zip(&wide).zip(&self.ls.mult) {
            *l += (a * m) as f64;
        }
        let k = self.votes.len();
        for (j, &(absent, present)) in self.votes.iter().enumerate() {
            let votes = feats.iter().map(|&f| i32::from(self.vt[f as usize * k + j]));
            let best = if self.sum { votes.sum() } else { votes.max().unwrap_or(0) };
            let vote = (i64::from(self.vbias[j] + best) * self.vmult) as f64;
            if self.mix {
                logits[present] += vote;
            } else {
                logits[absent] = 0.0;
                logits[present] = vote;
            }
        }
        logits
    }

    /// Match tensors() without allocating another copy. Both exports store
    /// one byte per weight. Only dense ternary weights could be packed.
    pub fn storage_report(&self) -> String {
        use std::mem::size_of_val;
        let tables = self.e.len()
            + size_of_val(&self.escale)
            + self.vt.len()
            + size_of_val(self.vbias.as_slice())
            + size_of_val(&self.vmult);
        let layers = [&self.l1, &self.l2, &self.lh, &self.ls];
        let metadata: usize =
            layers.iter().map(|l| size_of_val(l.bias.as_slice()) + size_of_val(l.mult.as_slice())).sum();
        let dense = metadata + layers.iter().map(|l| l.w.len()).sum::<usize>();
        let mut report = format!("unpacked tensor payload {} B (tables {tables} B, dense {dense} B)", tables + dense);
        if self.q == Quant::Ternary {
            // Every row starts on a fresh byte, including the wide path.
            let [p3, p4, p5] = [3, 4, 5].map(|group| {
                tables + metadata + layers.iter().map(|l| l.bias.len() * l.cols.div_ceil(group)).sum::<usize>()
            });
            report.push_str(&format!(
                ", estimated row-packed totals at 3/4/5 trits per byte {p3}/{p4}/{p5} B (5 experimental)"
            ));
        }
        report
    }

    /// Multiply-accumulates per caption with `nfeat` active buckets
    /// (bucket sums are adds; ternary layers are adds and subtracts).
    pub fn macs(&self, nfeat: usize) -> (usize, usize) {
        (nfeat * self.d, self.l1.w.len() + self.l2.w.len() + self.lh.w.len() + self.ls.w.len())
    }

    /// Canonical little-endian tensors, for a digest and an out-of-tree
    /// export: (name, bytes).
    pub fn tensors(&self) -> Vec<(String, Vec<u8>)> {
        let mut v = vec![
            ("embed.i8".to_string(), self.e.iter().map(|&x| x as u8).collect()),
            ("embed.scale.f32".to_string(), self.escale.to_le_bytes().to_vec()),
            ("votes.i8".to_string(), self.vt.iter().map(|&x| x as u8).collect()),
            ("votes.bias.i32".to_string(), self.vbias.iter().flat_map(|b| b.to_le_bytes()).collect()),
            ("votes.mult.i64".to_string(), self.vmult.to_le_bytes().to_vec()),
        ];
        for (name, l) in [("l1", &self.l1), ("l2", &self.l2), ("head", &self.lh), ("wide", &self.ls)] {
            v.push((format!("{name}.w.i8"), l.w.iter().map(|&x| x as u8).collect()));
            v.push((format!("{name}.bias.i32"), l.bias.iter().flat_map(|b| b.to_le_bytes()).collect()));
            v.push((format!("{name}.mult.i64"), l.mult.iter().flat_map(|b| b.to_le_bytes()).collect()));
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_match_unpacked_exports_and_charge_each_row_tail() {
        for wide in [false, true] {
            let votes = if wide { vec![(2, 3)] } else { vec![] };
            let net = Net::new(7, 7, 5, 4, Extras { wide, votes, ..Extras::default() }, 3);
            for q in [Quant::Int8, Quant::Ternary] {
                let int = IntNet::new(&net, q, &[vec![0, 3]]);
                let bytes = int.tensors().iter().map(|(_, data)| data.len()).sum::<usize>();
                let report = int.storage_report();
                assert!(report.starts_with(&format!("unpacked tensor payload {bytes} B ")));
                assert_eq!(report.contains("row-packed"), q == Quant::Ternary);
                if wide {
                    // 72 table bytes, 18 rows of 12 B each, 108 unpacked weights.
                    assert_eq!(bytes, 396);
                    // Padded weights occupy 45, 36 or 27 B respectively.
                    if q == Quant::Ternary {
                        assert!(report.contains("333/324/315 B"));
                    }
                } else {
                    // With no votes the scalar multiplier is still exported.
                    assert_eq!(bytes, 309);
                    if q == Quant::Ternary {
                        assert!(report.contains("262/257/248 B"));
                    }
                }
            }
        }
    }

    #[test]
    fn int8_round_trip_is_within_half_a_step() {
        let mut r = Rng::new(7);
        let row: Vec<f32> = (0..97).map(|_| (r.unit() as f32 - 0.5) * 3.0).collect();
        let (q, s) = int8_row(&row);
        for (w, qv) in row.iter().zip(&q) {
            assert!((w - f32::from(*qv) * s).abs() <= s / 2.0 + 1e-6);
        }
        // Requantizing the dequantized row gives the same codes.
        let back: Vec<f32> = q.iter().map(|&x| f32::from(x) * s).collect();
        assert_eq!(int8_row(&back).0, q);
    }

    #[test]
    fn ternary_round_trip_is_stable() {
        let mut r = Rng::new(9);
        let row: Vec<f32> = (0..64).map(|_| r.unit() as f32 - 0.5).collect();
        let (q, a) = ternary_row(&row);
        assert!(q.iter().all(|x| (-1..=1).contains(x)) && a > 0.0);
        let back: Vec<f32> = q.iter().map(|&x| f32::from(x) * a).collect();
        let (q2, a2) = ternary_row(&back);
        assert_eq!(q, q2);
        assert!((a - a2).abs() < 1e-6);
    }

    #[test]
    fn masked_loss_gradient_matches_finite_difference() {
        let heads = [Head { off: 1, len: 4, mask: 0b1011, target: 3 }];
        let logits = [0.3f32, 0.1, -0.4, 0.9, 2.0];
        let mut d = [0f32; 5];
        let base = head_loss(&logits, &heads, &mut d, 1.0);
        assert_eq!(d[3], 0.0, "an illegal entry gets no gradient");
        for k in [1usize, 2, 4] {
            let mut l = logits;
            l[k] += 1e-3;
            let mut sink = [0f32; 5];
            let num = (head_loss(&l, &heads, &mut sink, 1.0) - base) / 1e-3;
            assert!((num - d[k]).abs() < 2e-3, "logit {k}: {num} vs {}", d[k]);
        }
    }

    #[test]
    fn integer_logits_follow_the_float_net() {
        let mut net = Net::new(64, 8, 16, 6, Extras { wide: true, votes: vec![(4, 5)], ..Extras::default() }, 3);
        let mut r = Rng::new(5);
        net.p.iter_mut().rev().take(6 * 8 + 64 + 1).for_each(|w| *w = r.unit() as f32 - 0.5);
        let calib: Vec<Vec<u32>> = (0..32).map(|i| vec![i % 64, (i * 7 + 3) % 64]).collect();
        let int = IntNet::new(&net, Quant::Int8, &calib);
        let float = net.logits(&calib, Quant::Float, 2);
        let mut agree = 0;
        for (f, fl) in calib.iter().zip(&float) {
            let il = int.logits(f);
            let am = |v: &[f64]| (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap();
            let fl64: Vec<f64> = fl.iter().map(|&x| f64::from(x)).collect();
            agree += usize::from(am(&il) == am(&fl64));
        }
        assert!(agree >= 28, "integer argmax agreed on {agree} of 32");
    }
}
