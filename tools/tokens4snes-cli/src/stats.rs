//! Confidence intervals for fidelity and held-out evaluations (#96).
//!
//! No external crates: exact Wilson 95% intervals for proportions and a
//! deterministic seeded percentile bootstrap over independent families or
//! excerpts, recomputing ratio metrics inside each resample and refusing to
//! mix split boundaries.

use std::collections::BTreeMap;

pub(crate) const BOOTSTRAP_DRAWS: usize = 2000;
pub(crate) const BOOTSTRAP_SEED: u64 = 0x534e_4553;
const Z_95: f64 = 1.959_963_984_540_054;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Interval {
    pub(crate) lo: f64,
    pub(crate) hi: f64,
}

impl Interval {
    #[cfg(test)]
    pub(crate) fn covers(self, value: f64) -> bool {
        value >= self.lo && value <= self.hi
    }
}

/// Two-sided 95% Wilson score interval for a binary proportion `hits / total`.
/// Returns `None` when `total == 0` or `hits > total`.
pub(crate) fn wilson_95(hits: usize, total: usize) -> Option<Interval> {
    if total == 0 || hits > total {
        return None;
    }
    let n = total as f64;
    let p = hits as f64 / n;
    let z2 = Z_95 * Z_95;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let half = (Z_95 * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt()) / denom;
    let lo = if hits == 0 {
        0.0
    } else {
        (center - half).max(0.0)
    };
    let hi = if hits == total {
        1.0
    } else {
        (center + half).min(1.0)
    };
    Some(Interval { lo, hi })
}

/// One observation contributing to a ratio metric (`sum(numerator) / sum(denominator)`).
#[derive(Clone, Debug)]
pub(crate) struct RatioUnit {
    pub(crate) split: String,
    pub(crate) family: String,
    pub(crate) numerator: f64,
    pub(crate) denominator: f64,
}

/// One paired observation comparing baseline `a` and candidate `b` on identical
/// bytes and positions within one split and source family.
#[derive(Clone, Debug, Default)]
pub(crate) struct PairedUnit {
    pub(crate) split: String,
    pub(crate) family: String,
    pub(crate) a_num: f64,
    pub(crate) b_num: f64,
    pub(crate) denominator: f64,
    pub(crate) positions: usize,
    pub(crate) matches: usize,
    pub(crate) kl: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct PooledPaired {
    a_num: f64,
    b_num: f64,
    denominator: f64,
    positions: usize,
    matches: usize,
    kl: f64,
}

impl PooledPaired {
    fn add(&mut self, other: Self) {
        self.a_num += other.a_num;
        self.b_num += other.b_num;
        self.denominator += other.denominator;
        self.positions += other.positions;
        self.matches += other.matches;
        self.kl += other.kl;
    }

    fn metrics(self) -> [f64; 5] {
        let d = self.denominator;
        let p = self.positions as f64;
        [
            self.a_num / d,
            self.b_num / d,
            (self.b_num - self.a_num) / d,
            self.matches as f64 / p,
            self.kl / p,
        ]
    }
}

/// Result of a paired family-level 95% bootstrap.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PairedBootstrap {
    pub(crate) split: String,
    pub(crate) families: usize,
    pub(crate) a_ratio: Option<Interval>,
    pub(crate) b_ratio: Option<Interval>,
    pub(crate) delta_ratio: Option<Interval>,
    pub(crate) top1_ratio: Option<Interval>,
    pub(crate) kl_ratio: Option<Interval>,
}

fn next_u64(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn percentile_95(mut values: Vec<f64>) -> Interval {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let lo_idx = n / 40;
    let hi_idx = n - n / 40 - 1;
    Interval {
        lo: values[lo_idx],
        hi: values[hi_idx],
    }
}

fn check_split<'a>(seen: &mut Option<&'a str>, split: &'a str) -> Result<(), String> {
    if split.trim().is_empty() {
        return Err("bootstrap unit is missing a split label".into());
    }
    match seen {
        None => *seen = Some(split),
        Some(prev) if *prev != split => {
            return Err(format!(
                "refused to resample across split boundary: '{prev}' and '{split}'"
            ));
        }
        Some(_) => {}
    }
    Ok(())
}

