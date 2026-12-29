//! Float-to-cartridge stage ablation with matched denominators and 95% intervals (#96).
//!
//! Evaluates five stages on identical excerpts, UTF-8 byte counts, and positions:
//!   1. float            - full f32 reference
//!   2. int8-weights     - int8 per-row weights, f32 activations/KV/norms
//!   3. int8-acts-legacy - full int8 pipeline with legacy double-round activation quantizer
//!   4. int8-acts-single - full int8 pipeline with #94 single-round activation quantizer
//!   5. cartridge-rule   - canonical IntTransformer + signed 24-bit accumulator check
//!
//! Supports the pinned TinyStories 300-excerpt validation fixture, the 8-passage
//! Eval 1 regression fixture, and sealed text files verified against `test/sealed-manifest.tsv`.

use crate::corpus_eval;
use crate::ref_model::{
    AttentionWindow, FloatTransformer, IntTransformer, Tokenizer,
    candidate::{Candidate, Format, NATIVE_ACC24_LIMIT, Rounding},
    softmax_f64,
};
use crate::sfc::{EXPECTED_MODEL_SHA256, read_capped, sha256_hex};
use crate::stats::{
    BOOTSTRAP_DRAWS, BOOTSTRAP_SEED, PairedUnit, bootstrap_paired_95, wilson_95,
};
use std::{fmt::Write, path::Path};

const TOKENS4NES_EVAL1: &str = "9153df6219061d114ed7be2c5263ede76b63465a58bfac44897de7993054db68";
const STAGE_NAMES: [&str; 5] = [
    "float",
    "int8-weights",
    "int8-acts-legacy",
    "int8-acts-single",
    "cartridge-rule",
];

struct LoadedCorpus {
    split: String,
    unit_note: String,
    digest: String,
    records: Vec<(String, String)>,
}

fn load_corpus(repo: &Path, path: &Path, manifest: Option<&Path>) -> Result<LoadedCorpus, String> {
    let bytes = read_capped(path, 20_000_000)?;
    let digest = sha256_hex(&bytes);
    if digest == TOKENS4NES_EVAL1 {
        let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let records = text
            .lines()
            .enumerate()
            .map(|(i, line)| (format!("eval1-{i:02}"), line.to_owned()))
            .collect();
        return Ok(LoadedCorpus {
            split: "regression-eval1".into(),
            unit_note: "8 passages (provisional passage units)".into(),
            digest,
            records,
        });
    }
    if let Ok(excerpts) = corpus_eval::stories(&bytes) {
        let records = excerpts
            .into_iter()
            .enumerate()
            .map(|(i, s)| (format!("excerpt-{i:03}"), s.to_owned()))
            .collect();
        return Ok(LoadedCorpus {
            split: "val-tinystories300".into(),
            unit_note: "provisional excerpt units".into(),
            digest: corpus_eval::FIXTURE_SHA256.into(),
            records,
        });
    }
    // Otherwise require a verified sealed text entry in test/sealed-manifest.tsv.
    let manifest_path = manifest
        .map(Path::to_path_buf)
        .unwrap_or_else(|| repo.join("test/sealed-manifest.tsv"));
    let manifest_bytes = read_capped(&manifest_path, 1024 * 1024)?;
    let manifest_text = std::str::from_utf8(&manifest_bytes).map_err(|e| e.to_string())?;
    let mut matched_row: Option<(&str, &str, usize)> = None;
    for line in manifest_text.lines().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 8 {
            continue;
        }
        if cols[5] == digest {
            let items: usize = cols[4]
                .parse()
                .map_err(|_| format!("invalid item count in {}", manifest_path.display()))?;
            matched_row = Some((cols[0], cols[1], items));
            break;
        }
    }
    let Some((rel_path, role, expected_items)) = matched_row else {
        return Err(format!(
            "corpus {} (sha256 {digest}) is not a pinned validation fixture or verified entry in {}",
            path.display(),
            manifest_path.display()
        ));
    };
    if !rel_path.ends_with(".txt") {
        return Err(format!(
            "eval-ablation expects a text passage corpus, got {rel_path}"
        ));
    }
    let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    let passages: Vec<(String, String)> = text
        .split("<|endoftext|>")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(i, s)| (format!("{role}-{i:03}"), s.to_owned()))
        .collect();
    if passages.len() != expected_items {
        return Err(format!(
            "sealed corpus {rel_path} has {} passages, manifest expects {expected_items}",
            passages.len()
        ));
    }
    Ok(LoadedCorpus {
        split: role.to_owned(),
        unit_note: format!("verified manifest {rel_path} ({expected_items} passages)"),
        digest,
        records: passages,
    })
}

