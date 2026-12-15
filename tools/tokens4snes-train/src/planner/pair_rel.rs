//! Bounded integer pairwise source-target relation scorer (#73).
//!
//! Scores every legal directed pair `(source, target)` over relation classes
//! `{0=NONE, 1=ON, 2=BY, 3=IN, 4=UNDER}` using caption-anchored directional
//! span features and quantized base-planner margins. Trained strictly on
//! `data.train` and evaluated in exact integer arithmetic (`i8` weights, `i64`
//! accumulators, `i128` margins) with a fixed payload under 3 KiB.

use super::{
    ARTICLES, Example, Featurizer, IntNet, Layout, NCON, NO_TARGET, Plan, Rng, decode, fnv, rel_ok,
    relations, set_near,
};
use std::collections::HashMap;

pub(super) const PAIR_BUCKETS: usize = 512;
pub(super) const DENSE_FEATS: usize = 12;
const CLASSES: usize = 5;

/// Extracted directional features for one legal ordered pair `(source, target)`.
#[derive(Clone, Debug)]
struct PairFeatures {
    sparse: Vec<u16>,
    dense: [i8; DENSE_FEATS],
    legal_mask: u8,
}

/// Float parameters during training.
struct PairNetFloat {
    w_sparse: Vec<f32>, // [CLASSES][PAIR_BUCKETS]
    w_dense: Vec<f32>,  // [CLASSES][DENSE_FEATS]
    bias: [f32; CLASSES],
}

/// Quantized integer pairwise scorer (`2,680` bytes total payload).
pub(crate) struct IntPairRel {
    pub w_sparse: Vec<i8>, // [CLASSES * PAIR_BUCKETS] = 2,560 B
    pub w_dense: Vec<i8>,  // [CLASSES * DENSE_FEATS]  =    60 B
    pub bias: [i32; CLASSES],
    pub mult: [i64; CLASSES],
    /// Fallback word-to-concept vote table when the base planner has no `--votes`.
    fallback_votes: HashMap<String, u8>,
}

impl IntPairRel {
    pub fn payload_bytes(&self) -> usize {
        self.w_sparse.len()
            + self.w_dense.len()
            + std::mem::size_of_val(&self.bias)
            + std::mem::size_of_val(&self.mult)
    }

    pub fn tensors(&self) -> Vec<(String, Vec<u8>)> {
        vec![
            (
                "pair_rel.sparse.i8".to_string(),
                self.w_sparse.iter().map(|&x| x as u8).collect(),
            ),
            (
                "pair_rel.dense.i8".to_string(),
                self.w_dense.iter().map(|&x| x as u8).collect(),
            ),
            (
                "pair_rel.bias.i32".to_string(),
                self.bias.iter().flat_map(|b| b.to_le_bytes()).collect(),
            ),
            (
                "pair_rel.mult.i64".to_string(),
                self.mult.iter().flat_map(|m| m.to_le_bytes()).collect(),
            ),
        ]
    }

    /// Integer Q24 logits `[NONE, ON, BY, IN, UNDER]` for one `(source, target)` pair.
    fn score_pair(&self, pf: &PairFeatures) -> [i128; CLASSES] {
        let mut out = [0i128; CLASSES];
        for (c, slot) in out.iter_mut().enumerate() {
            let mut acc = i64::from(self.bias[c]);
            let s_row = &self.w_sparse[c * PAIR_BUCKETS..(c + 1) * PAIR_BUCKETS];
            for &b in &pf.sparse {
                acc += i64::from(s_row[usize::from(b)]);
            }
            let d_row = &self.w_dense[c * DENSE_FEATS..(c + 1) * DENSE_FEATS];
            for (&w, &x) in d_row.iter().zip(&pf.dense) {
                acc += i64::from(w) * i64::from(x);
            }
            *slot = i128::from(acc) * i128::from(self.mult[c]);
        }
        out
    }

