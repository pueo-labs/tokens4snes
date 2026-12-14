//! Deterministic four-class integer router. Training never calls a model.

use sha2::{Digest, Sha256};

const CLASSES: usize = 4;
const BUCKETS: usize = 2048;
const STRIDE: usize = BUCKETS + 1;
const COEFFICIENTS: usize = CLASSES * STRIDE;
const MAX_BYTES: usize = 256;
const MAX_EXAMPLES: usize = 16_384;
const EPOCHS: usize = 8;
const MAGIC: &[u8; 8] = b"T4INT01\0";
const RANGED: &[u8; 8] = b"T4INT02\0";

pub(super) struct Model {
    weights: Vec<i8>,
    ranged: bool,
}

// Multiply by 257 via shift and add. Fold the high bits before masking.
fn hash(tag: u8, bytes: impl IntoIterator<Item = u8>) -> u16 {
    let mut state = 0x811cu16 ^ u16::from(tag);
    for byte in bytes {
        state ^= u16::from(byte);
        state = state.wrapping_add(state << 8);
        state = state.rotate_left(5);
    }
    (state ^ (state >> 11)) & (BUCKETS as u16 - 1)
}

fn digit_class(run: &[u8]) -> u8 {
    if run[0] == b'0' {
        return b'0';
    }
    let value = run
        .iter()
        .fold(0u16, |n, &b| (10 * n + u16::from(b - b'0')).min(601));
    match value {
        1..=10 => b'1',
        11..=99 => b'2',
        100 => b'3',
        101..=600 => b'4',
        _ => b'5',
    }
}