fn score_logits_pair(
    float_logits: &[f32],
    stage_logits: &[f64],
    target: usize,
) -> (f64, f64, usize, usize, f64) {
    let f_vec: Vec<f64> = float_logits.iter().map(|&v| f64::from(v)).collect();
    let pf = softmax_f64(&f_vec);
    let ps = softmax_f64(stage_logits);
    let f_bits = -pf[target].log2();
    let s_bits = -ps[target].log2();
    let best_f = (0..float_logits.len())
        .max_by(|&a, &b| float_logits[a].total_cmp(&float_logits[b]).then(b.cmp(&a)))
        .unwrap();
    let rank = (0..stage_logits.len())
        .filter(|&i| {
            stage_logits[i] > stage_logits[best_f]
                || (stage_logits[i] == stage_logits[best_f] && i < best_f)
        })
        .count();
    let kl: f64 = pf
        .iter()
        .zip(ps.iter())
        .map(|(&p, &q)| p * (p / q).ln())
        .sum();
    (
        f_bits,
        s_bits,
        usize::from(rank == 0),
        usize::from(rank < 5),
        kl.max(0.0),
    )
}

#[derive(Default)]
struct StageAccum {
    units: Vec<PairedUnit>,
    a_bits: f64,
    b_bits: f64,
    bytes: usize,
    positions: usize,
    top1: usize,
    top5: usize,
    kl: f64,
}

impl StageAccum {
    fn push_unit(&mut self, unit: PairedUnit, top5_hits: usize) {
        self.a_bits += unit.a_num;
        self.b_bits += unit.b_num;
        self.bytes += unit.denominator as usize;
        self.positions += unit.positions;
        self.top1 += unit.matches;
        self.top5 += top5_hits;
        self.kl += unit.kl;
        self.units.push(unit);
    }
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let corpus_path = crate::flag_path(args, "--corpus")
        .ok_or("eval-ablation requires --corpus <validation or sealed text file>")?;
    let manifest_path = crate::flag_path(args, "--sealed-manifest");
    let stock_context = args.iter().any(|a| a == "--stock-context");
    let model =
        crate::flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let expected = crate::flag_value(args, "--model-sha256");

    let loaded = load_corpus(repo, &corpus_path, manifest_path.as_deref())?;

    let tables = crate::scratch::Scratch::new("ablation")?;
    let snapshot = tables.path().join("input.bin");
    std::fs::write(
        &snapshot,
        read_capped(&model, crate::convert::MODEL_READ_CAP)?,
    )
    .map_err(|e| e.to_string())?;
    let meta = crate::convert::convert_candidate(
        &snapshot,
        &tok,
        tables.path(),
        expected.as_deref().unwrap_or(EXPECTED_MODEL_SHA256),
    )?;
    let tokenizer = Tokenizer::load(&tables.path().join("tokenizer.bin"))?;

    let mut stage_float = FloatTransformer::load(&snapshot)?;
    let mut stage_weights = stage_float.weight_only_control(true);
    let mut stage_legacy = Candidate::build(
        &stage_float,
        Format {
            rounding: Rounding::Legacy,
            fractions: [11, 11, 11],
            residual_guard: false,
        },
    )?;
    let mut stage_single = Candidate::build(
        &stage_float,
        Format {
            rounding: Rounding::Single,
            fractions: [11, 11, 11],
            residual_guard: false,
        },
    )?;
    let mut stage_cart = IntTransformer::for_validation(tables.path(), AttentionWindow::FULL)?;