    /// Decode relations for an existing base plan's subjects using integer pairwise scores.
    /// Returns `(pairwise_greedy, pairwise_constrained)` keeping subjects/counts/kit/time/gallery fixed.
    pub fn decode_plan(
        &self,
        text: &str,
        feat: &Featurizer,
        base: &IntNet,
        base_logits: &[f64],
        layout: Layout,
    ) -> (Plan, Plan) {
        let mut greedy = decode(base_logits, layout);
        for e in &mut greedy.ents {
            e.rel = 0;
            e.target = NO_TARGET;
            e.near = false;
        }
        let present: Vec<u8> = greedy.ents.iter().map(|e| e.concept).collect();
        let words = content_words(text);
        let positions = localize_concepts(&words, &present, feat, base, &self.fallback_votes);

        // Score every legal directed (source_idx, target_concept, rel) triple.
        let mut best_per_src: Vec<(i128, usize, u8, u8)> = Vec::new();
        for (s_idx, &s) in present.iter().enumerate() {
            let mut best: Option<(i128, u8, u8)> = None;
            for &t in &present {
                if s == t {
                    continue;
                }
                let mask = legal_rel_mask(s, t);
                if mask == 0 {
                    continue;
                }
                let pf = extract_pair_features(
                    &words,
                    &positions,
                    s,
                    t,
                    mask,
                    base_logits,
                    layout,
                    &present,
                    s_idx,
                );
                let scores = self.score_pair(&pf);
                for r in 1..CLASSES as u8 {
                    if (mask >> r) & 1 == 0 {
                        continue;
                    }
                    let margin = scores[usize::from(r)] - scores[0];
                    if margin > 0
                        && best.is_none_or(|(bm, br, bt)| {
                            margin > bm || (margin == bm && (r, t) < (br, bt))
                        })
                    {
                        best = Some((margin, r, t));
                    }
                }
            }
            if let Some((margin, r, t)) = best {
                best_per_src.push((margin, s_idx, r, t));
            }
        }

        best_per_src.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut accepted = 0u8;
        for &(_, s_idx, r, t) in &best_per_src {
            let c = greedy.ents[s_idx].concept;
            let chained = greedy.ents.iter().any(|e| e.rel != 0 && e.target == c)
                || greedy.ents.iter().any(|e| e.concept == t && e.rel != 0);
            if !chained {
                greedy.ents[s_idx].rel = r;
                greedy.ents[s_idx].target = t;
                accepted |= 1 << s_idx;
            }
        }

        let mut constrained = greedy.clone();
        let selected = relations::select(
            &greedy,
            best_per_src.iter().map(|&(m, s, _, t)| (m, s, t)),
            accepted,
        );
        for e in &mut constrained.ents {
            e.rel = 0;
            e.target = NO_TARGET;
            e.near = false;
        }
        for &(_, s_idx, r, t) in &best_per_src {
            if selected & (1 << s_idx) != 0 {
                constrained.ents[s_idx].rel = r;
                constrained.ents[s_idx].target = t;
            }
        }

        set_near(&mut greedy, base_logits, layout);
        set_near(&mut constrained, base_logits, layout);
        (greedy, constrained)
    }
}

fn content_words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .filter(|w| !ARTICLES.contains(w))
        .collect()
}

fn legal_rel_mask(s: u8, t: u8) -> u8 {
    let mut m = 0u8;
    for r in 1..CLASSES as u8 {
        if rel_ok(r, s, t) {
            m |= 1 << r;
        }
    }
    m
}

/// Build a training-only word-to-concept lookup by co-occurrence counts when `--votes` is disabled.
fn train_fallback_votes(train: &[Example]) -> HashMap<String, u8> {
    let mut counts: HashMap<String, [u32; NCON]> = HashMap::new();
    let mut word_total: HashMap<String, u32> = HashMap::new();
    for ex in train {
        let mut seen_words = std::collections::HashSet::new();
        for w in content_words(&ex.text) {
            if seen_words.insert(w) {
                *word_total.entry(w.to_string()).or_insert(0) += 1;
                let entry = counts.entry(w.to_string()).or_insert([0; NCON]);
                for e in &ex.plan.ents {
                    entry[usize::from(e.concept)] += 1;
                }
            }
        }
    }
    let mut best = HashMap::new();
    for (w, arr) in counts {
        let tot = word_total[&w];
        if tot < 3 {
            continue;
        }
        if let Some((c, &cnt)) = arr.iter().enumerate().max_by_key(|&(_, v)| *v)
            && cnt * 10 >= tot * 6
        {
            best.insert(w, c as u8);
        }
    }
    best
}