fn features(request: &str, ranged: bool) -> Result<Vec<u16>, String> {
    let text = request.as_bytes();
    if !(1..=MAX_BYTES).contains(&text.len()) || !text.iter().all(|b| (32..=126).contains(b)) {
        return Err("intent request needs 1 to 256 printable ASCII bytes".into());
    }
    let mut normalized = Vec::with_capacity(text.len() + 2);
    normalized.push(1);
    let mut pos = 0;
    while pos < text.len() {
        let byte = text[pos];
        if !byte.is_ascii_digit() {
            normalized.push(byte.to_ascii_lowercase());
            pos += 1;
        } else {
            let start = pos;
            while pos < text.len() && text[pos].is_ascii_digit() {
                pos += 1
            }
            normalized.push(if ranged {
                digit_class(&text[start..pos])
            } else {
                b'0'
            });
        }
    }
    normalized.push(2);

    let mut hits = Vec::with_capacity(3 * text.len());
    let words = &normalized[1..normalized.len() - 1];
    let mut previous: Option<&[u8]> = None;
    let mut start = 0;
    while start < words.len() {
        let first = words[start];
        if first == b' ' {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        if first.is_ascii_alphanumeric() {
            while end < words.len() && words[end].is_ascii_alphanumeric() {
                end += 1;
            }
        }
        let word = &words[start..end];
        hits.push(hash(1, word.iter().copied()));
        if let Some(prev) = previous {
            hits.push(hash(
                2,
                prev.iter().copied().chain([0]).chain(word.iter().copied()),
            ));
        }
        previous = Some(word);
        start = end;
    }
    hits.extend(
        normalized
            .windows(3)
            .map(|tri| hash(3, tri.iter().copied())),
    );
    // Counts and collisions both become one binary feature.
    hits.sort_unstable();
    hits.dedup();
    hits.push(BUCKETS as u16);
    Ok(hits)
}

fn winner(scores: [i32; CLASSES]) -> usize {
    let mut best = 0;
    for class in 1..CLASSES {
        if scores[class] > scores[best] {
            best = class;
        }
    }
    best
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

#[derive(Clone, Copy, Default)]
struct Average {
    weight: i32,
    total: i64,
    since: i64,
}

impl Average {
    fn sum(self, time: i64) -> i64 {
        self.total + (time - self.since) * i64::from(self.weight)
    }

    fn update(&mut self, time: i64, delta: i32) {
        self.total = self.sum(time);
        self.since = time;
        self.weight += delta;
    }
}

impl Model {
    // Prehashed arithmetic fixture. Classes 1 and 2 tie until feature 767.
    pub(super) fn extremes() -> Self {
        let mut weights = vec![0i8; COEFFICIENTS];
        for (row, value) in weights
            .as_chunks_mut::<STRIDE>()
            .0
            .iter_mut()
            .zip([-127, 127, 127, -127])
        {
            row[..768].fill(value);
        }
        weights[2 * STRIDE + 767] = 126;
        weights[3 * STRIDE + 2048] = 1;
        Self {
            weights,
            ranged: false,
        }
    }

    pub(super) fn coefficients(&self) -> &[i8] {
        &self.weights
    }

    pub(super) fn ranged(&self) -> bool {
        self.ranged
    }

    pub(super) fn hits(&self, request: &str) -> Result<Vec<u16>, String> {
        features(request, self.ranged)
    }

    pub(super) fn fit(examples: &[(String, u8)], seed: u64) -> Result<Self, String> {
        Self::train(examples, seed, false)
    }
    pub(super) fn train(
        examples: &[(String, u8)],
        mut seed: u64,
        ranged: bool,
    ) -> Result<Self, String> {
        if !(1..=MAX_EXAMPLES).contains(&examples.len()) {
            return Err(format!(
                "intent training needs 1 to {MAX_EXAMPLES} examples"
            ));
        }
        let data = examples
            .iter()
            .enumerate()
            .map(|(i, (request, label))| {
                if usize::from(*label) >= CLASSES {
                    return Err(format!(
                        "intent training row {} has an invalid label",
                        i + 1
                    ));
                }
                let hits = features(request, ranged)
                    .map_err(|e| format!("intent training row {}: {e}", i + 1))?;
                Ok((hits, usize::from(*label)))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut weights = vec![Average::default(); COEFFICIENTS];
        let mut order: Vec<_> = (0..examples.len()).collect();
        let mut time = 0i64;
        for _ in 0..EPOCHS {
            for i in (1..order.len()).rev() {
                let j = (random(&mut seed) % (i as u64 + 1)) as usize;
                order.swap(i, j);
            }
            for &idx in &order {
                let (hits, label) = &data[idx];
                let scores = std::array::from_fn(|class| {
                    let row = &weights[class * STRIDE..(class + 1) * STRIDE];
                    hits.iter().map(|&id| row[usize::from(id)].weight).sum()
                });
                let guess = winner(scores);
                if guess != *label {
                    for &id in hits {
                        let id = usize::from(id);
                        weights[*label * STRIDE + id].update(time, 1);
                        weights[guess * STRIDE + id].update(time, -1);
                    }
                }
                time += 1;
            }
        }
        // Average all post-update states. The common time denominator
        // cancels in symmetric max-absolute quantization.
        let max = weights
            .iter()
            .map(|w| w.sum(time).abs())
            .max()
            .unwrap_or(0)
            .max(1);
        let weights = weights
            .into_iter()
            .map(|w| {
                let total = w.sum(time);
                (((127 * total.abs() + max / 2) / max) * total.signum()) as i8
            })
            .collect();
        Ok(Self { weights, ranged })
    }

    pub(super) fn scores(&self, request: &str) -> Result<[i32; CLASSES], String> {
        let hits = self.hits(request)?;
        Ok(std::array::from_fn(|class| {
            hits.iter()
                .map(|&id| i32::from(self.weights[class * STRIDE + usize::from(id)]))
                .sum()
        }))
    }

    pub(super) fn packed(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MAGIC.len() + COEFFICIENTS + 32);
        bytes.extend_from_slice(if self.ranged { RANGED } else { MAGIC });
        bytes.extend(self.weights.iter().map(|&weight| weight as u8));
        let digest = Sha256::digest(&bytes);
        bytes.extend_from_slice(&digest);
        bytes
    }

    pub(super) fn unpack(bytes: &[u8]) -> Result<Self, String> {
        let body_len = MAGIC.len() + COEFFICIENTS;
        let ranged = bytes.starts_with(RANGED);
        if bytes.len() != body_len + 32 || !(ranged || bytes.starts_with(MAGIC)) {
            return Err("invalid intent model length or version".into());
        }
        let (body, digest) = bytes.split_at(body_len);
        if &Sha256::digest(body)[..] != digest {
            return Err("intent model checksum mismatch".into());
        }
        let payload = &body[MAGIC.len()..];
        if payload.contains(&128) {
            return Err("intent model coefficient outside signed 127 range".into());
        }
        Ok(Self {
            ranged,
            weights: payload.iter().map(|&byte| byte as i8).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_saturate_and_preserve_leading_zero_rejections() {
        for (run, class) in [
            ("0", 0),
            ("01", 0),
            ("1", 1),
            ("10", 1),
            ("11", 2),
            ("99", 2),
            ("100", 3),
            ("101", 4),
            ("600", 4),
            ("601", 5),
            ("65536000001", 5),
        ] {
            assert_eq!(digit_class(run.as_bytes()), b'0' + class);
        }
        assert_eq!(digit_class(&[b'9'; 256]), b'5');
        let model = Model::train(
            &[("Roll 1d6.".into(), 3), ("Roll 11d6.".into(), 0)],
            17,
            true,
        )
        .unwrap();
        let restored = Model::unpack(&model.packed()).unwrap();
        assert!(restored.ranged());
        assert_eq!(
            model.scores("Roll 1d6.").unwrap(),
            restored.scores("ROLL 10d6.").unwrap()
        );
        assert_ne!(model.hits("1").unwrap(), restored.hits("11").unwrap());
        assert!(model.hits("é").is_err());
    }

    #[test]
    fn seeded_fit_pack_and_inference_are_reproducible() {
        let data = [
            ("amber harbour", 0),
            ("silver maple 37", 1),
            ("copper meadow", 2),
            ("violet island", 3),
        ]
        .map(|(text, class)| (text.to_owned(), class));
        let model = Model::fit(&data, 0).unwrap();
        let packed = model.packed();
        assert_eq!(packed.len(), 8236);
        assert_eq!(packed, Model::fit(&data, 0).unwrap().packed());
        let decoded = Model::unpack(&packed).unwrap();
        assert_eq!(packed, decoded.packed());
        for (text, class) in &data {
            let scores = model.scores(text).unwrap();
            assert_eq!(winner(scores), usize::from(*class));
            assert_eq!(scores, decoded.scores(text).unwrap());
        }
        assert_eq!(
            model.scores("SILVER MAPLE 60").unwrap(),
            model.scores("silver maple 3").unwrap()
        );
        assert_eq!(winner([0, 3, 3, 1]), 1);
        assert_eq!(winner([7; 4]), 0);
    }

    #[test]
    fn averaging_includes_the_final_update_and_scores_binary_hits() {
        let data = [("foo 73?".to_owned(), 1)];
        let model = Model::fit(&data, 19).unwrap();
        let n = features(&data[0].0, false).unwrap().len() as i32;
        let score = model.scores(&data[0].0).unwrap();
        assert_eq!(score, [-127 * n, 127 * n, 0, 0]);
        let mut avg = Average::default();
        avg.update(0, 1);
        avg.update(2, 1);
        avg.update(3, -1);
        assert_eq!(avg.sum(4), 5);
    }

    #[test]
    fn malformed_training_and_artifacts_are_rejected() {
        assert!(Model::fit(&[], 0).is_err());
        assert!(Model::fit(&vec![(String::new(), 0); MAX_EXAMPLES + 1], 0).is_err());
        for (text, label) in [
            ("", 0),
            ("x\n", 1),
            ("x\t", 1),
            ("x\u{7f}", 1),
            ("café", 1),
            ("x", 4),
        ] {
            assert!(Model::fit(&[(text.into(), label)], 0).is_err());
        }
        let model = Model::fit(&[("alpha".into(), 0)], 0).unwrap();
        assert!(model.scores(&"x".repeat(MAX_BYTES + 1)).is_err());
        let packed = model.packed();
        assert!(Model::unpack(&packed[..packed.len() - 1]).is_err());
        let mut wrong = packed.clone();
        wrong[6] ^= 1;
        assert!(Model::unpack(&wrong).is_err());
        let mut wrong = packed.clone();
        wrong[MAGIC.len()] = 1;
        assert!(Model::unpack(&wrong).is_err());
        wrong[MAGIC.len()] = 128;
        wrong.truncate(MAGIC.len() + COEFFICIENTS);
        let digest = Sha256::digest(&wrong);
        wrong.extend_from_slice(&digest);
        assert!(Model::unpack(&wrong).is_err());
    }

    #[test]
    fn maximum_length_requests_and_training_products_are_bounded() {
        let text: String = (32u8..=126)
            .cycle()
            .take(MAX_BYTES)
            .map(char::from)
            .collect();
        let hits = features(&text, false).unwrap();
        assert!(hits.len() <= 3 * MAX_BYTES);
        assert!(hits.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(hits.last().copied(), Some(BUCKETS as u16));
        let model = Model {
            ranged: false,
            weights: vec![127; COEFFICIENTS],
        };
        let max = 127 * hits.len() as i32;
        assert_eq!(model.scores(&text).unwrap(), [max; CLASSES]);
        assert!(max <= 97_536);
        let steps = (EPOCHS * MAX_EXAMPLES) as i64;
        let train_score_bound = steps * (3 * MAX_BYTES) as i64;
        let quantization_bound = 127 * steps * steps;
        assert_eq!(train_score_bound, 100_663_296);
        assert!(train_score_bound < i64::from(i32::MAX));
        assert!(quantization_bound < (1 << 42));
    }
}