    let mut stages: [StageAccum; 5] = std::array::from_fn(|_| StageAccum::default());
    let mut included = 0usize;
    let mut single_vs_cart_diffs = 0usize;
    let mut cart_residual_sat = 0usize;
    let mut cart_norm_sat = 0usize;
    let mut cart_other_sat = 0usize;

    let max_ids = if stock_context { 257 } else { 513 };
    for (family, record) in &loaded.records {
        let ids = tokenizer.encode(record, true, false);
        if ids.len() > max_ids || ids.len() < 2 {
            continue;
        }
        included += 1;
        stage_float.reset_cache();
        stage_weights.reset_cache();
        stage_legacy.reset_window();
        stage_single.reset_window();
        stage_cart.reset_cache();

        let mut u: [PairedUnit; 5] = std::array::from_fn(|_| PairedUnit {
            split: loaded.split.clone(),
            family: family.clone(),
            denominator: record.len() as f64,
            ..PairedUnit::default()
        });
        let mut top5 = [0usize; 5];

        for (pos, pair) in ids.windows(2).enumerate() {
            let (tok_in, target) = (pair[0], pair[1]);
            let f_lg = stage_float.forward(tok_in, pos);
            let w_lg = stage_weights.forward(tok_in, pos);
            let leg_lg = stage_legacy.forward(tok_in)?;
            let sng_lg = stage_single.forward(tok_in)?;
            let cart_lg = stage_cart.forward(tok_in, pos);
            if sng_lg != cart_lg {
                single_vs_cart_diffs += 1;
            }
            let f_d: Vec<f64> = f_lg.iter().map(|&v| f64::from(v)).collect();
            let w_d: Vec<f64> = w_lg.iter().map(|&v| f64::from(v)).collect();
            let leg_d: Vec<f64> = leg_lg.iter().map(|&v| f64::from(v) / 512.0).collect();
            let sng_d: Vec<f64> = sng_lg.iter().map(|&v| f64::from(v) / 512.0).collect();
            let cart_d: Vec<f64> = cart_lg.iter().map(|&v| f64::from(v) / 512.0).collect();

            for (idx, logits) in [&f_d, &w_d, &leg_d, &sng_d, &cart_d].into_iter().enumerate() {
                let (fb, sb, t1, t5, kl) = score_logits_pair(&f_lg, logits, target);
                u[idx].a_num += fb;
                u[idx].b_num += sb;
                u[idx].positions += 1;
                u[idx].matches += t1;
                u[idx].kl += kl;
                top5[idx] += t5;
            }
        }
        cart_residual_sat += stage_cart.residual_sat;
        cart_norm_sat += stage_cart.norm_sat;
        cart_other_sat += stage_cart.other_sat - stage_cart.norm_sat;
        for (idx, unit) in u.into_iter().enumerate() {
            stages[idx].push_unit(unit, top5[idx]);
        }
    }

    if included == 0 {
        return Err("no passages fit the selected context window".into());
    }
    let ref_bytes = stages[0].bytes;
    let ref_pos = stages[0].positions;
    if stages
        .iter()
        .any(|s| s.bytes != ref_bytes || s.positions != ref_pos)
    {
        return Err("ablation stages diverged in byte or position denominator".into());
    }

    let mut out = format!(
        "Stage ablation, model {} tokenizer {} corpus {} split '{}' ({}, {included}/{} passages, {ref_bytes} bytes, {ref_pos} positions, {})\n",
        meta.model_sha256,
        meta.tok_sha256,
        loaded.digest,
        loaded.split,
        loaded.unit_note,
        loaded.records.len(),
        if stock_context {
            "stock 256-pos context"
        } else {
            "full context up to 512"
        }
    );
    writeln!(
        out,
        "Accumulator width check: static L1 bound {} <= signed 24-bit limit {} ({}), observed peak |dot| {}, 24-bit overflows {}, single-vs-cartridge logit diffs {}",
        stage_single.max_row_bound(),
        NATIVE_ACC24_LIMIT,
        if stage_single.fits_acc24() {
            "fits native signed 24-bit"
        } else {
            "exceeds signed 24-bit"
        },
        stage_single.peak_abs_dot(),
        stage_single.acc24_overflows(),
        single_vs_cart_diffs
    )
    .unwrap();
    writeln!(
        out,
        "Intervals: Wilson 95% on top-1 ({ref_pos} positions); seeded paired 95% bootstrap ({BOOTSTRAP_DRAWS} draws, seed {BOOTSTRAP_SEED}) over {included} independent units"
    )
    .unwrap();