/// Locate each present concept in the caption using the base planner's learned presence votes
/// (plus the featurizer's class map), without peeking at test labels.
fn localize_concepts(
    words: &[&str],
    present: &[u8],
    feat: &Featurizer,
    base: &IntNet,
    fallback: &HashMap<String, u8>,
) -> [Option<usize>; NCON] {
    let mut pos = [None; NCON];
    let has_votes = base.votes.len() == NCON && !base.vt.is_empty();
    for &c in present {
        let ci = usize::from(c);
        let mut best: Option<(i32, usize)> = None;
        for (i, &w) in words.iter().enumerate() {
            let score = if has_votes {
                let b_u = (fnv(b'U', &[w]) % feat.buckets) as usize;
                let mut v = i32::from(base.vt[b_u * NCON + ci]);
                if let Some(&mapped) = feat.classes.get(w) {
                    let tok = format!("#{mapped}");
                    let b_c = (fnv(b'C', &[tok.as_str()]) % feat.buckets) as usize;
                    v = v.max(i32::from(base.vt[b_c * NCON + ci]));
                    if mapped == c {
                        v += 64;
                    }
                }
                v
            } else if feat.classes.get(w).copied() == Some(c)
                || fallback.get(w).copied() == Some(c)
            {
                64
            } else {
                0
            };
            if score > 0 && best.is_none_or(|(bs, _)| score > bs) {
                best = Some((score, i));
            }
        }
        if let Some((_, i)) = best {
            pos[ci] = Some(i);
        }
    }
    pos
}

fn quant_margin(delta: f64, scale: f64) -> i8 {
    if scale <= 0.0 {
        return 0;
    }
    ((delta / scale) * 4.0).round().clamp(-4.0, 4.0) as i8
}

