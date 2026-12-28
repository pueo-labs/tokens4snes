//! Host arithmetic experiment. The stock cartridge always uses nearest-byte probabilities.
use crate::ref_model::{FloatTransformer, IntTransformer, Tokenizer};
use sha2::{Digest, Sha256};
use std::{fmt::Write, path::Path, time::Instant};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Mode {
    Nearest,
    Apportioned,
    Wide,
}

#[derive(Default)]
struct Band {
    rows: usize,
    min: i32,
    max: i32,
    abs_error: u64,
    zero: usize,
    entries: usize,
}

/// Only the fixed 256-position prompt replay retains per-channel data.
#[derive(Default)]
struct PromptTrace {
    digest: Sha256,
    mixes: Vec<[i16; 64]>,
    near_flat: usize,
    sharp: [usize; 8],
    multi_key: usize,
    value_exponents: [u64; 32],
    zero_value_mantissas: u64,
}

fn mix_drift(stock: &[[i16; 64]], alternative: &[[i16; 64]]) -> Result<String, String> {
    if stock.is_empty() || stock.len() != alternative.len() || !stock.len().is_multiple_of(5) {
        return Err("incomplete attention mix trace".into());
    }
    let mut changed = [0usize; 8];
    let mut peaks = [0u16; 8];
    let mut absolute = 0u64;
    let (mut peak, mut location) = (0u16, (0, 0, 0, 0));
    for (i, (reference, observed)) in stock.iter().zip(alternative).enumerate() {
        for ch in 0..64 {
            let delta = reference[ch].abs_diff(observed[ch]);
            let lane = ch % 8;
            changed[lane] += usize::from(delta != 0);
            peaks[lane] = peaks[lane].max(delta);
            absolute += u64::from(delta);
            if delta > peak {
                peak = delta;
                location = (i / 5, i % 5, ch / 8, lane);
            }
        }
    }
    Ok(format!(
        "Post-clamp AV Q11 drift: changed {}/{}, mean absolute {:.3}, lane peaks {peaks:?}, largest {peak} at (position, layer, head, lane) {location:?}.",
        changed.iter().sum::<usize>(),
        stock.len() * 64,
        absolute as f64 / (stock.len() * 64) as f64
    ))
}

pub(crate) struct Study {
    mode: Mode,
    bands: [Band; 4],
    worst: (i32, usize, usize, usize),
    peak_acc: u64,
    terms: [[u64; 6]; 5],
    trace: Option<PromptTrace>,
}

impl Study {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            bands: Default::default(),
            worst: (0, 0, 0, 0),
            peak_acc: 0,
            terms: [[0; 6]; 5],
            trace: None,
        }
    }

    pub(crate) fn alternatives(
        &mut self,
        scores: &[i16],
        lut: &[u16],
        nearest: &[u8],
        layer: usize,
        head: usize,
    ) -> Option<Vec<u16>> {
        let pos = scores.len() - 1;
        if let Some(trace) = &mut self.trace
            && matches!(self.mode, Mode::Nearest)
        {
            for score in scores {
                trace.digest.update(score.to_le_bytes());
            }
            trace.digest.update(nearest);
            if scores.len() > 1 {
                trace.multi_key += 1;
                let range = scores
                    .iter()
                    .max()
                    .unwrap()
                    .abs_diff(*scores.iter().min().unwrap());
                trace.near_flat += usize::from(range <= 1);
                trace.sharp[head] += usize::from(nearest.iter().any(|&p| p >= 230));
            }
        }
        let error = nearest.iter().map(|&p| i32::from(p)).sum::<i32>() - 255;
        let band = &mut self.bands[pos / 64];
        if band.rows == 0 {
            band.min = error;
            band.max = error;
        }
        band.rows += 1;
        band.min = band.min.min(error);
        band.max = band.max.max(error);
        band.abs_error += u64::from(error.unsigned_abs());
        band.zero += nearest.iter().filter(|&&p| p == 0).count();
        band.entries += scores.len();
        if error.abs() > self.worst.0.abs() {
            self.worst = (error, pos, layer, head);
        }
        if matches!(self.mode, Mode::Nearest) {
            return None;
        }
        let weights = crate::ref_model::softmax_weights(scores, lut);
        Some(match self.mode {
            Mode::Apportioned => apportioned(&weights),
            Mode::Wide => {
                let z: u64 = weights.iter().map(|&w| u64::from(w)).sum();
                weights
                    .iter()
                    .map(|&w| ((u64::from(w) * 65280 + z / 2) / z) as u16)
                    .collect()
            }
            Mode::Nearest => unreachable!(),
        })
    }

    pub(crate) fn fraction_bits(&self) -> i32 {
        if matches!(self.mode, Mode::Wide) {
            8
        } else {
            0
        }
    }

    pub(crate) fn observe_term(
        &mut self,
        layer: usize,
        p: i64,
        mantissa: u8,
        exponent: u8,
        min: u8,
        weight: i64,
    ) {
        if !matches!(self.mode, Mode::Nearest) {
            return;
        }
        if let Some(trace) = &mut self.trace {
            if mantissa == 0 {
                trace.zero_value_mantissas += 1;
            } else {
                trace.value_exponents[usize::from(exponent)] += 1;
            }
        }
        let class = if p == 0 {
            0
        } else if mantissa == 0 {
            1
        } else if exponent - min >= 16 {
            2
        } else if exponent - min >= 9 {
            3
        } else if weight == 0 {
            4
        } else {
            5
        };
        self.terms[layer][class] += 1;
    }

    pub(crate) fn observe_acc(&mut self, acc: &[i64; 8]) {
        for value in acc {
            self.peak_acc = self.peak_acc.max(value.unsigned_abs());
        }
    }

    pub(crate) fn layer_receipt(&mut self, mix: &[i16; 64], residual: &[i16], clips: [usize; 2]) {
        if let Some(trace) = &mut self.trace {
            trace.mixes.push(*mix);
            if matches!(self.mode, Mode::Nearest) {
                for value in mix.iter().chain(residual) {
                    trace.digest.update(value.to_le_bytes());
                }
                for count in clips {
                    trace.digest.update((count as u64).to_le_bytes());
                }
            }
        }
    }
}

