//! Exact keyboard features and deterministic integer training for Quick Chat.

const FEATURES: usize = 1024;
const CLASSES: usize = 20;
const WEIGHTS: usize = FEATURES * CLASSES;
const MAX_REQUEST: usize = 30;
const MAX_SAMPLES: usize = 8192;
const EPOCHS: usize = 20;
const TRAIN_MARGIN: i32 = 4;

fn features(request: &str) -> Option<Vec<usize>> {
    if !(1..=MAX_REQUEST).contains(&request.len())
        || !request.bytes().all(|b| b.is_ascii_uppercase() || b == b' ')
    {
        return None;
    }
    // A word of n letters emits n trigrams and one word feature.
    // There are at least word_count - 1 spaces, so at most 31 raw hits.
    let mut hits = Vec::with_capacity(MAX_REQUEST + 1);
    for word in request
        .as_bytes()
        .split(|&b| b == b' ')
        .filter(|w| !w.is_empty())
    {
        let tile = |i: usize| word.get(i).map_or(0, |&b| usize::from(b - b'A' + 1));
        let mut word_hash = 0;
        for i in 0..word.len() {
            let middle = tile(i);
            word_hash = (word_hash * 33 + middle) & (FEATURES - 1);
            let first = if i == 0 { 0 } else { tile(i - 1) };
            let last = tile(i + 1);
            hits.push((first * 64 + middle * 17 + last + 317) & (FEATURES - 1));
        }
        hits.push(word_hash);
    }
    hits.sort_unstable();
    hits.dedup();
    Some(hits)
}

#[derive(Clone, Copy, Default)]
struct Weight {
    current: i32,
    sum: i64,
    since: i64,
}

impl Weight {
    fn through(self, step: i64) -> i64 {
        self.sum + (step - self.since) * i64::from(self.current)
    }

