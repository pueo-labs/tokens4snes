//! Paired teacher forcing on the exact document windows used by trainer score.
//! No test split, ROM timings, or promotion decision here.
use crate::corpus_reader::{CorpusSplit, read_verified_split};
use crate::ref_model::{
    FloatTransformer, Tokenizer,
    candidate::{Candidate, Format, NATIVE_ACC24_LIMIT, ResidualStats, Rounding},
};
use crate::sfc::{EXPECTED_TOK_SHA256, read_capped, sha256_hex};
use crate::stats::{
    BOOTSTRAP_DRAWS as DRAWS, BOOTSTRAP_SEED as SEED, PairedUnit, bootstrap_paired_95, wilson_95,
};
use std::{fmt::Write, path::Path};

#[path = "../../reply_mask.rs"]
mod reply_labels;

#[derive(Clone, Copy, Default, Debug)]
struct Totals {
    bytes: usize,
    targets: usize,
    matches: usize,
    float: f64,
    integer: f64,
    kl: f64,
}

impl Totals {
    fn add(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.targets += other.targets;
        self.matches += other.matches;
        self.float += other.float;
        self.integer += other.integer;
        self.kl += other.kl;
    }

    fn metrics(self) -> [f64; 5] {
        let (b, t) = (self.bytes as f64, self.targets as f64);
        [
            self.float / b,
            self.integer / b,
            (self.integer - self.float) / b,
            self.matches as f64 / t,
            self.kl / t,
        ]
    }

    fn score(
        &mut self,
        float: &[f32],
        int: &[i16],
        target: usize,
        bytes: usize,
    ) -> Result<(), String> {
        if float.iter().any(|x| !x.is_finite()) {
            return Err("nonfinite float candidate logits".into());
        }
        // The first maximum wins ties. Keep loss and KL in log space, including
        // positions where a float probability underflows to zero.
        let best = |xs: &[f64]| (1..xs.len()).fold(0, |b, i| if xs[i] > xs[b] { i } else { b });
        let mut f: Vec<_> = float.iter().copied().map(f64::from).collect();
        let mut q: Vec<_> = int.iter().map(|&v| f64::from(v) / 512.).collect();
        self.matches += usize::from(best(&f) == best(&q));
        for logits in [&mut f, &mut q] {
            let hi = logits[best(logits)];
            let z = logits.iter().map(|x| (x - hi).exp()).sum::<f64>().ln();
            for v in logits {
                *v = (*v - hi) - z;
            }
        }
        self.targets += 1;
        self.bytes += bytes;
        self.float -= f[target] / std::f64::consts::LN_2;
        self.integer -= q[target] / std::f64::consts::LN_2;
        self.kl += f
            .into_iter()
            .zip(q)
            .map(|(p, r)| p.exp() * (p - r))
            .sum::<f64>();
        Ok(())
    }
}

/// Resample documents, pooling the original numerators and denominators
/// together each time. The old corpus format lacks a family column.
fn intervals(docs: &[Totals]) -> Option<[(f64, f64); 5]> {
    let units: Vec<PairedUnit> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| PairedUnit {
            split: "dev".into(),
            family: format!("doc-{i:06}"),
            a_num: d.float,
            b_num: d.integer,
            denominator: d.bytes as f64,
            positions: d.targets,
            matches: d.matches,
            kl: d.kl,
        })
        .collect();
    let boot = bootstrap_paired_95(&units, SEED, DRAWS).ok()?;
    Some([
        (boot.a_ratio?.lo, boot.a_ratio?.hi),
        (boot.b_ratio?.lo, boot.b_ratio?.hi),
        (boot.delta_ratio?.lo, boot.delta_ratio?.hi),
        (boot.top1_ratio?.lo, boot.top1_ratio?.hi),
        (boot.kl_ratio?.lo, boot.kl_ratio?.hi),
    ])
}

struct Study {
    docs: Vec<Totals>,
    replies: Vec<Totals>,
    clamps: [usize; 3],
    residuals: ResidualStats,
    bounds: Vec<u32>,
    kv: usize,
    peak_abs_dot: u32,
    acc24_overflows: usize,
}