/// Seeded family-level 95% bootstrap for a single ratio metric (`sum(num) / sum(den)`).
/// Returns `(independent_families, interval)`.
pub(crate) fn bootstrap_ratio_95(
    units: &[RatioUnit],
    seed: u64,
    draws: usize,
) -> Result<(usize, Option<Interval>), String> {
    if draws < 40 {
        return Err("bootstrap requires at least 40 draws".into());
    }
    let mut split = None;
    let mut pooled: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    for u in units {
        check_split(&mut split, &u.split)?;
        if u.family.trim().is_empty() {
            return Err("bootstrap unit is missing a family label".into());
        }
        let entry = pooled.entry(u.family.as_str()).or_insert((0.0, 0.0));
        entry.0 += u.numerator;
        entry.1 += u.denominator;
    }
    let groups: Vec<(f64, f64)> = pooled.into_values().collect();
    let families = groups.len();
    if families < 2 || groups.iter().any(|(_, d)| !d.is_finite() || *d <= 0.0) {
        return Ok((families, None));
    }
    let mut state = if seed == 0 { BOOTSTRAP_SEED } else { seed };
    let mut samples = Vec::with_capacity(draws);
    for _ in 0..draws {
        let (mut num, mut den) = (0.0, 0.0);
        for _ in 0..families {
            let idx = (next_u64(&mut state) % families as u64) as usize;
            num += groups[idx].0;
            den += groups[idx].1;
        }
        samples.push(num / den);
    }
    Ok((families, Some(percentile_95(samples))))
}