fn apportioned(weights: &[u32]) -> Vec<u16> {
    let z: u32 = weights.iter().sum();
    let mut values = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    for (index, &w) in weights.iter().enumerate() {
        let scaled = w * 255;
        values.push((scaled / z) as u16);
        remainders.push((std::cmp::Reverse(scaled % z), index));
    }
    let missing = 255 - values.iter().sum::<u16>();
    // On equal remainder the earlier causal position receives the unit.
    remainders.sort_unstable();
    for &(_, index) in remainders.iter().take(usize::from(missing)) {
        values[index] += 1;
    }
    values
}

/// Score the same complete stories for every arithmetic mode. Resetting KV at
/// each story preserves absolute positions and keeps unrelated contexts apart.
fn held_out(
    model: &Path,
    tables: &Path,
    tokenizer: &Tokenizer,
    records: &[&str],
) -> Result<String, String> {
    let mut float = FloatTransformer::load(model)?;
    let mut modes = Vec::new();
    for mode in [Mode::Nearest, Mode::Apportioned, Mode::Wide] {
        modes.push((IntTransformer::load(tables)?, Study::new(mode)));
    }
    let mut bits = [0.0; 3];
    let mut agree = [0usize; 3];
    let mut wins = [0usize; 3];
    let (mut stories, mut bytes, mut positions) = (0, 0, 0);
    for text in records {
        let ids = tokenizer.encode(text, true, false);
        if ids.len() > 257 {
            continue;
        }
        stories += 1;
        bytes += text.len();
        float.reset_cache();
        for (net, _) in &mut modes {
            net.reset_cache();
        }
        let mut losses = [0.0; 3];
        for (pos, pair) in ids.windows(2).enumerate() {
            positions += 1;
            let logits = float.forward(pair[0], pos);
            let best = (0..logits.len())
                .max_by(|&a, &b| logits[a].total_cmp(&logits[b]).then(b.cmp(&a)))
                .unwrap();
            for (idx, (net, study)) in modes.iter_mut().enumerate() {
                let values = net.forward_mass(pair[0], pos, study);
                let id = net.sample_next(&values, 1, 16, 0, &[], false).0;
                agree[idx] += usize::from(id == best);
                let scores: Vec<_> = values.iter().map(|&v| f64::from(v) / 512.0).collect();
                losses[idx] -= crate::ref_model::softmax_f64(&scores)[pair[1]].log2();
            }
        }
        for i in 0..3 {
            bits[i] += losses[i];
            wins[i] += usize::from(losses[i] < losses[0]);
        }
    }
    if (stories, bytes, positions) != (296, 139756, 65241) || bits.iter().any(|x| !x.is_finite()) {
        return Err("unexpected held-out attention geometry or loss".into());
    }
    let mut out = format!(
        "Host integer arithmetic, {stories}/{} complete excerpts, {bytes} bytes and {positions} teacher-forced positions; BOS, no EOS.",
        records.len()
    );
    for (i, (_, study)) in modes.iter().enumerate() {
        write!(out, "\n{:?}: {:.8} bits/byte; {}/{} float top-one; {wins_count}/{stories} excerpts with strictly lower loss than nearest; peak absolute AV accumulator {}.",study.mode,bits[i] / bytes as f64,agree[i],positions,study.peak_acc,wins_count=wins[i]).unwrap();
    }
    Ok(out)
}