fn evaluate(
    mut float: FloatTransformer,
    format: Format,
    split: &CorpusSplit,
    tokenizer: &Tokenizer,
    range: std::ops::Range<usize>,
    seq: usize,
) -> Result<Study, String> {
    let mut integer = Candidate::build(&float, format)?;
    let mut docs = Vec::with_capacity(range.len());
    let mut replies = Vec::with_capacity(range.len());
    for i in range {
        let ids = split.doc(i);
        let mask = reply_labels::reply_mask(ids, &tokenizer.vocab);
        let mut totals = Totals::default();
        let mut answer = Totals::default();
        for start in (0..ids.len() - 1).step_by(seq - 1) {
            float.reset_cache();
            integer.reset_window();
            for (pos, pair) in ids[start..].windows(2).take(seq - 1).enumerate() {
                let (token, target) = (usize::from(pair[0]), usize::from(pair[1]));
                let bytes = if target < 3 {
                    0
                } else {
                    tokenizer.decode_bytes(token, target).len()
                };
                let mut scored = Totals::default();
                scored.score(
                    &float.forward(token, pos),
                    &integer.forward(token)?,
                    target,
                    bytes,
                )?;
                totals.add(scored);
                if mask[start + pos + 1] {
                    answer.add(scored);
                }
            }
        }
        docs.push(totals);
        replies.push(answer);
    }
    let peak_abs_dot = integer.peak_abs_dot();
    let acc24_overflows = integer.acc24_overflows();
    Ok(Study {
        docs,
        replies,
        clamps: integer.clamps(),
        residuals: integer.residual_stats().clone(),
        kv: integer.kv_bytes(),
        bounds: integer.row_bounds,
        peak_abs_dot,
        acc24_overflows,
    })
}

fn study(
    model: FloatTransformer,
    format: Format,
    split: &CorpusSplit,
    tokenizer: &Tokenizer,
    range: std::ops::Range<usize>,
    seq: usize,
    threads: usize,
) -> Result<Study, String> {
    if seq > model.context() {
        return Err(format!(
            "--seq {seq} exceeds candidate context {}",
            model.context()
        ));
    }
    if threads == 1 || range.len() == 1 {
        return evaluate(model, format, split, tokenizer, range, seq);
    }
    // Static document ranges keep the reduction order identical on every CPU.
    std::thread::scope(|scope| {
        let chunk = range.len().div_ceil(threads);
        let end = range.end;
        let mut jobs = Vec::new();
        for start in range.step_by(chunk) {
            let copy = model.clone();
            jobs.push(scope.spawn(move || {
                evaluate(
                    copy,
                    format,
                    split,
                    tokenizer,
                    start..end.min(start + chunk),
                    seq,
                )
            }));
        }
        let mut results = jobs
            .into_iter()
            .map(|job| job.join().map_err(|_| "eval-int worker failed")?);
        let mut total = results.next().unwrap()?;
        for result in results {
            let part = result?;
            total.docs.extend(part.docs);
            total.replies.extend(part.replies);
            total.residuals.merge(&part.residuals);
            total.peak_abs_dot = total.peak_abs_dot.max(part.peak_abs_dot);
            total.acc24_overflows += part.acc24_overflows;
            for (n, delta) in total.clamps.iter_mut().zip(part.clamps) {
                *n += delta;
            }
        }
        Ok(total)
    })
}

fn report(result: Study, replies: bool, residual_stats: bool) -> Result<String, String> {
    let max_bound = result.bounds.iter().copied().max().unwrap_or(0);
    let acc24_status = if max_bound <= NATIVE_ACC24_LIMIT {
        format!("fits native signed 24-bit (<= {NATIVE_ACC24_LIMIT})")
    } else {
        format!("exceeds signed 24-bit limit {NATIVE_ACC24_LIMIT}; requires wide/split reduction")
    };
    let mut out = format!(
        "KV payload {} B/position, {} B for 256 positions\nRow partial-sum bounds (classifier then layers) {:?} ({acc24_status}; observed peak |dot| {}, 24-bit overflows {})\ni16 clamps [residual, norm, other] {:?}",
        result.kv,
        result.kv * 256,
        result.bounds,
        result.peak_abs_dot,
        result.acc24_overflows,
        result.clamps
    );
    if residual_stats {
        write!(out, "\n{}", result.residuals).unwrap();
    }
    write!(out, "\nAll targets\n{}", metrics(&result.docs)?).unwrap();
    if replies {
        write!(out, "\nReply targets\n{}", metrics(&result.replies)?).unwrap();
    }
    Ok(out)
}