    for (idx, name) in STAGE_NAMES.iter().enumerate() {
        let s = &stages[idx];
        let boot = bootstrap_paired_95(&s.units, BOOTSTRAP_SEED, BOOTSTRAP_DRAWS)?;
        let bpb = s.b_bits / s.bytes as f64;
        let delta_bpb = (s.b_bits - s.a_bits) / s.bytes as f64;
        let top1_pct = 100.0 * s.top1 as f64 / s.positions as f64;
        let kl_mean = s.kl / s.positions as f64;
        let top1_ci = wilson_95(s.top1, s.positions).unwrap();
        let bpb_ci = boot
            .b_ratio
            .map(|r| format!("[{:.6}, {:.6}]", r.lo, r.hi))
            .unwrap_or_else(|| "[n/a]".into());
        let delta_ci = boot
            .delta_ratio
            .map(|r| format!("[{:+.6}, {:+.6}]", r.lo, r.hi))
            .unwrap_or_else(|| "[n/a]".into());
        let kl_ci = boot
            .kl_ratio
            .map(|r| format!("[{:.6}, {:.6}]", r.lo, r.hi))
            .unwrap_or_else(|| "[n/a]".into());
        let clamps = match idx {
            2 => format!(" clamps [res,norm,other]={:?}", stage_legacy.clamps()),
            3 => format!(" clamps [res,norm,other]={:?}", stage_single.clamps()),
            4 => format!(
                " clamps [res,norm,other]=[{cart_residual_sat}, {cart_norm_sat}, {cart_other_sat}]"
            ),
            _ => String::new(),
        };
        writeln!(
            out,
            "  {name:<17} BPB {bpb:.6} {bpb_ci}, delta {delta_bpb:+.6} {delta_ci}, top1 {}/{} ({top1_pct:.4}%) [{:.4}%, {:.4}%], KL {kl_mean:.6} {kl_ci}{clamps}",
            s.top1,
            s.positions,
            top1_ci.lo * 100.0,
            top1_ci.hi * 100.0
        )
        .unwrap();
    }
    Ok(out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_loader_accepts_manifest_entry_and_rejects_unlisted_text() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let sealed = repo.join("test/sealed/domain-text-v1.txt");
        let loaded = load_corpus(&repo, &sealed, None).unwrap();
        assert_eq!(loaded.split, "sealed");
        assert_eq!(loaded.records.len(), 36);

        let scratch = crate::scratch::Scratch::new("ablation-bad").unwrap();
        let bogus = scratch.path().join("bogus.txt");
        std::fs::write(&bogus, "unpinned arbitrary text\n").unwrap();
        let err = load_corpus(&repo, &bogus, None).err().unwrap();
        assert!(err.contains("not a pinned validation fixture"), "{err}");
    }

    #[test]
    fn stage_ablation_matches_single_and_cartridge_on_eval1_when_present() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let model = repo.join("models/stories260K.bin");
        let tok = repo.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let corpus = repo.join("test/corpus/tokens4nes-eval1.txt");
        let args = vec![
            "eval-ablation".into(),
            "--corpus".into(),
            corpus.display().to_string(),
        ];
        let report = run(&repo, &args).unwrap();
        assert!(report.contains("8/8 passages, 814 bytes, 394 positions"), "{report}");
        assert!(report.contains("fits native signed 24-bit"), "{report}");
        assert!(report.contains("single-vs-cartridge logit diffs 0"), "{report}");
        assert!(report.contains("int8-acts-legacy"), "{report}");
        assert!(report.contains("int8-acts-single"), "{report}");
        assert!(report.contains("cartridge-rule"), "{report}");
    }
}