#[allow(clippy::too_many_arguments)]
fn extract_pair_features(
    words: &[&str],
    positions: &[Option<usize>; NCON],
    s: u8,
    t: u8,
    legal_mask: u8,
    base_logits: &[f64],
    layout: Layout,
    present: &[u8],
    s_idx: usize,
) -> PairFeatures {
    let mut sparse = vec![0u16]; // intercept
    let mut push = |h: u32| sparse.push((h as usize % PAIR_BUCKETS) as u16);

    let ps = positions[usize::from(s)];
    let pt = positions[usize::from(t)];

    let mut order_sign = 0i8;
    let mut interv_feat = 0i8;

    match (ps, pt) {
        (Some(is), Some(it)) if is != it => {
            let forward = is < it;
            let dir = if forward { b'F' } else { b'R' };
            order_sign = if forward { 2 } else { -2 };
            let (lo, hi) = if forward { (is, it) } else { (it, is) };
            let dist = (hi - lo).min(6) as u8;
            let mut interv = 0u8;
            for &other in present {
                if other == s || other == t {
                    continue;
                }
                if let Some(po) = positions[usize::from(other)]
                    && po > lo
                    && po < hi
                {
                    interv = interv.saturating_add(1).min(2);
                }
            }
            interv_feat = match interv {
                0 => 2,
                1 => -1,
                _ => -3,
            };
            let db = [dist + b'0'];
            let ib = [interv + b'0'];
            let d_str = std::str::from_utf8(&db).unwrap();
            let i_str = std::str::from_utf8(&ib).unwrap();
            push(fnv(dir, &["D", d_str]));
            push(fnv(dir, &["I", i_str]));
            push(fnv(dir, &["J", d_str, i_str]));

            // Words strictly between lo and hi.
            let mid = &words[lo + 1..hi];
            let has_and = mid.contains(&"AND");
            let has_with = mid.contains(&"WITH");
            if has_and {
                push(fnv(dir, &["C", "AND", i_str]));
            }
            if has_with {
                push(fnv(dir, &["C", "WITH", i_str]));
            }
            for (k, &w) in mid.iter().enumerate() {
                push(fnv(dir, &["M", w]));
                if interv == 0 {
                    push(fnv(dir, &["Z", w]));
                }
                if k + 1 < mid.len() {
                    push(fnv(dir, &["P", w, mid[k + 1]]));
                    if interv == 0 {
                        push(fnv(dir, &["Q", w, mid[k + 1]]));
                    }
                }
            }
            // Trailing words right after hi catch reversed clauses ("TABLE WITH LAMP ON IT").
            if let Some(&w1) = words.get(hi + 1) {
                push(fnv(dir, &["A1", w1]));
                if interv == 0 {
                    push(fnv(dir, &["Z1", w1]));
                }
                if let Some(&w2) = words.get(hi + 2) {
                    push(fnv(dir, &["A2", w2]));
                    push(fnv(dir, &["A12", w1, w2]));
                }
            }
            // Leading word before lo.
            if lo > 0 {
                push(fnv(dir, &["L1", words[lo - 1]]));
            }
            // Pair mask + direction.
            let mb = [legal_mask + b'A'];
            let m_str = std::str::from_utf8(&mb).unwrap();
            push(fnv(dir, &["K", m_str, i_str]));
        }
        _ => {
            let tag = [
                b'0' + u8::from(ps.is_some()),
                b'0' + u8::from(pt.is_some()),
                b'A' + legal_mask,
            ];
            push(fnv(b'U', &[std::str::from_utf8(&tag).unwrap()]));
        }
    }

    sparse.sort_unstable();
    sparse.dedup();

    // Dense structural + quantized base-planner logit features.
    let mut dense = [0i8; DENSE_FEATS];
    let a = layout.attr();
    let s_base = layout.base(s_idx, s);
    let rl = &base_logits[s_base + a.rel..s_base + a.rel + CLASSES];
    let max_rel_span = rl[1..CLASSES]
        .iter()
        .map(|&v| (v - rl[0]).abs())
        .fold(1.0f64, f64::max);
    for r in 1..CLASSES {
        dense[r - 1] = quant_margin(rl[r] - rl[0], max_rel_span);
    }

    // Target rank from base logits for source s.
    let tl = &base_logits[s_base + a.tgt..s_base + a.tgt + NCON];
    let t_score = tl[usize::from(t)];
    let better_targets = present
        .iter()
        .filter(|&&other| other != s && other != t && legal_rel_mask(s, other) != 0)
        .filter(|&&other| tl[usize::from(other)] > t_score)
        .count();
    dense[4] = match better_targets {
        0 => 4,
        1 => 1,
        _ => -2,
    };

    // Reverse check: does base planner rank s as top target of t?
    if let Some(t_idx) = present.iter().position(|&c| c == t) {
        let t_base = layout.base(t_idx, t);
        let rev_tl = &base_logits[t_base + a.tgt..t_base + a.tgt + NCON];
        let s_score = rev_tl[usize::from(s)];
        let better_rev = present
            .iter()
            .filter(|&&other| other != t && other != s && legal_rel_mask(t, other) != 0)
            .filter(|&&other| rev_tl[usize::from(other)] > s_score)
            .count();
        dense[5] = if better_rev == 0 { 3 } else { -1 };
    }

    for r in 1..CLASSES {
        dense[5 + r] = if (legal_mask >> r) & 1 != 0 { 2 } else { -2 };
    }
    dense[10] = order_sign;
    dense[11] = interv_feat;

    PairFeatures {
        sparse,
        dense,
        legal_mask: legal_mask | 1, // class 0 (NONE) is always legal
    }
}

