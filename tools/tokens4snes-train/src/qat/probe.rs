//! Frozen-checkpoint controls for #123. The input lookup always reads the
//! ternary table, even when we restore the tied matrix for output only.
//! Restorations exist only for scoring and cannot enter a T4SQ export.
use super::{Block, ClampCounts, clamp_i16};

#[derive(Clone, Copy)]
pub(crate) enum Restore<'a> {
    None,
    Output(&'a [f32]),
    Gate(&'a [f32]),
    Value { down: &'a [f32], up: &'a [f32] },
}

impl<'a> Restore<'a> {
    pub(crate) fn arms(master: &'a [Vec<f32>]) -> [(&'static str, Self); 4] {
        [
            ("ternary", Self::None),
            ("output", Self::Output(&master[0])),
            (
                "ffn-value",
                Self::Value {
                    down: &master[8],
                    up: &master[9],
                },
            ),
            ("gate", Self::Gate(&master[7])),
        ]
    }

    pub(super) fn ffn(self, family: usize, layer: usize, span: usize) -> Option<&'a [f32]> {
        let all = match (self, family) {
            (Self::Gate(w), 7) => w,
            (Self::Value { down, .. }, 8) => down,
            (Self::Value { up, .. }, 9) => up,
            _ => return None,
        };
        Some(&all[layer * span..(layer + 1) * span])
    }
}

// Keep the same activation codes and scale. Sum master weights in f64,
// round once at the original signed i16 boundary and count saturation.
pub(super) fn project(
    weights: &[f32],
    input: &Block,
    bits: i32,
    clamps: &mut ClampCounts,
) -> Vec<i16> {
    let factor = f64::from(input.1) * 2.0_f64.powi(bits - i32::from(input.2));
    weights
        .chunks_exact(input.0.len())
        .map(|row| {
            let dot: f64 = row
                .iter()
                .zip(&input.0)
                .map(|(&w, &x)| f64::from(w) * f64::from(x))
                .sum();
            clamp_i16((dot * factor).round() as i64, &mut clamps.other)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qat::{
        Fractions, QatMode, QuantizedModel, RomLuts, Shape, forward_int_batch, forward_rows,
        synthetic_families,
    };

    #[test]
    fn master_projection_uses_the_activation_scale_and_counts_clamps() {
        let mut c = ClampCounts::default();
        let input = (vec![2, -3], 128, 10);
        let w = [0.5, 0.0, -0.5, 0.0, 1.0, 2.0, 1e6, 0.0, 0.0, 1e6];
        assert_eq!(
            project(&w, &input, 2, &mut c),
            [1, -1, -2, i16::MAX, i16::MIN]
        );
        assert_eq!(c.other, 2);
    }

    #[test]
    fn each_control_reads_only_its_named_masters_and_never_changes_the_input_lookup() {
        let s = Shape {
            dim: 16,
            hidden: 32,
            layers: 2,
            heads: 4,
            kv_heads: 2,
            vocab: 64,
            context: 12,
        };
        let master = synthetic_families(&s, 129);
        let qm =
            QuantizedModel::from_families(&master, s, QatMode::Ternary, Fractions::STOCK, None)
                .unwrap();
        let luts = RomLuts::build(&s);
        let ids = [1, 6, 9, 3, 41];
        let run = |arm: Restore<'_>| {
            forward_rows(&qm, &luts, &ids, 1, ids.len(), None, true, arm)
                .unwrap()
                .logits_q9
        };
        let base = forward_int_batch(&qm, &luts, &ids, 1, ids.len(), None, true).unwrap();
        let refs = Restore::arms(&master).map(|(_, a)| run(a));
        assert_eq!(refs[0], base.logits_q9);
        for i in 1..4 {
            assert_ne!(refs[i], refs[0]);
        }
        // Mutate a single family in the float source after freezing all codes.
        for (family, owner) in [(0, 1), (7, 3), (8, 2), (9, 2)] {
            let mut changed = master.clone();
            changed[family].fill(0.0);
            for (i, (_, arm)) in Restore::arms(&changed).into_iter().enumerate() {
                let got = run(arm);
                assert_eq!(got != refs[i], i == owner, "family {family}, arm {i}");
                if family == 0 && i == owner {
                    assert!(got.iter().all(|&v| v == 0));
                }
            }
        }
        // Replacing the input lookup with zeros would eliminate the residual.
        // Restoring only row 1 must leave every other output row unchanged.
        let mut changed = master.clone();
        changed[0][s.dim..2 * s.dim].fill(0.0);
        let head = run(Restore::Output(&changed[0]));
        for (idx, v) in head.iter().enumerate() {
            if idx % s.vocab == 1 {
                assert_eq!(*v, 0);
            } else {
                assert_eq!(*v, refs[1][idx]);
            }
        }
    }
}