const FACT_DISTANCES: [usize; 3] = [0, 10, 20];
const GAME_CLUES: &str = include_str!("../../../test/dialogue/attention-clues.tsv");

fn fact_prompt(
    tok: &Tokenizer,
    prompt: &str,
    before: usize,
    after: usize,
) -> Result<Vec<usize>, String> {
    let (fact, question) = prompt.rsplit_once(". ").ok_or("missing fact boundary")?;
    let prefix = "The room was quiet. ".repeat(before);
    let gap = " The room was quiet.".repeat(after);
    Ok(tok.encode(&format!("{prefix}{fact}.{gap} {question}"), true, false))
}

/// Compare both sides of the public dialogue pairs after identical intervening
/// text. Use whole repeated sentences so every history decodes to ordinary text.
fn fact_retention(tables: &Path, tok: &Tokenizer) -> Result<String, String> {
    let mut net = IntTransformer::load(tables)?;
    let mut out = String::from(
        "Host integer fact retention. Signed margins are mean correct minus foil log probability including EOS.",
    );
    for mode in [Mode::Nearest, Mode::Apportioned, Mode::Wide] {
        let mut study = Study::new(mode);
        let generic =
            FACT_DISTANCES.map(|after| ("dialogue", crate::console_bench::CASES, 0, after));
        let placements = [(0, 0), (0, 18), (9, 9), (18, 0)]
            .map(|(before, after)| ("game clues", GAME_CLUES, before, after));
        for (family, cases, before, after) in generic.into_iter().chain(placements) {
            let mut pairs = 0;
            let mut sides = 0;
            let mut lengths = Vec::new();
            let mut margins = Vec::new();
            for row in cases.lines() {
                let cols: Vec<_> = row.split('\t').collect();
                let [case, first, second, a, b] = cols.as_slice() else {
                    return Err("invalid dialogue fixture".into());
                };
                let replies = [tok.encode(a, false, true), tok.encode(b, false, true)];
                let mut matched = 0;
                for (side, prompt) in [first, second].into_iter().enumerate() {
                    let ids = fact_prompt(tok, prompt, before, after)?;
                    if ids.is_empty()
                        || replies
                            .iter()
                            .any(|r| r.is_empty() || ids.len() + r.len() - 1 > 256)
                    {
                        return Err(format!(
                            "fact study exceeds the stock context in {case} with filler placement {before}/{after}"
                        ));
                    }
                    lengths.push(ids.len());
                    net.reset_cache();
                    let mut base = Vec::new();
                    for (pos, &id) in ids.iter().enumerate() {
                        base = net.forward_mass(id, pos, &mut study);
                    }
                    let snap = net.snapshot_kv();
                    let mut score = [0.0; 2];
                    for (i, reply) in replies.iter().enumerate() {
                        net.restore_kv(&snap)?;
                        let mut logits = base.clone();
                        for (j, &id) in reply.iter().enumerate() {
                            score[i] += crate::tools::token_logp(&logits, id)?;
                            if j + 1 < reply.len() {
                                logits = net.forward_mass(id, ids.len() + j, &mut study);
                            }
                        }
                        score[i] /= reply.len() as f64;
                    }
                    let margin = score[side] - score[1 - side];
                    matched += usize::from(margin > 0.0);
                    margins.push(format!("{case}/{} {margin:+.4}", side + 1));
                }
                pairs += usize::from(matched == 2);
                sides += matched;
            }
            let (min, max) = (lengths.iter().min().unwrap(), lengths.iter().max().unwrap());
            let count = cases.lines().count();
            write!(out, "\n{mode:?}, {family}, filler before/after {before}/{after}, {min}..{max} prompt positions: {pairs}/{count} pairs, {sides}/{} facts. {}", count * 2, margins.join(", ")).unwrap();
        }
    }
    Ok(out)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let model =
        crate::flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let temp = crate::scratch::Scratch::new("mass-study")?;
    let inputs = crate::scratch::Scratch::new("mass-study-inputs")?;
    let (model, tok) = crate::convert::snapshot_pinned(&model, &tok, inputs.path())?;
    crate::convert::convert_stock(&model, &tok, temp.path(), false, false)?;
    let tokenizer = Tokenizer::load(&tok)?;
    if args.iter().any(|arg| arg == "--facts") {
        if args
            .iter()
            .any(|arg| arg == "--corpus" || arg == "--prompt")
        {
            return Err("choose one fact, prompt or corpus study".into());
        }
        return fact_retention(temp.path(), &tokenizer);
    }
    if let Some(corpus) = crate::flag_path(args, "--corpus") {
        if args.iter().any(|arg| arg == "--prompt") {
            return Err("choose either --prompt or --corpus".into());
        }
        let raw = crate::sfc::read_capped(&corpus, 20_000_000)?;
        let records = crate::corpus_eval::stories(&raw)?;
        return held_out(&model, temp.path(), &tokenizer, &records);
    }
    let prompt = crate::flag_value(args, "--prompt").unwrap_or_else(|| "Once upon a time".into());
    let prefix = tokenizer.encode(&prompt, true, false);
    if prefix.len() > 256 {
        return Err("study prompt exceeds 256 positions".into());
    }
    let mut float = FloatTransformer::load(&model)?;
    let mut forced = Vec::new();
    let mut float_ids = Vec::new();
    let mut next = 1;
    for pos in 0..256 {
        let id = prefix.get(pos).copied().unwrap_or(next);
        forced.push(id);
        let logits = float.forward(id, pos);
        next = (0..logits.len())
            .max_by(|&i, &j| logits[i].total_cmp(&logits[j]).then(j.cmp(&i)))
            .ok_or("empty logits")?;
        float_ids.push(next);
    }
    let mut stock = IntTransformer::load(temp.path())?;
    let baseline: Vec<_> = forced
        .iter()
        .enumerate()
        .map(|(pos, &id)| stock.forward(id, pos))
        .collect();
    let stock_cache = stock.pack_prefix_kv(256)?;
    let mut out = format!(
        "Host checkpoint study, float-greedy continuation after {prompt:?}. All three arithmetic modes receive the same 256 input IDs."
    );
    let mut stock_mixes = Vec::new();
    for mode in [Mode::Nearest, Mode::Apportioned, Mode::Wide] {
        let mut model = IntTransformer::load(temp.path())?;
        let mut study = Study::new(mode);
        study.trace = Some(PromptTrace::default());
        let mut float_agree = 0;
        let mut ids = Vec::new();
        let mut max_logit_drift = 0;
        let timer = Instant::now();
        for (pos, &id) in forced.iter().enumerate() {
            let logits = model.forward_mass(id, pos, &mut study);
            let selected = model.sample_next(&logits, 1, 16, 0, &[], false).0;
            float_agree += usize::from(selected == float_ids[pos]);
            ids.push(selected);
            for (&a, &b) in logits.iter().zip(&baseline[pos]) {
                max_logit_drift = max_logit_drift.max((i32::from(a) - i32::from(b)).abs());
            }
        }
        let millis = timer.elapsed().as_millis();
        if matches!(mode, Mode::Nearest)
            && (max_logit_drift != 0 || model.pack_prefix_kv(256)? != stock_cache)
        {
            return Err("instrumentation changed stock logits or cache".into());
        }
        let mut stock_agree = 0;
        for (scores, &id) in baseline.iter().zip(&ids) {
            stock_agree += usize::from(model.sample_next(scores, 1, 16, 0, &[], false).0 == id);
        }
        write!(out,"\n{mode:?}: float top-1 {float_agree}/256, stock top-1 {stock_agree}/256, max logit drift {max_logit_drift} Q9, residual saturations {}, other saturations {}, peak absolute AV accumulator {}, instrumented host {millis} ms.",model.residual_sat,model.other_sat,study.peak_acc).unwrap();
        let mut trace = study.trace.take().unwrap();
        if trace.mixes.len() != 256 * 5 {
            return Err("expected five layer mixes at each prompt position".into());
        }
        if matches!(mode, Mode::Nearest) {
            for id in &ids {
                trace.digest.update((*id as u16).to_le_bytes());
            }
            let mut digest = String::with_capacity(64);
            for byte in trace.digest.finalize() {
                write!(digest, "{byte:02x}").unwrap();
            }
            write!(out, "\nNearest score/probability/mix/residual/clamp/token SHA256 {digest}. Among {} multi-key rows, {} had Q6 score range at most one and {} had a probability of at least 230/255 (by head: {:?}).", trace.multi_key, trace.near_flat, trace.sharp.iter().sum::<usize>(), trace.sharp).unwrap();
            write!(out, "\nVisited V exponents 0..31 for nonzero mantissas: {:?}; zero mantissa visits {}.", trace.value_exponents, trace.zero_value_mantissas).unwrap();
            stock_mixes = trace.mixes;
        } else {
            write!(out, "\n{}", mix_drift(&stock_mixes, &trace.mixes)?).unwrap();
        }
        if matches!(mode, Mode::Nearest) {
            writeln!(out,"\nAV terms by layer (zero probability, zero mantissa, gap >=16, gap 9..15, other rounded zero, live):").unwrap();
            for (layer, classes) in study.terms.iter().enumerate() {
                writeln!(out, "Layer {layer}: {classes:?}").unwrap();
            }
            for (i, b) in study.bands.iter().enumerate() {
                write!(out,"\nPositions {}..{}: {} rows, mass error {}..{}, mean absolute {:.3}, zero bytes {}/{}.",i*64,i*64+63,b.rows,b.min,b.max,b.abs_error as f64/b.rows as f64,b.zero,b.entries).unwrap();
            }
            write!(
                out,
                "\nWorst (mass error, position, layer, head): {:?}.",
                study.worst
            )
            .unwrap();
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lane_drift_keeps_signed_extremes_and_head_coordinates() {
        let mut reference = [[0i16; 64]; 10];
        let mut observed = reference;
        reference[9][63] = i16::MIN;
        observed[9][63] = i16::MAX;
        let report = mix_drift(&reference, &observed).unwrap();
        assert!(report.contains("changed 1/640"), "{report}");
        assert!(report.contains("largest 65535 at (position, layer, head, lane) (1, 4, 7, 7)"));
        assert!(mix_drift(&reference, &observed[..5]).is_err());
    }

    #[test]
    fn checkpoint_prompt_keeps_the_lineage_receipt() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let model = repo.join("models/stories260K.bin");
        let tok = repo.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let report = run(&repo, &[]).unwrap();
        assert!(
            report.contains("46d897349b76698c4169445e09184f1bd62bd0a5c4349c6f4d4b92a23a591942")
        );
    }

    #[test]
    fn paired_prompts_and_scored_replies_fit_the_stock_context() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&path]) {
            return;
        }
        let tok = Tokenizer::load(&path).unwrap();
        let dialogue = FACT_DISTANCES.map(|n| (crate::console_bench::CASES, 0, n));
        let clues = [(0, 0), (0, 18), (9, 9), (18, 0)].map(|(a, b)| (GAME_CLUES, a, b));
        for (cases, before, after) in dialogue.into_iter().chain(clues) {
            for row in cases.lines() {
                let cols: Vec<_> = row.split('\t').collect();
                for prompt in &cols[1..3] {
                    let ids = fact_prompt(&tok, prompt, before, after).unwrap();
                    if before + after == 0 {
                        assert_eq!(ids, tok.encode(prompt, true, false));
                    }
                    for reply in &cols[3..5] {
                        assert!(ids.len() + tok.encode(reply, false, true).len() <= 257);
                    }
                }
            }
        }
    }

    #[test]
    fn uniform_cliff_and_remainder_ties() {
        for (n, mass) in [(169, 338), (170, 340), (171, 171), (256, 256)] {
            let probabilities = crate::ref_model::softmax_u8_lut(&vec![0; n], &[1]);
            assert_eq!(
                probabilities.iter().map(|&v| u32::from(v)).sum::<u32>(),
                mass
            );
            let p = apportioned(&vec![1; n]);
            assert_eq!(p.iter().sum::<u16>(), 255);
            assert!(p.windows(2).all(|w| w[0] >= w[1]));
            if n == 256 {
                assert_eq!(p[255], 0);
                assert!(p[..255].iter().all(|&v| v == 1));
            }
        }
    }
}