/// Train a bounded integer pairwise source-target relation scorer on `train` using
/// the same data/model seed as the base planner.
pub(crate) fn train_pair_scorer(
    train: &[Example],
    feat: &Featurizer,
    base: &IntNet,
    layout: Layout,
    seed: u64,
    epochs: usize,
) -> IntPairRel {
    let fallback_votes = if base.votes.len() == NCON && !base.vt.is_empty() {
        HashMap::new()
    } else {
        train_fallback_votes(train)
    };

    // Collect training pair instances strictly from `train`.
    let mut instances: Vec<(PairFeatures, u8)> = Vec::new();
    for ex in train {
        let feats: Vec<u32> = feat.feats(&ex.text).into_iter().map(|f| f.0).collect();
        let logits = base.logits(&feats);
        let present: Vec<u8> = ex.plan.ents.iter().map(|e| e.concept).collect();
        if present.len() < 2 {
            continue;
        }
        let words = content_words(&ex.text);
        let positions = localize_concepts(&words, &present, feat, base, &fallback_votes);
        for (s_idx, e) in ex.plan.ents.iter().enumerate() {
            for &t in &present {
                if e.concept == t {
                    continue;
                }
                let mask = legal_rel_mask(e.concept, t);
                if mask == 0 {
                    continue;
                }
                let target = if e.rel != 0 && e.target == t { e.rel } else { 0 };
                let pf = extract_pair_features(
                    &words,
                    &positions,
                    e.concept,
                    t,
                    mask,
                    &logits,
                    layout,
                    &present,
                    s_idx,
                );
                instances.push((pf, target));
            }
        }
    }

    let mut net = PairNetFloat {
        w_sparse: vec![0.0; CLASSES * PAIR_BUCKETS],
        w_dense: vec![0.0; CLASSES * DENSE_FEATS],
        bias: [0.0; CLASSES],
    };

    let mut rng = Rng::new(seed ^ 0x5041_4952_5245_4c31);
    let mut order: Vec<usize> = (0..instances.len()).collect();
    let epochs = epochs.max(1);
    let lr0 = 0.08f32;
    let l2 = 1e-4f32;

    for ep in 0..epochs {
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        let lr = lr0 / (1.0 + 0.35 * ep as f32);
        for &idx in &order {
            let (ref pf, target) = instances[idx];
            let mut logits = [f32::NEG_INFINITY; CLASSES];
            let mut max_l = f32::NEG_INFINITY;
            for (c, slot) in logits.iter_mut().enumerate() {
                if (pf.legal_mask >> c) & 1 == 0 {
                    continue;
                }
                let mut sum = net.bias[c];
                let s_row = &net.w_sparse[c * PAIR_BUCKETS..(c + 1) * PAIR_BUCKETS];
                for &b in &pf.sparse {
                    sum += s_row[usize::from(b)];
                }
                let d_row = &net.w_dense[c * DENSE_FEATS..(c + 1) * DENSE_FEATS];
                for (&w, &x) in d_row.iter().zip(&pf.dense) {
                    sum += w * f32::from(x);
                }
                *slot = sum;
                if sum > max_l {
                    max_l = sum;
                }
            }
            let mut denom = 0.0f32;
            let mut probs = [0.0f32; CLASSES];
            for (c, prob) in probs.iter_mut().enumerate() {
                if (pf.legal_mask >> c) & 1 != 0 {
                    *prob = (logits[c] - max_l).exp();
                    denom += *prob;
                }
            }
            for (c, &prob) in probs.iter().enumerate() {
                if (pf.legal_mask >> c) & 1 == 0 {
                    continue;
                }
                let p = prob / denom;
                let g = p - if c == usize::from(target) { 1.0 } else { 0.0 };
                net.bias[c] -= lr * g;
                let s_row = &mut net.w_sparse[c * PAIR_BUCKETS..(c + 1) * PAIR_BUCKETS];
                for &b in &pf.sparse {
                    let w = &mut s_row[usize::from(b)];
                    *w -= lr * (g + l2 * *w);
                }
                let d_row = &mut net.w_dense[c * DENSE_FEATS..(c + 1) * DENSE_FEATS];
                for (w, &x) in d_row.iter_mut().zip(&pf.dense) {
                    *w -= lr * (g * f32::from(x) + l2 * *w);
                }
            }
        }
    }

    // Per-class symmetric int8 quantization so inference is 100% exact integer arithmetic.
    let mut w_sparse = vec![0i8; CLASSES * PAIR_BUCKETS];
    let mut w_dense = vec![0i8; CLASSES * DENSE_FEATS];
    let mut bias = [0i32; CLASSES];
    let mut mult = [0i64; CLASSES];
    for c in 0..CLASSES {
        let s_slice = &net.w_sparse[c * PAIR_BUCKETS..(c + 1) * PAIR_BUCKETS];
        let d_slice = &net.w_dense[c * DENSE_FEATS..(c + 1) * DENSE_FEATS];
        let max_abs = s_slice
            .iter()
            .chain(d_slice.iter())
            .fold(0.0f32, |m, v| m.max(v.abs()));
        let scale = if max_abs > 1e-12 { max_abs / 127.0 } else { 1.0 };
        for (dst, &src) in w_sparse[c * PAIR_BUCKETS..(c + 1) * PAIR_BUCKETS]
            .iter_mut()
            .zip(s_slice)
        {
            *dst = (src / scale).round().clamp(-127.0, 127.0) as i8;
        }
        for (dst, &src) in w_dense[c * DENSE_FEATS..(c + 1) * DENSE_FEATS]
            .iter_mut()
            .zip(d_slice)
        {
            *dst = (src / scale).round().clamp(-127.0, 127.0) as i8;
        }
        bias[c] = (net.bias[c] / scale).round() as i32;
        mult[c] = (f64::from(scale) * 16_777_216.0).round() as i64;
    }

    IntPairRel {
        w_sparse,
        w_dense,
        bias,
        mult,
        fallback_votes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::{
        Extras, Net, Quant, Style, TrainCfg, generate, heads, legal, samples,
    };

    #[test]
    fn pair_scorer_payload_is_bounded_and_decodes_legally() {
        let data = generate(240, 2, 7);
        let feat = Featurizer {
            buckets: 128,
            classes: HashMap::new(),
            trigrams: false,
        };
        let layout = Layout::Concepts;
        let train = samples(&feat, &data.train, layout);
        let votes: Vec<(usize, usize)> = (0..NCON as u8)
            .map(|c| (layout.base(0, c), layout.base(0, c) + 1))
            .collect();
        let mut net = Net::new(
            128,
            16,
            32,
            layout.outputs(),
            Extras {
                wide: true,
                votes,
                mix: false,
                sum: false,
            },
            1,
        );
        let cfg = TrainCfg {
            epochs: 2,
            batch: 32,
            lr: 0.01,
            threads: 1,
            seed: 1,
            dropout: 0.1,
            quant: Quant::Float,
        };
        net.train(&train, &cfg, |_, _| {});
        let calib: Vec<Vec<u32>> = train
            .iter()
            .take(64)
            .map(|s| s.feats.iter().map(|f| f.0).collect())
            .collect();
        let int8 = IntNet::new(&net, Quant::Int8, &calib);
        let scorer = train_pair_scorer(&data.train, &feat, &int8, layout, 1, 3);
        assert_eq!(scorer.payload_bytes(), 2680);
        assert_eq!(
            scorer.tensors().iter().map(|(_, b)| b.len()).sum::<usize>(),
            scorer.payload_bytes()
        );
        for ex in data
            .dev
            .iter()
            .chain(&data.dev_combo)
            .filter(|e| e.style != Style::Novel)
            .take(40)
        {
            let feats: Vec<u32> = feat.feats(&ex.text).into_iter().map(|f| f.0).collect();
            let logits = int8.logits(&feats);
            let (pg, pc) = scorer.decode_plan(&ex.text, &feat, &int8, &logits, layout);
            legal(&pg).unwrap();
            legal(&pc).unwrap();
            // Verify subjects and counts match the base decode identically.
            let base = decode(&logits, layout);
            assert_eq!(pg.kit, base.kit);
            assert_eq!(pg.time, base.time);
            assert_eq!(pg.gallery, base.gallery);
            let concepts_of = |p: &Plan| p.ents.iter().map(|e| (e.concept, e.count)).collect::<Vec<_>>();
            assert_eq!(concepts_of(&pg), concepts_of(&base));
            assert_eq!(concepts_of(&pc), concepts_of(&base));
        }
        // Sanity-check that heads helper stays consistent.
        assert!(!heads(&data.train[0].plan, layout).is_empty());
    }
}
