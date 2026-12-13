use crate::Batch;
use crate::assist::TurnTarget;
use burn::tensor::{Device, Tensor, TensorData};

const FLAG: &str = "--prompt-weight";

pub(super) fn has_prompt_weight(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg == FLAG || arg.starts_with("--prompt-weight="))
}

pub(super) fn prompt_weight(args: &[String], replies: bool) -> Result<Option<f64>, String> {
    if args.iter().any(|arg| arg.starts_with("--prompt-weight=")) {
        return Err("use --prompt-weight VALUE with --loss-on replies".into());
    }
    let mut indices = args
        .iter()
        .enumerate()
        .filter_map(|(i, arg)| (arg == FLAG).then_some(i));
    let Some(index) = indices.next() else {
        return Ok(None);
    };
    if indices.next().is_some() || !replies {
        return Err("specify --prompt-weight once, with --loss-on replies".into());
    }
    let value: f64 = args
        .get(index + 1)
        .and_then(|arg| arg.parse().ok())
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or("--prompt-weight requires a finite number from 0 to 1")?;
    Ok(Some(if value == 0.0 { 0.0 } else { value }))
}

pub(super) fn weighted_batch(
    rows: &[(&[usize], &[TurnTarget])],
    prompt_weight: f64,
    dev: &Device,
) -> Result<Batch, String> {
    let t = rows.iter().map(|(ids, _)| ids.len() - 1).max().unwrap();
    let (inputs, targets, weights) = weighted_rows(rows, prompt_weight, t)?;
    let n = weights.len();
    Ok(Batch {
        tokens: Tensor::from_data(TensorData::new(inputs, [rows.len(), t]), dev),
        targets: Tensor::from_data(TensorData::new(targets, [n]), dev),
        weights: Tensor::from_data(TensorData::new(weights, [n]), dev),
    })
}

type WeightedRows = (Vec<i32>, Vec<i32>, Vec<f32>);

/// Normalize the supervised mass within this minibatch. A prompt-only
/// batch has positive mass when prompt weighting is enabled above zero.
fn weighted_rows(
    rows: &[(&[usize], &[TurnTarget])],
    prompt_weight: f64,
    t: usize,
) -> Result<WeightedRows, String> {
    let mut prompt_tokens = 0;
    let mut reply_tokens = 0;
    for &(_, roles) in rows {
        for role in roles {
            match role {
                TurnTarget::Masked => {}
                TurnTarget::Prompt => prompt_tokens += 1,
                TurnTarget::Reply => reply_tokens += 1,
            }
        }
    }
    let mass = reply_tokens as f64 + prompt_tokens as f64 * prompt_weight;
    if mass == 0.0 {
        return Err("--prompt-weight minibatch has no scored targets; try a larger --batch".into());
    }
    let prompt = (prompt_weight / mass) as f32;
    let reply = if reply_tokens > 0 {
        (1.0 / mass) as f32
    } else {
        0.0
    };
    let n = rows.len() * t;
    let (mut inputs, mut targets, mut weights) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    for &(ids, roles) in rows {
        debug_assert_eq!(roles.len(), ids.len() - 1);
        for p in 0..t {
            inputs.push(*ids.get(p).unwrap_or(&0) as i32);
            targets.push(*ids.get(p + 1).unwrap_or(&0) as i32);
            weights.push(match roles.get(p) {
                Some(TurnTarget::Prompt) => prompt,
                Some(TurnTarget::Reply) => reply,
                Some(TurnTarget::Masked) | None => 0.0,
            });
        }
    }
    Ok((inputs, targets, weights))
}

#[cfg(test)]
mod tests {
    use super::*;
    use TurnTarget::{Masked, Prompt, Reply};

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn prompt_weight_requires_one_finite_fraction_in_reply_mode() {
        assert_eq!(prompt_weight(&args(&[]), true).unwrap(), None);
        for value in ["0", "-0", "0.1", "0.3", "1"] {
            let actual = prompt_weight(&args(&[FLAG, value]), true).unwrap().unwrap();
            assert_eq!(actual, value.parse::<f64>().unwrap());
            assert!(!actual.is_sign_negative());
        }
        for value in ["NaN", "inf", "-0.1", "1.01", "oops", "--loss-on"] {
            assert!(prompt_weight(&args(&[FLAG, value]), true).is_err());
        }
        assert!(prompt_weight(&args(&[FLAG]), true).is_err());
        assert!(prompt_weight(&args(&[FLAG, "0", FLAG, "0.1"]), true).is_err());
        assert!(prompt_weight(&args(&[FLAG, "0"]), false).is_err());
        assert!(prompt_weight(&args(&["--prompt-weight=0"]), true).is_err());
    }

    #[test]
    fn weighted_rows_normalize_actual_mass_and_keep_results_and_padding_zero() {
        let rows: &[(&[usize], &[TurnTarget])] = &[
            (&[1, 6, 7, 8], &[Prompt, Masked, Reply]),
            (&[1, 9], &[Reply]),
        ];
        let (input, targets, weights) = weighted_rows(rows, 0.25, 3).unwrap();
        assert_eq!(input, [1, 6, 7, 1, 9, 0]);
        assert_eq!(targets, [6, 7, 8, 9, 0, 0]);
        assert_eq!(weights, [1.0 / 9.0, 0.0, 4.0 / 9.0, 4.0 / 9.0, 0.0, 0.0]);
        assert!((weights.iter().sum::<f32>() - 1.0).abs() < f32::EPSILON);
        assert_eq!(
            weighted_rows(rows, 0.0, 3).unwrap().2,
            [0.0, 0.0, 0.5, 0.5, 0.0, 0.0]
        );
        assert_eq!(weighted_rows(&[(&[1, 6], &[Prompt])], 0.1, 1).unwrap().2, [1.0]);
    }

    #[test]
    fn explicit_weighting_rejects_a_batch_without_supervised_mass() {
        for (roles, weight) in [(&[Prompt][..], 0.0), (&[Masked][..], 1.0)] {
            let error = weighted_rows(&[(&[1, 7], roles)], weight, 1).unwrap_err();
            assert!(error.contains("no scored targets") && error.contains("larger --batch"));
        }
    }
}