fn metrics(docs: &[Totals]) -> Result<String, String> {
    let mut total = Totals::default();
    for &doc in docs {
        total.add(doc);
    }
    if total.bytes == 0 {
        return Err("no decoded target bytes in selected dev documents".into());
    }
    let mut out = format!(
        "{} dev documents, {} target bytes, {} targets, {} top-1 matches",
        docs.len(),
        total.bytes,
        total.targets,
        total.matches
    );
    let ranges = intervals(docs);
    if ranges.is_some() {
        write!(
            out,
            "\nProvisional paired 95% document bootstrap, {DRAWS} draws, seed {SEED}, family IDs unavailable"
        )
        .unwrap();
    } else {
        out.push_str("\nDocument interval unavailable (one document or a zero-byte document)");
    }
    for (i, label) in [
        "float BPB",
        "integer BPB",
        "integer minus float BPB",
        "top-1 agreement",
        "mean KL float to integer (nats)",
    ]
    .iter()
    .enumerate()
    {
        write!(out, "\n{label} {:.7}", total.metrics()[i]).unwrap();
        if let Some(r) = ranges {
            write!(out, " [{:.7}, {:.7}]", r[i].0, r[i].1).unwrap();
        }
        if i == 3
            && let Some(w) = wilson_95(total.matches, total.targets)
        {
            write!(out, " (Wilson 95% [{:.7}, {:.7}])", w.lo, w.hi).unwrap();
        }
    }
    Ok(out)
}

pub(crate) struct Inputs {
    pub(crate) net: FloatTransformer,
    pub(crate) tokenizer: Tokenizer,
    pub(crate) digest: String,
    pub(crate) format: Format,
}

