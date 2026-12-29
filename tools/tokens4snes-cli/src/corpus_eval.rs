//! Teacher-forced, byte-normalized validation for the stock story model.
use crate::ref_model::{AttentionWindow, FloatTransformer, IntTransformer, Tokenizer, softmax_f64};
use std::{fmt::Write, path::Path};

pub(crate) const SOURCE: &str = "94e431816c4cce81ff71e4408ff8d3bda9a42e8d2663986697c3954288cb38b4";
pub(crate) const FIXTURE_SHA256: &str = "8be04e94de0435810c751e86ab8fe9e1566144da600446a3383316bfb57796ab";
const FIXTURE: &str = FIXTURE_SHA256;
const TOKENS4NES_EVAL1: &str = "9153df6219061d114ed7be2c5263ede76b63465a58bfac44897de7993054db68";

pub(crate) fn stories(bytes: &[u8]) -> Result<Vec<&str>, String> {
    let digest = crate::sfc::sha256_hex(bytes);
    if digest != SOURCE && digest != FIXTURE {
        return Err(
            "expected the pinned TinyStories V1 validation source or its 300-story fixture".into(),
        );
    }
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let records: Vec<_> = text
        .split("<|endoftext|>")
        .take(300)
        .map(|s| {
            let s = s.trim();
            if s.len() <= 480 {
                s
            } else {
                let excerpt = &s[..s.floor_char_boundary(480)];
                excerpt.rsplit_once(' ').map_or(excerpt, |(body, _)| body)
            }
        })
        .collect();
    let joined = records.join("\n<|endoftext|>\n") + "\n";
    if crate::sfc::sha256_hex(joined.as_bytes()) != FIXTURE {
        return Err("validation excerpt extraction differs from the pinned fixture".into());
    }
    Ok(records)
}

#[derive(Default)]
struct Metrics {
    positions: usize,
    float_bits: f64,
    integer_bits: f64,
    top1: usize,
    top5: usize,
    kl: f64,
}
impl Metrics {
    fn score(&mut self, target: usize, float: &[f32], int: &[i16]) {
        let pf = softmax_f64(&float.iter().map(|&v| f64::from(v)).collect::<Vec<_>>());
        let pi = softmax_f64(
            &int.iter()
                .map(|&v| f64::from(v) / 512.0)
                .collect::<Vec<_>>(),
        );
        self.positions += 1;
        self.float_bits -= pf[target].log2();
        self.integer_bits -= pi[target].log2();
        let best = (0..float.len())
            .max_by(|&a, &b| float[a].total_cmp(&float[b]).then(b.cmp(&a)))
            .unwrap();
        let rank = (0..int.len())
            .filter(|&i| int[i] > int[best] || (int[i] == int[best] && i < best))
            .count();
        self.top1 += usize::from(rank == 0);
        self.top5 += usize::from(rank < 5);
        self.kl += pf
            .iter()
            .zip(pi)
            .map(|(&p, q)| p * (p / q).ln())
            .sum::<f64>();
    }
}

fn verify_tiny1m_oracle(candidate: &mut FloatTransformer) -> Result<(), String> {
    // Frozen independently with the upstream llama2.c forward path at
    // 350e04fe35433e6d2941dce5a1f53308f87058eb and the pinned tiny1m weights.
    let probes = [
        (1, 403, 13.0828505, -5.5897760),
        (403, 407, 15.5383234, -5.6522589),
        (407, 261, 17.0425606, -9.9466562),
        (278, 309, 11.4905510, -3.3307037),
        (277, 418, 13.2461281, -6.5408688),
    ];
    for (pos, (token, best, high, control)) in probes.into_iter().enumerate() {
        let logits = candidate.forward(token, pos);
        if logits.iter().any(|&x| !x.is_finite() || x > logits[best])
            || (f64::from(logits[best]) - high).abs() > 0.001
            || (f64::from(logits[17]) - control).abs() > 0.001
        {
            return Err(format!("tiny1m float oracle differs at position {pos}"));
        }
    }
    Ok(())
}