/// Seeded paired family-level 95% bootstrap for `(a_ratio, b_ratio, delta_ratio, top1, kl)`.
/// Units sharing the same `family` are pooled before resampling so repeated turns
/// or seeds cannot inflate the independent family count.
pub(crate) fn bootstrap_paired_95(
    units: &[PairedUnit],
    seed: u64,
    draws: usize,
) -> Result<PairedBootstrap, String> {
    if draws < 40 {
        return Err("bootstrap requires at least 40 draws".into());
    }
    let mut split = None;
    let mut pooled: BTreeMap<&str, PooledPaired> = BTreeMap::new();
    for u in units {
        check_split(&mut split, &u.split)?;
        if u.family.trim().is_empty() {
            return Err("bootstrap unit is missing a family label".into());
        }
        let entry = pooled.entry(u.family.as_str()).or_default();
        entry.add(PooledPaired {
            a_num: u.a_num,
            b_num: u.b_num,
            denominator: u.denominator,
            positions: u.positions,
            matches: u.matches,
            kl: u.kl,
        });
    }
    let split_name = split.unwrap_or("").to_owned();
    let groups: Vec<PooledPaired> = pooled.into_values().collect();
    let families = groups.len();
    if families < 2
        || groups
            .iter()
            .any(|g| !g.denominator.is_finite() || g.denominator <= 0.0 || g.positions == 0)
    {
        return Ok(PairedBootstrap {
            split: split_name,
            families,
            a_ratio: None,
            b_ratio: None,
            delta_ratio: None,
            top1_ratio: None,
            kl_ratio: None,
        });
    }
    let mut state = if seed == 0 { BOOTSTRAP_SEED } else { seed };
    let mut samples: [Vec<f64>; 5] = std::array::from_fn(|_| Vec::with_capacity(draws));
    for _ in 0..draws {
        let mut draw = PooledPaired::default();
        for _ in 0..families {
            let idx = (next_u64(&mut state) % families as u64) as usize;
            draw.add(groups[idx]);
        }
        for (dst, value) in samples.iter_mut().zip(draw.metrics()) {
            dst.push(value);
        }
    }
    let [a_ratio, b_ratio, delta_ratio, top1_ratio, kl_ratio] = samples.map(percentile_95);
    Ok(PairedBootstrap {
        split: split_name,
        families,
        a_ratio: Some(a_ratio),
        b_ratio: Some(b_ratio),
        delta_ratio: Some(delta_ratio),
        top1_ratio: Some(top1_ratio),
        kl_ratio: Some(kl_ratio),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilson_bounds_handle_endpoints_and_invalid_counts() {
        assert!(wilson_95(0, 0).is_none());
        assert!(wilson_95(5, 4).is_none());

        let half = wilson_95(50, 100).unwrap();
        assert!((half.lo - 0.40383).abs() < 1e-4, "{half:?}");
        assert!((half.hi - 0.59617).abs() < 1e-4, "{half:?}");

        let all = wilson_95(240, 240).unwrap();
        assert_eq!(all.hi, 1.0);
        assert!(all.lo > 0.98 && all.lo < 1.0, "{all:?}");

        let zero = wilson_95(0, 100).unwrap();
        assert_eq!(zero.lo, 0.0);
        assert!(zero.hi > 0.0 && zero.hi < 0.04, "{zero:?}");

        let t3 = wilson_95(235, 240).unwrap();
        assert!(t3.covers(235.0 / 240.0));
        assert!(t3.lo > 0.95 && t3.hi < 0.995, "{t3:?}");
    }

    #[test]
    fn split_boundary_mixing_is_rejected() {
        let units = vec![
            PairedUnit {
                split: "dev".into(),
                family: "f1".into(),
                a_num: 10.0,
                b_num: 11.0,
                denominator: 10.0,
                positions: 5,
                matches: 4,
                kl: 0.02,
            },
            PairedUnit {
                split: "sealed".into(),
                family: "f2".into(),
                a_num: 12.0,
                b_num: 13.0,
                denominator: 10.0,
                positions: 5,
                matches: 5,
                kl: 0.01,
            },
        ];
        let err = bootstrap_paired_95(&units, BOOTSTRAP_SEED, BOOTSTRAP_DRAWS).unwrap_err();
        assert!(err.contains("split boundary"), "{err}");

        let ratios = vec![
            RatioUnit {
                split: "dev".into(),
                family: "a".into(),
                numerator: 1.0,
                denominator: 1.0,
            },
            RatioUnit {
                split: "test".into(),
                family: "b".into(),
                numerator: 2.0,
                denominator: 1.0,
            },
        ];
        let err = bootstrap_ratio_95(&ratios, BOOTSTRAP_SEED, BOOTSTRAP_DRAWS).unwrap_err();
        assert!(err.contains("split boundary"), "{err}");
    }

    #[test]
    fn family_pooling_prevents_repeated_turns_from_inflating_sample_count() {
        let base: Vec<PairedUnit> = (0..6)
            .map(|i| PairedUnit {
                split: "dev".into(),
                family: format!("fam-{i}"),
                a_num: 10.0 + i as f64,
                b_num: 10.5 + i as f64 * 1.1,
                denominator: 10.0,
                positions: 10,
                matches: 9,
                kl: 0.05 + i as f64 * 0.01,
            })
            .collect();
        // Split each family across two repeated turns with half the weight each:
        // independent family count and intervals must stay bit-for-bit identical.
        let mut split_turns = Vec::new();
        for u in &base {
            for _ in 0..2 {
                split_turns.push(PairedUnit {
                    split: u.split.clone(),
                    family: u.family.clone(),
                    a_num: u.a_num * 0.5,
                    b_num: u.b_num * 0.5,
                    denominator: u.denominator * 0.5,
                    positions: u.positions / 2,
                    matches: u.matches / 2,
                    kl: u.kl * 0.5,
                });
            }
            // Fix integer half remainder on matches.
            let last = split_turns.last_mut().unwrap();
            last.matches += u.matches % 2;
        }
        let r1 = bootstrap_paired_95(&base, BOOTSTRAP_SEED, BOOTSTRAP_DRAWS).unwrap();
        let r2 = bootstrap_paired_95(&split_turns, BOOTSTRAP_SEED, BOOTSTRAP_DRAWS).unwrap();
        assert_eq!(r1.families, 6);
        assert_eq!(r2.families, 6);
        assert_eq!(r1, r2);
    }

    #[test]
    fn a_versus_a_paired_comparison_covers_zero() {
        let units: Vec<PairedUnit> = (0..12)
            .map(|i| {
                let bits = 12.0 + (i as f64) * 1.75;
                PairedUnit {
                    split: "dev".into(),
                    family: format!("doc-{i:02}"),
                    a_num: bits,
                    b_num: bits,
                    denominator: 10.0 + (i % 4) as f64,
                    positions: 8,
                    matches: 8,
                    kl: 0.0,
                }
            })
            .collect();
        let boot = bootstrap_paired_95(&units, BOOTSTRAP_SEED, BOOTSTRAP_DRAWS).unwrap();
        assert_eq!(boot.families, 12);
        let delta = boot.delta_ratio.unwrap();
        assert!(delta.covers(0.0), "A-vs-A delta interval must cover 0: {delta:?}");
        assert_eq!(delta.lo, 0.0);
        assert_eq!(delta.hi, 0.0);
        let kl = boot.kl_ratio.unwrap();
        assert!(kl.covers(0.0), "A-vs-A KL interval must cover 0: {kl:?}");
        assert_eq!(boot.a_ratio, boot.b_ratio);
    }
}