pub(crate) fn load_inputs(repo: &Path, args: &[String]) -> Result<Inputs, String> {
    let verb = &args[0];
    let fractions: [i32; 3] = crate::flag_value(args, "--fraction-bits")
        .unwrap_or_else(|| "11,11,11".into())
        .split(',')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid --fraction-bits")?
        .try_into()
        .map_err(|_| "--fraction-bits requires three values")?;
    let rounding = match crate::flag_value(args, "--rounding").as_deref() {
        None | Some("single") => Rounding::Single,
        Some("legacy") => Rounding::Legacy,
        _ => return Err("--rounding expects single or legacy".into()),
    };
    let model =
        crate::flag_path(args, "--model").ok_or_else(|| format!("{verb} requires --model FILE"))?;
    let digest = crate::flag_value(args, "--model-sha256")
        .ok_or_else(|| format!("{verb} requires --model-sha256 HEX"))?
        .to_ascii_lowercase();
    let net = if verb == "probe-cart" {
        FloatTransformer::load_cart_candidate(&model, &digest)?
    } else {
        FloatTransformer::load_trainer_candidate(&model, &digest)?
    };
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let raw = read_capped(&tok, 16384)?;
    if sha256_hex(&raw) != EXPECTED_TOK_SHA256 {
        return Err("expected the pinned tok512 tokenizer".into());
    }
    let tokenizer = Tokenizer::from_bytes(&raw)?;
    Ok(Inputs {
        net,
        tokenizer,
        digest,
        format: Format {
            rounding,
            fractions,
            residual_guard: args.iter().any(|a| a == "--residual-guard"),
        },
    })
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut seen = std::collections::HashSet::new();
    let mut it = args.iter().skip(1);
    while let Some(arg) = it.next() {
        if !seen.insert(arg) {
            return Err(format!("duplicate {arg}"));
        }
        match arg.as_str() {
            "--json" | "--residual-guard" | "--residual-stats" => continue,
            "--repo-root" | "--tokenizer" | "--corpus" | "--model" | "--model-sha256"
            | "--loss-on" | "--eval-docs" | "--offset-docs" | "--seq" | "--rounding"
            | "--fraction-bits" | "--threads" => {
                it.next()
                    .filter(|x| !x.starts_with("--"))
                    .ok_or_else(|| format!("{arg} requires a value"))?;
            }
            _ => return Err(format!("unknown eval-int option {arg}")),
        }
    }
    let number = |name: &str, default: usize, min, max| -> Result<usize, String> {
        let value = crate::flag_value(args, name).unwrap_or_else(|| default.to_string());
        value
            .parse()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("{name} expects {min} through {max}"))
    };
    let seq = number("--seq", 256, 2, 256)?;
    let docs = number("--eval-docs", 2000, 1, usize::MAX)?;
    let threads = number("--threads", 1, 1, 8)?;
    let offset = number("--offset-docs", 0, 0, usize::MAX)?;
    let replies = match crate::flag_value(args, "--loss-on").as_deref() {
        None | Some("all") => false,
        Some("replies") => true,
        _ => return Err("--loss-on expects all or replies".into()),
    };
    let Inputs {
        net,
        tokenizer,
        digest,
        format,
    } = load_inputs(repo, args)?;
    let Format {
        rounding,
        fractions,
        residual_guard,
    } = format;
    let dir = crate::flag_path(args, "--corpus").ok_or("eval-int requires --corpus DIR")?;
    let manifest = read_capped(&dir.join("manifest.tsv"), 16 * 1024 * 1024)?;
    let split = read_verified_split(
        &manifest,
        "dev",
        &read_capped(&dir.join("dev.tok"), 512 * 1024 * 1024)?,
        &read_capped(&dir.join("dev.idx"), 64 * 1024 * 1024)?,
        EXPECTED_TOK_SHA256,
    )?;
    let end = split.starts.len().min(offset.saturating_add(docs));
    if offset >= end {
        return Err("empty dev range".into());
    }
    let result = study(net, format, &split, &tokenizer, offset..end, seq, threads)?;
    let policy = if residual_guard {
        ", residual guard rg5"
    } else {
        ""
    };
    let stats = residual_guard || args.iter().any(|a| a == "--residual-stats");
    Ok(format!(
        "Host int8 study v1, {rounding:?} activation rounding, fraction bits {fractions:?}{policy}, no native parity\nmodel {digest}\ncorpus manifest {} seq {seq} docs {offset}..{end} (end exclusive)\n{}",
        sha256_hex(&manifest),
        report(result, replies, stats)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_use_first_max_and_stay_finite_on_extreme_logits() {
        let mut t = Totals::default();
        t.score(&[0., 0.], &[0, 0], 0, 1).unwrap();
        assert_eq!(t.metrics(), [1., 1., 0., 1., 0.]);
        t.score(&[1., 1.], &[0, 1], 0, 1).unwrap();
        assert_eq!(t.matches, 1);
        t.score(&[f32::MAX, -f32::MAX], &[i16::MIN, i16::MAX], 1, 1)
            .unwrap();
        assert!(t.metrics().into_iter().all(f64::is_finite));
        assert!(t.score(&[f32::NAN], &[0], 0, 1).is_err());
    }

    #[test]
    fn bootstrap_pairs_documents_and_recomputes_ratios() {
        let one = Totals {
            bytes: 1,
            targets: 1,
            matches: 1,
            float: 1.,
            integer: 1.,
            kl: 0.,
        };
        let two = Totals {
            bytes: 9,
            targets: 2,
            matches: 2,
            float: 18.,
            integer: 18.,
            kl: 0.,
        };
        let mut pooled = one;
        pooled.add(two);
        assert_eq!(pooled.metrics(), [1.9, 1.9, 0., 1., 0.]);
        let pair = intervals(&[one, two]).unwrap();
        assert_eq!(pair, [(1., 2.), (1., 2.), (0., 0.), (1., 1.), (0., 0.)]);
        assert!(intervals(&[one]).is_none());
        assert!(intervals(&[one, Totals::default()]).is_none());
    }

    #[test]
    fn rejects_incomplete_or_invalid_study_options() {
        for options in [
            "--seq 1",
            "--seq 257",
            "--eval-docs 0",
            "--threads 0",
            "--threads 9",
            "--seq",
            "--rounding other",
            "--loss-on prompts",
            "--rounding legacy --rounding single",
            "--fraction-bits 7,8",
            "--fraction-bits no",
            "--offset-docs -1",
            "--residual-guard --residual-guard",
            "--residual-stats --residual-stats",
            "--other 1",
        ] {
            let args: Vec<_> = format!("eval-int {options}")
                .split_whitespace()
                .map(String::from)
                .collect();
            let err = run(Path::new("."), &args).unwrap_err();
            assert!(
                err.contains(&options.split_whitespace().next().unwrap()[2..]),
                "{err}"
            );
        }
    }

    #[test]
    fn uneven_windows_count_eos_once_and_parallel_reduction_keeps_order() {
        let tmp = crate::scratch::Scratch::new("study").unwrap();
        let path = tmp.path().join("tiny.bin");
        let mut raw: Vec<_> = [4i32, 2, 1, 2, 1, 512, 4]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        raw.resize(
            28 + 4 * (512 * 4 + 4 + 16 + 8 + 8 + 16 + 4 + 8 + 8 + 8 + 4 + 8),
            0,
        );
        std::fs::write(&path, &raw).unwrap();
        let net = FloatTransformer::load_trainer_candidate(&path, &sha256_hex(&raw)).unwrap();
        let split = CorpusSplit {
            starts: vec![0, 3, 9],
            bytes: vec![1, 4, 2],
            tokens: vec![1, 3, 2, 1, 3, 3, 3, 3, 2, 1, 3, 3, 2],
        };
        let tok = Tokenizer {
            vocab: vec![vec![b'x']; 512],
            scores: vec![0.; 512],
        };
        let fmt = Format {
            rounding: Rounding::Single,
            fractions: [8, 8, 9],
            residual_guard: false,
        };
        let run = |threads| study(net.clone(), fmt, &split, &tok, 1..3, 3, threads).unwrap();
        let one = run(1);
        assert_eq!(one.docs[0].targets, 5);
        assert_eq!(one.docs[1].targets, 3);
        let result = report(one, true, false).unwrap();
        assert!(result.contains("6 target bytes, 8 targets, 8 top-1 matches"));
        assert!(result.contains("integer BPB 12.0000000"));
        assert_eq!(result, report(run(2), true, false).unwrap());
        assert!(!result.contains("residual embedding clamps"));
        let diagnostics = report(run(1), true, true).unwrap();
        assert!(diagnostics.contains("residual embedding clamps 0"));
        assert_eq!(diagnostics, report(run(2), true, true).unwrap());
        // The call starts a new evaluation window, followed by a masked
        // runtime result and another new window containing the answer.
        let conversation = CorpusSplit {
            starts: vec![0],
            bytes: vec![35],
            tokens: vec![1, 4, 5, 6, 7, 2],
        };
        let mut conversation_tok = Tokenizer {
            vocab: tok.vocab.clone(),
            scores: vec![],
        };
        conversation_tok.vocab[4] = b" User: q\n".to_vec();
        conversation_tok.vocab[5] = b"Call: f()\n".to_vec();
        conversation_tok.vocab[6] = b"Result: a\n".to_vec();
        conversation_tok.vocab[7] = b"Bot: a".to_vec();
        let answer = study(
            net.clone(),
            fmt,
            &conversation,
            &conversation_tok,
            0..1,
            2,
            1,
        )
        .unwrap();
        assert_eq!(answer.replies[0].targets, 3);
        assert_eq!(answer.replies[0].bytes, 16);
        assert!(
            report(answer, true, false)
                .unwrap()
                .contains("Reply targets")
        );
        assert!(study(net, fmt, &split, &tok, 0..1, 5, 1).is_err());
    }
}