fn paired_float_study(
    records: &[&str],
    tokenizer: &Tokenizer,
    stock: &mut FloatTransformer,
    candidate: &mut FloatTransformer,
    candidate_label: &str,
) -> Result<String, String> {
    let context = stock.context().min(candidate.context()).min(crate::ref_model::MAX_POS);
    let mut bits = [0.0; 2];
    let (mut included, mut byte_count, mut positions) = (0, 0, 0);
    let mut candidate_wins = 0;
    let mut units = Vec::new();
    for record in records {
        let ids = tokenizer.encode(record, true, false);
        if ids.len() > context + 1 || ids.len() < 2 {
            continue;
        }
        included += 1;
        byte_count += record.len();
        positions += ids.len() - 1;
        stock.reset_cache();
        candidate.reset_cache();
        let mut loss = [0.0; 2];
        for (pos, pair) in ids.windows(2).enumerate() {
            for (sum, net) in loss.iter_mut().zip([&mut *stock, &mut *candidate]) {
                let scores = net.forward(pair[0], pos);
                let scores: Vec<_> = scores.into_iter().map(f64::from).collect();
                let bits = -softmax_f64(&scores)[pair[1]].log2();
                if !bits.is_finite() {
                    return Err(format!("nonfinite float loss at position {pos}"));
                }
                *sum += bits;
            }
        }
        candidate_wins += usize::from(loss[1] < loss[0]);
        units.push(crate::stats::PairedUnit {
            split: "held-out".into(),
            family: format!("excerpt-{}", units.len()),
            a_num: loss[0],
            b_num: loss[1],
            denominator: record.len() as f64,
            positions: ids.len() - 1,
            matches: 0,
            kl: 0.0,
        });
        for (sum, part) in bits.iter_mut().zip(loss) {
            *sum += part;
        }
    }
    if byte_count == 0 {
        return Err("no complete excerpts fit the common candidate context".into());
    }
    // Resample whole excerpts so both models are scored on the same draw.
    let boot = crate::stats::bootstrap_paired_95(&units, crate::stats::BOOTSTRAP_SEED, crate::stats::BOOTSTRAP_DRAWS)?;
    let span = |i: Option<crate::stats::Interval>| i.map_or_else(|| "unavailable".to_owned(), |i| format!("[{:.6}, {:.6}]", i.lo, i.hi));
    Ok(format!(
        "Float teacher forcing on {included}/{} complete held-out excerpts fitting {context} positions, {byte_count} bytes, {positions} positions. Stock {:.6} BPB, {candidate_label} {:.6} BPB, candidate lower loss on {candidate_wins} excerpts.\nPaired 95% excerpt bootstrap, {} draws, {} excerpts: stock {}, candidate {}, candidate minus stock {:.6} {}.",
        records.len(),
        bits[0] / byte_count as f64,
        bits[1] / byte_count as f64,
        crate::stats::BOOTSTRAP_DRAWS,
        boot.families,
        span(boot.a_ratio),
        span(boot.b_ratio),
        (bits[1] - bits[0]) / byte_count as f64,
        span(boot.delta_ratio)
    ))
}