    fn add(&mut self, step: i64, delta: i32) {
        self.sum = self.through(step);
        self.since = step;
        self.current += delta;
    }
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

type Example = (Vec<usize>, usize);

fn encode(samples: &[(String, usize)], allow_zero: bool) -> Result<Vec<Example>, String> {
    if !(1..=MAX_SAMPLES).contains(&samples.len()) {
        return Err(format!(
            "chat cast needs 1 to {MAX_SAMPLES} training samples"
        ));
    }
    samples
        .iter()
        .enumerate()
        .map(|(index, (request, label))| {
            let hits = features(request)
                .filter(|hits| !hits.is_empty())
                .ok_or_else(|| format!("invalid chat cast training request {}", index + 1))?;
            if *label >= CLASSES || (*label == 0 && !allow_zero) {
                return Err(format!("invalid chat cast label in row {}", index + 1));
            }
            Ok((hits, *label))
        })
        .collect()
}

pub(crate) fn train(samples: &[(String, usize)]) -> Result<Vec<u8>, String> {
    let data = encode(samples, false)?;
    let mut weights = vec![Weight::default(); WEIGHTS];
    let mut order: Vec<_> = (0..samples.len()).collect();
    let mut seed = 0x76fa84c9b158d803;
    let mut step = 0;
    for _ in 0..EPOCHS {
        for i in (1..order.len()).rev() {
            let j = (random(&mut seed) % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        for &index in &order {
            let (features, label) = &data[index];
            let mut scores = [0i32; CLASSES];
            for &id in features {
                let row = &weights[id * CLASSES..(id + 1) * CLASSES];
                for (score, w) in scores.iter_mut().zip(row) {
                    *score += w.current;
                }
            }
            // Fallback is always a rival with zero score. On ties choose
            // the lowest rival ID, so the update order is fully specified.
            let mut rival = 0;
            for class in 1..CLASSES {
                if class != *label && scores[class] > scores[rival] {
                    rival = class;
                }
            }
            if scores[*label] - scores[rival] < TRAIN_MARGIN {
                for &id in features {
                    weights[id * CLASSES + *label].add(step, 1);
                    if rival != 0 {
                        weights[id * CLASSES + rival].add(step, -1);
                    }
                }
            }
            step += 1;
        }
    }
    // Common averaging denominator cancels under max-absolute scaling.
    // All arithmetic fits i64 for at most EPOCHS * MAX_SAMPLES updates.
    let peak = weights
        .iter()
        .map(|w| w.through(step).abs())
        .max()
        .unwrap_or(0)
        .max(1);
    Ok(weights
        .into_iter()
        .map(|w| {
            let average = w.through(step);
            let magnitude = (127 * average.abs() + peak / 2) / peak;
            (average.signum() * magnitude) as i8 as u8
        })
        .collect())
}

// Box-constrained dual coordinate ascent for one linear classifier per
// topic. The zero class supplies negative examples for every classifier.
// Use fixed point so the cartridge bytes are independent of host math.
const ONE: i64 = 1 << 20;

fn nearest(value: i64, divisor: i64) -> i64 {
    (value + value.signum() * (divisor / 2)) / divisor
}

pub(crate) fn contrast(samples: &[(String, usize)]) -> Result<Vec<u8>, String> {
    let data = encode(samples, true)?;
    let mut weights = vec![0; WEIGHTS];
    for class in 1..CLASSES {
        let mut dual = vec![0i64; data.len()];
        let mut w = [0i64; FEATURES];
        for _ in 0..64 {
            let mut largest = 0;
            for (alpha, (hits, label)) in dual.iter_mut().zip(&data) {
                let score: i64 = hits.iter().map(|&id| w[id]).sum();
                let (sign, gap) = if *label == class {
                    (1, 416 * ONE - score)
                } else {
                    (-1, score)
                };
                // Binary features have squared norm equal to the hit count.
                let next = (*alpha + nearest(gap, hits.len() as i64)).clamp(0, 192 * ONE);
                let delta = sign * (next - *alpha);
                *alpha = next;
                largest = largest.max(delta.abs());
                if delta != 0 {
                    for &id in hits {
                        w[id] += delta;
                    }
                }
            }
            if largest * 1000 < ONE {
                break;
            }
        }
        for (row, value) in weights.as_chunks_mut::<CLASSES>().0.iter_mut().zip(w) {
            row[class] = nearest(value, ONE).clamp(-127, 127) as i8 as u8;
        }
    }
    Ok(weights)
}

pub(crate) fn classify(weights: &[u8], request: &str) -> [i16; CLASSES] {
    let mut scores = [0i16; CLASSES];
    if weights.len() != WEIGHTS {
        return scores;
    }
    if let Some(hits) = features(request) {
        for id in hits {
            let row = &weights[id * CLASSES..(id + 1) * CLASSES];
            for (score, &w) in scores[1..].iter_mut().zip(&row[1..]) {
                *score += i16::from(w as i8);
            }
        }
    }
    scores
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_penalizes_near_misses_and_leaves_zero_as_a_fixed_rival() {
        for (x, want) in [(-4, -1), (-3, -1), (-2, 0), (2, 0), (3, 1), (4, 1)] {
            assert_eq!(nearest(x, 6), want);
        }
        let data = [
            ("A JOKE", 9),
            ("A STORY", 10),
            ("NOT A JOKE", 0),
            ("NOT A STORY", 0),
        ]
        .map(|(text, y)| (text.to_owned(), y));
        let weights = contrast(&data).unwrap();
        assert_eq!(contrast(&data).unwrap(), weights);
        assert!(weights.as_chunks::<CLASSES>().0.iter().all(|r| r[0] == 0));
        assert!(!weights.contains(&128));
        for (text, label) in &data {
            let scores = classify(&weights, text);
            for (id, &score) in scores.iter().enumerate() {
                if id == *label && *label != 0 {
                    assert!(score >= 256);
                } else {
                    assert!(score < 96);
                }
            }
        }
        assert!(contrast(&[]).is_err());
        assert!(contrast(&[("   ".into(), 0)]).is_err());
        assert!(contrast(&[("NO".into(), CLASSES)]).is_err());
        assert!(train(&data).is_err());
    }

    #[test]
    fn hashes_and_padding_match_keyboard_tile_arithmetic() {
        assert_eq!(features("A"), Some(vec![1, 334]));
        assert_eq!(features("AB"), Some(vec![35, 336, 415]));
        assert_eq!(features("ABC"), Some(vec![134, 336, 418, 496]));
        assert_eq!(features(" AB  AB "), features("AB"));
        assert!(features("a").is_none());
        assert!(features("A\tB").is_none());
        assert!(features(&"A".repeat(31)).is_none());
    }

    #[test]
    fn score_reads_feature_major_signed_coefficients_and_ignores_fallback_weights() {
        let mut weights = vec![0; WEIGHTS];
        weights[35 * CLASSES] = 127;
        weights[35 * CLASSES + 2] = 127;
        weights[336 * CLASSES + 2] = 100;
        weights[415 * CLASSES + 2] = (-5i8) as u8;
        weights[415 * CLASSES + 19] = (-127i8) as u8;
        let mut expected = [0; CLASSES];
        expected[2] = 222;
        expected[19] = -127;
        assert_eq!(classify(&weights, "AB AB"), expected);
        assert_eq!(classify(&weights[..WEIGHTS - 1], "AB"), [0; CLASSES]);
        assert_eq!(classify(&weights, "AB?"), [0; CLASSES]);
    }

    #[test]
    fn training_is_reproducible_and_keeps_distinct_intents() {
        let data = [
            ("COPPER HARBOR", 1),
            ("COPPER PIER", 1),
            ("VIOLET MEADOW", 2),
            ("VIOLET FIELD", 2),
            ("QUIET ROAD", 19),
        ]
        .map(|(request, label)| (request.to_string(), label));
        let model = train(&data).unwrap();
        assert_eq!(model, train(&data).unwrap());
        assert_eq!(model.len(), WEIGHTS);
        assert!(!model.contains(&128));
        assert!(model.as_chunks::<CLASSES>().0.iter().all(|row| row[0] == 0));
        for (request, label) in &data {
            for query in [request.clone(), format!("{request} ZZZ")] {
                let scores = classify(&model, &query);
                assert!(scores[*label] > 0);
                assert!(
                    scores
                        .iter()
                        .enumerate()
                        .all(|(id, &score)| id == *label || score < scores[*label])
                );
            }
        }
        assert!(train(&[]).is_err());
        assert!(train(&[("ABC".into(), 0)]).is_err());
        assert!(train(&[("ABC".into(), 20)]).is_err());
        assert!(train(&[("   ".into(), 1)]).is_err());
    }
}