fn raw_weight_study(
    text: &str,
    tok: &Tokenizer,
    stock: FloatTransformer,
    candidate: FloatTransformer,
) -> Result<String, String> {
    let mut models = [stock, candidate].map(|float| {
        let issue_control = float.weight_only_control(false);
        let all_matrices = float.weight_only_control(true);
        [float, issue_control, all_matrices]
    });
    let mut bits = [[0.0_f64; 3]; 2];
    let mut agreements = [[0usize; 3]; 2];
    let mut positions = 0;
    let mut bytes = 0;
    let mut vocabulary_bytes = 0;
    for record in text.split("<|endoftext|>").take(300) {
        let ids = tok.encode(record.trim(), true, false);
        for net in models.iter_mut().flatten() {
            net.reset_cache();
        }
        for (pos, pair) in ids.windows(2).take(255).enumerate() {
            positions += 1;
            bytes += tok.decode_bytes(pair[0], pair[1]).len();
            vocabulary_bytes += tok.vocab[pair[1]].len();
            for (checkpoint, controls) in models.iter_mut().enumerate() {
                let mut best = [0; 3];
                for (index, net) in controls.iter_mut().enumerate() {
                    let scores = net.forward(pair[0], pos);
                    best[index] = scores
                        .iter()
                        .enumerate()
                        .max_by(|(a, x), (b, y)| x.total_cmp(y).then(b.cmp(a)))
                        .unwrap()
                        .0;
                    let scores: Vec<_> = scores.into_iter().map(f64::from).collect();
                    bits[checkpoint][index] -= softmax_f64(&scores)[pair[1]].log2();
                    agreements[checkpoint][index] += usize::from(best[index] == best[0]);
                }
            }
        }
    }
    let mut report = format!(
        "300 raw stories, at most 255 predictions each, {positions} positions, {bytes} decoded target bytes, {vocabulary_bytes} bytes in stored vocabulary spellings."
    );
    for (checkpoint, name) in ["stock", "tiny1m"].iter().enumerate() {
        for (index, label) in ["float", "int8 projections and classifier", "int8 weights"]
            .iter()
            .enumerate()
        {
            let score = bits[checkpoint][index];
            let loss = score * std::f64::consts::LN_2 / positions as f64;
            write!(
                report,
                "\n{name} {label}: {loss:.6} nats, {:.6} PPL, {:.6} BPB, {:.6} bits per vocabulary-spelling byte",
                loss.exp(), score / bytes as f64, score / vocabulary_bytes as f64
            )
            .unwrap();
            if index > 0 {
                let hits = agreements[checkpoint][index];
                write!(
                    report,
                    ", {hits}/{positions} ({:.4}%) float top-one agreement",
                    hits as f64 * 100.0 / positions as f64
                )
                .unwrap();
            }
        }
    }
    Ok(report)
}

fn load_pinned_float_baseline(
    model: &Path,
    tokenizer: &Path,
) -> Result<(FloatTransformer, Tokenizer), String> {
    let model_raw = crate::sfc::read_capped(model, crate::convert::MODEL_READ_CAP)?;
    let tok_raw = crate::sfc::read_capped(tokenizer, 16384)?;
    if crate::sfc::sha256_hex(&model_raw) != crate::sfc::EXPECTED_MODEL_SHA256
        || crate::sfc::sha256_hex(&tok_raw) != crate::sfc::EXPECTED_TOK_SHA256
    {
        return Err("candidate study requires the pinned stock model and tokenizer".into());
    }
    Ok((
        FloatTransformer::decode_stock(&model_raw)?,
        Tokenizer::from_bytes(&tok_raw)?,
    ))
}

fn evaluation_window(args: &[String]) -> Result<AttentionWindow, String> {
    for flag in ["--window", "--sinks"] {
        if args.iter().filter(|v| *v == flag).count() > 1 || args.last().is_some_and(|v| v == flag) {
            return Err(format!("expected one value for {flag}"));
        }
    }
    let recent = match crate::flag_value(args, "--window").as_deref() {
        None | Some("full") => usize::MAX,
        Some(v) => v
            .parse::<usize>()
            .ok()
            .filter(|n| [60, 64, 108, 112, 140, 144, 202, 206, 252, 256].contains(n))
            .ok_or("--window expects full, 60, 64, 108, 112, 140, 144, 202, 206, 252 or 256")?,
    };
    let sinks = match crate::flag_value(args, "--sinks").as_deref() {
        None | Some("0") => 0,
        Some("4") if recent != usize::MAX => 4,
        _ => return Err("--sinks expects 0 or 4 with a finite window".into()),
    };
    Ok(AttentionWindow { recent, sinks })
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let corpus =
        crate::flag_path(args, "--corpus").ok_or("eval requires --corpus <validation file>")?;
    let window = evaluation_window(args)?;
    let AttentionWindow { recent, sinks } = window;
    let bytes = crate::sfc::read_capped(&corpus, 20_000_000)?;
    let source_hash = crate::sfc::sha256_hex(&bytes);
    let lineage = source_hash == TOKENS4NES_EVAL1;
    let records = if lineage {
        std::str::from_utf8(&bytes)
            .map_err(|e| e.to_string())?
            .lines()
            .collect()
    } else {
        stories(&bytes)?
    };
    let model =
        crate::flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let stock_context = args.iter().any(|a| a == "--stock-context");
    let expected = crate::flag_value(args, "--model-sha256");
    if args.iter().any(|a| a == "--candidate-float" || a == "--candidate-sha256") {
        let candidate = crate::flag_path(args, "--candidate-float")
            .ok_or("--candidate-sha256 requires --candidate-float <checkpoint>")?;
        let candidate_digest = crate::flag_value(args, "--candidate-sha256")
            .ok_or("--candidate-float requires --candidate-sha256 <hex>")?;
        if expected.is_some() || stock_context || recent != usize::MAX || sinks != 0
            || args.iter().any(|a| matches!(a.as_str(), "--tiny1m" | "--raw-stories" | "--samplers"))
        {
            return Err("--candidate-float compares one trainer checkpoint against the pinned stock baseline at full common context".into());
        }
        let (mut stock, tokenizer) = load_pinned_float_baseline(&model, &tok)?;
        let mut candidate = FloatTransformer::load_trainer_candidate(&candidate, &candidate_digest)?;
        let score = paired_float_study(&records, &tokenizer, &mut stock, &mut candidate, "trainer candidate")?;
        return Ok(format!("Float host comparison, candidate {candidate_digest}, corpus {source_hash}\n{score}"));
    }
    if let Some(candidate) = crate::flag_path(args, "--tiny1m") {
        if expected.is_some() || stock_context {
            return Err("--tiny1m has its own pinned checkpoints and context policy".into());
        }
        if recent != usize::MAX || sinks != 0 || args.iter().any(|a| a == "--samplers") {
            return Err("--tiny1m compares two full-context float models only".into());
        }
        let (mut stock, tokenizer) = load_pinned_float_baseline(&model, &tok)?;
        let mut candidate = FloatTransformer::load_tiny1m(&candidate)?;
        if args.iter().any(|a| a == "--raw-stories") {
            if source_hash != SOURCE {
                return Err("--raw-stories requires the full pinned validation source".into());
            }
            return raw_weight_study(
                std::str::from_utf8(&bytes).map_err(|e| e.to_string())?,
                &tokenizer,
                stock,
                candidate,
            );
        }
        verify_tiny1m_oracle(&mut candidate)?;
        return paired_float_study(&records, &tokenizer, &mut stock, &mut candidate, "tiny1m");
    }
    if args.iter().any(|a| a == "--raw-stories") {
        return Err("--raw-stories requires --tiny1m".into());
    }
    let tables = crate::scratch::Scratch::new("corpus")?;
    // Read once so a trainer replacing its checkpoint cannot mix float and integer revisions.
    let snapshot = tables.path().join("input.bin");
    std::fs::write(
        &snapshot,
        crate::sfc::read_capped(&model, crate::convert::MODEL_READ_CAP)?,
    )
    .map_err(|e| e.to_string())?;
    let meta = crate::convert::convert_candidate(
        &snapshot,
        &tok,
        tables.path(),
        expected
            .as_deref()
            .unwrap_or(crate::sfc::EXPECTED_MODEL_SHA256),
    )?;
    let label = if meta.model_sha256 == crate::sfc::EXPECTED_MODEL_SHA256 {
        "stories260K"
    } else {
        "stock-fit candidate"
    };
    let fixture = if lineage { TOKENS4NES_EVAL1 } else { FIXTURE };
    let identity = format!(
        "{label} model {} tokenizer {} fixture {fixture}",
        meta.model_sha256, meta.tok_sha256
    );
    let tokenizer = Tokenizer::load(&tables.path().join("tokenizer.bin"))?;
    if args.iter().any(|a| a == "--samplers") {
        if source_hash != SOURCE || recent != usize::MAX || sinks != 0 || stock_context {
            return Err(
                "--samplers requires the full pinned validation source and full context".into(),
            );
        }
        let comparison = crate::decoding_eval::study(
            std::str::from_utf8(&bytes).map_err(|e| e.to_string())?,
            &records,
            tables.path(),
            &tokenizer,
        )?;
        return Ok(format!("{identity} source {SOURCE}\n{comparison}"));
    }
    let mut f = FloatTransformer::load(&snapshot)?;
    let mut i = IntTransformer::for_validation(tables.path(), window)?;
    let mut metrics = Metrics::default();
    let mut story_units = Vec::with_capacity(records.len());
    let mut by_position = [(0usize, 0.0, 0.0); 8];
    let mut sat = 0;
    let mut byte_count = 0;
    let mut included = 0;
    let stories_total = records.len();
    let split_name = if lineage {
        "regression-eval1"
    } else {
        "val-tinystories300"
    };
    for (story_idx, record) in records.into_iter().enumerate() {
        let ids = tokenizer.encode(record, true, false);
        if stock_context && ids.len() > 257 {
            continue;
        }
        included += 1;
        f.reset_cache();
        i.reset_cache();
        byte_count += record.len();
        if !(2..=513).contains(&ids.len()) {
            return Err("unexpected evaluation token length".into());
        }
        let mut story = Metrics::default();
        for (pos, pair) in ids.windows(2).enumerate() {
            let old = (story.float_bits, story.integer_bits);
            story.score(
                pair[1],
                &f.forward_window(pair[0], pos, window),
                &i.forward(pair[0], pos),
            );
            let bucket = &mut by_position[pos / 64];
            bucket.0 += 1;
            bucket.1 += story.float_bits - old.0;
            bucket.2 += story.integer_bits - old.1;
        }
        metrics.positions += story.positions;
        metrics.float_bits += story.float_bits;
        metrics.integer_bits += story.integer_bits;
        metrics.top1 += story.top1;
        metrics.top5 += story.top5;
        metrics.kl += story.kl;
        story_units.push(crate::stats::PairedUnit {
            split: split_name.into(),
            family: format!("story-{story_idx:03}"),
            a_num: story.float_bits,
            b_num: story.integer_bits,
            denominator: record.len() as f64,
            positions: story.positions,
            matches: story.top1,
            kl: story.kl,
        });
        sat += i.residual_sat;
    }
    let geometry = if lineage {
        (8, 814, 394)
    } else if stock_context {
        (296, 139756, 65241)
    } else {
        (300, 141668, 66296)
    };
    if (included, byte_count, metrics.positions) != geometry || !metrics.kl.is_finite() {
        return Err("validation geometry or probabilities differ".into());
    }
    let n = metrics.positions as f64;
    let b = byte_count as f64;
    let w = if recent == usize::MAX {
        "full".into()
    } else {
        recent.to_string()
    };
    let top1_ci = crate::stats::wilson_95(metrics.top1, metrics.positions).unwrap();
    let top5_ci = crate::stats::wilson_95(metrics.top5, metrics.positions).unwrap();
    let boot = crate::stats::bootstrap_paired_95(
        &story_units,
        crate::stats::BOOTSTRAP_SEED,
        crate::stats::BOOTSTRAP_DRAWS,
    )?;
    let mut result = format!(
        "{identity}\nhost validation, {included}/{stories_total} stories, {byte_count} bytes, {} positions, recent {w}, sinks {sinks}\nfloat BPB {:.6}, int BPB {:.6}, token PPL {:.6}/{:.6}, top1 {:.4}%, top5 {:.4}%, KL {:.6} nats, residual saturations {sat}",
        metrics.positions,
        metrics.float_bits / b,
        metrics.integer_bits / b,
        (metrics.float_bits / n).exp2(),
        (metrics.integer_bits / n).exp2(),
        100.0 * metrics.top1 as f64 / n,
        100.0 * metrics.top5 as f64 / n,
        metrics.kl / n
    );
    if let (Some(fa), Some(ib), Some(db), Some(kc)) = (boot.a_ratio, boot.b_ratio, boot.delta_ratio, boot.kl_ratio) {
        write!(
            result,
            "\n95% intervals ({} excerpts, {} draws, seed {}): float BPB [{:.6}, {:.6}], int BPB [{:.6}, {:.6}], delta [{:+.6}, {:+.6}], top1 Wilson [{:.4}%, {:.4}%], top5 Wilson [{:.4}%, {:.4}%], KL [{:.6}, {:.6}] nats",
            boot.families,
            crate::stats::BOOTSTRAP_DRAWS,
            crate::stats::BOOTSTRAP_SEED,
            fa.lo,
            fa.hi,
            ib.lo,
            ib.hi,
            db.lo,
            db.hi,
            top1_ci.lo * 100.0,
            top1_ci.hi * 100.0,
            top5_ci.lo * 100.0,
            top5_ci.hi * 100.0,
            kc.lo,
            kc.hi
        )
        .unwrap();
    }
    for (bucket, (n, f, i)) in by_position.into_iter().enumerate().filter(|(_, b)| b.0 > 0) {
        write!(
            result,
            "\npositions {}..{} ({n}) float/int bits per token {:.6}/{:.6}",
            bucket * 64,
            bucket * 64 + 63,
            f / n as f64,
            i / n as f64
        )
        .unwrap();
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_accepts_all_planned_pairs_and_rejects_ambiguous_flags() {
        for width in [64, 112, 144, 206, 256] {
            for n in [0, 4] {
                let w = evaluation_window(&["--window".into(), width.to_string(), "--sinks".into(), n.to_string()]).unwrap();
                assert_eq!((w.recent, w.sinks), (width, n));
                if n == 4 {
                    let matched = evaluation_window(&["--window".into(), (width - n).to_string(), "--sinks".into(), "4".into()]).unwrap();
                    assert_eq!(matched.recent + matched.sinks, width);
                }
            }
        }
        for flags in ["--window", "--sinks", "--window 206 --window 64", "--sinks 4", "--window 205", "--window 64 --sinks 3"] {
            assert!(evaluation_window(&flags.split_whitespace().map(String::from).collect::<Vec<_>>()).is_err());
        }
    }

    #[test]
    fn lineage_eval_matches_the_eight_passage_receipt() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let corpus = repo.join("test/corpus/tokens4nes-eval1.txt");
        let fixture = std::fs::read(&corpus).unwrap();
        assert_eq!(crate::sfc::sha256_hex(&fixture), TOKENS4NES_EVAL1);
        let model = repo.join("models/stories260K.bin");
        let tok = repo.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let report = run(&repo, &["--corpus".into(), corpus.display().to_string()]).unwrap();
        assert!(
            report.contains("8/8 stories, 814 bytes, 394 positions"),
            "{report}"
        );
        // Float PPL matches Tokens4NES (5.7208); single-rounding (#94) moves
        // integer PPL from legacy 5.7066 (KL 0.008199) to 5.7366 (KL 0.005709).
        let pair = report
            .split_once("token PPL ")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap();
        let (float, integer) = pair.split_once('/').unwrap();
        assert!(
            (float.parse::<f64>().unwrap() - 5.7208).abs() < 0.00005,
            "{report}"
        );
        assert!(
            (integer.parse::<f64>().unwrap() - 5.7366).abs() < 0.00005,
            "{report}"
        );
        assert!(report.contains("KL 0.005709 nats"), "{report}");
    }
}
