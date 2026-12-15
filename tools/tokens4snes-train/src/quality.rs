//! Data quality weighting and MiniPLM difference sampling (#134).
//!
//! 1. `quality-fit`: trains a lightweight hashed n-gram logistic classifier
//!    (word 1-grams, word 2-grams, and character 4-grams) on local judge runs
//!    or labeled TSVs. Writes a checksummed binary model (`T4SQUAL1`).
//! 2. `quality-score`: scores documents with a `T4SQUAL1` model and computes
//!    soft sample weights that down-weight the weakest `downweight-frac`
//!    (default 15%, never hard-drops).
//! 3. `diff-score`: MiniPLM difference sampling scoring each training document
//!    by `L_ref(doc) - L_teacher(doc)` (higher means the teacher predicts much
//!    better than the small reference -> stronger learning signal) without ever
//!    touching `dev` or `test` splits.

use crate::ckpt::{Checkpoint, sha256_hex};
use crate::corpus::Split;
use crate::corpus_mmap::{CorpusData, MmapSplit};
use crate::model::{self, Params, Rope};
use crate::teach::unescape;
use crate::tok::EXPECTED_SHA256;
use crate::{batch, device, flag, write_new};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const MAGIC: &[u8; 8] = b"T4SQUAL1";

fn fnv1a64(bytes: &[u8], seed: u64) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Extracts sparse hashed feature bucket indices `(bucket, value)` from `text`:
/// lowercased word 1-grams, word 2-grams, and character 4-grams, L2-normalized.
pub fn extract_features(text: &str, buckets: usize) -> Vec<(usize, f32)> {
    assert!(buckets > 0);
    let mut counts: BTreeMap<usize, f32> = BTreeMap::new();
    let lower = text.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for &w in &words {
        let b = (fnv1a64(w.as_bytes(), 0x1111) as usize) % buckets;
        *counts.entry(b).or_insert(0.0) += 1.0;
    }
    for pair in words.windows(2) {
        let mut buf = Vec::with_capacity(pair[0].len() + pair[1].len() + 1);
        buf.extend_from_slice(pair[0].as_bytes());
        buf.push(b'_');
        buf.extend_from_slice(pair[1].as_bytes());
        let b = (fnv1a64(&buf, 0x2222) as usize) % buckets;
        *counts.entry(b).or_insert(0.0) += 1.0;
    }
    let bytes = lower.as_bytes();
    if bytes.len() >= 4 {
        for win in bytes.windows(4) {
            let b = (fnv1a64(win, 0x3333) as usize) % buckets;
            *counts.entry(b).or_insert(0.0) += 0.5;
        }
    }
    let norm = counts.values().map(|v| (*v as f64) * (*v as f64)).sum::<f64>().sqrt();
    if norm > 0.0 {
        let inv = (1.0 / norm) as f32;
        for v in counts.values_mut() {
            *v *= inv;
        }
    }
    counts.into_iter().collect()
}

fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

/// Hashed n-gram linear quality classifier (`T4SQUAL1`).
#[derive(Clone, Debug)]
pub struct QualityModel {
    pub buckets: usize,
    pub bias: f32,
    pub weights: Vec<f32>,
}

impl QualityModel {
    pub fn fit(
        examples: &[(String, bool)],
        buckets: usize,
        epochs: usize,
        lr: f64,
        l2: f64,
        seed: u64,
    ) -> Result<Self, String> {
        if examples.len() < 4 {
            return Err("quality-fit requires at least 4 labeled examples".into());
        }
        if buckets < 64 {
            return Err("--buckets must be at least 64".into());
        }
        let feats: Vec<(Vec<(usize, f32)>, f64)> = examples
            .iter()
            .map(|(txt, pos)| (extract_features(txt, buckets), if *pos { 1.0 } else { 0.0 }))
            .collect();
        let mut weights = vec![0.0f64; buckets];
        let mut bias = 0.0f64;
        let mut order: Vec<usize> = (0..feats.len()).collect();
        let mut rng = if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed };
        let mut next = || -> u64 {
            rng ^= rng >> 12;
            rng ^= rng << 25;
            rng ^= rng >> 27;
            rng.wrapping_mul(0x2545_f491_4f6c_dd1d)
        };
        let mut step = 0usize;
        for _ in 0..epochs.max(1) {
            for i in (1..order.len()).rev() {
                let j = (next() as usize) % (i + 1);
                order.swap(i, j);
            }
            for &idx in &order {
                let (ref fv, y) = feats[idx];
                let mut z = bias;
                for &(b, v) in fv {
                    z += weights[b] * f64::from(v);
                }
                let pred = sigmoid(z);
                let err = pred - y;
                let step_lr = lr / (1.0 + 1e-4 * step as f64);
                bias -= step_lr * err;
                for &(b, v) in fv {
                    let g = err * f64::from(v) + l2 * weights[b];
                    weights[b] -= step_lr * g;
                }
                step += 1;
            }
        }
        Ok(Self {
            buckets,
            bias: bias as f32,
            weights: weights.into_iter().map(|w| w as f32).collect(),
        })
    }

    pub fn score(&self, text: &str) -> f64 {
        let fv = extract_features(text, self.buckets);
        let mut z = f64::from(self.bias);
        for (b, v) in fv {
            z += f64::from(self.weights[b]) * f64::from(v);
        }
        sigmoid(z)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(16 + self.buckets * 4 + 64);
        raw.extend_from_slice(MAGIC);
        raw.extend_from_slice(&(self.buckets as u32).to_le_bytes());
        raw.extend_from_slice(&self.bias.to_le_bytes());
        for &w in &self.weights {
            raw.extend_from_slice(&w.to_le_bytes());
        }
        let digest = sha256_hex(&raw);
        raw.extend_from_slice(digest.as_bytes());
        raw
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 16 + 64 || &raw[..8] != MAGIC {
            return Err("invalid quality model header (expected T4SQUAL1)".into());
        }
        let (body, digest) = raw.split_at(raw.len() - 64);
        let actual = sha256_hex(body);
        if actual.as_bytes() != digest {
            return Err("quality model checksum mismatch".into());
        }
        let buckets = u32::from_le_bytes(body[8..12].try_into().unwrap()) as usize;
        let bias = f32::from_le_bytes(body[12..16].try_into().unwrap());
        let expected_len = 16 + buckets * 4;
        if body.len() != expected_len {
            return Err(format!(
                "quality model length {} disagrees with buckets {buckets}",
                body.len()
            ));
        }
        let weights: Vec<f32> = body[16..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        if !bias.is_finite() || weights.iter().any(|w| !w.is_finite()) {
            return Err("quality model contains nonfinite weights".into());
        }
        Ok(Self {
            buckets,
            bias,
            weights,
        })
    }
}

/// Assigns soft sample weights to `scores`: the bottom `downweight_frac`
/// fraction of documents receives `low_weight` (> 0.0, never hard-dropped)
/// and the rest receive `1.0`.
pub fn soft_downweights(scores: &[f64], downweight_frac: f64, low_weight: f64) -> Result<Vec<f64>, String> {
    if !(0.0..=0.5).contains(&downweight_frac) {
        return Err("--downweight-frac must be in [0.0, 0.5]".into());
    }
    if !(low_weight > 0.0 && low_weight <= 1.0) {
        return Err("--low-weight must be in (0.0, 1.0] (quality weighting never hard-drops)".into());
    }
    if scores.is_empty() {
        return Ok(Vec::new());
    }
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|&a, &b| scores[a].total_cmp(&scores[b]).then_with(|| a.cmp(&b)));
    let cut = ((scores.len() as f64) * downweight_frac).floor() as usize;
    let mut weights = vec![1.0f64; scores.len()];
    for &idx in &order[..cut.min(scores.len())] {
        weights[idx] = low_weight;
    }
    Ok(weights)
}

fn load_labeled_tsv(path: &Path) -> Result<Vec<(String, bool)>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = raw.lines();
    let header = lines.next().ok_or("empty labels TSV")?;
    let cols: Vec<&str> = header.split('\t').collect();
    let txt_col = cols.iter().position(|&c| c == "text").ok_or("TSV missing text column")?;
    let lbl_col = cols
        .iter()
        .position(|&c| c == "label" || c == "pass")
        .ok_or("TSV missing label/pass column")?;
    let mut out = Vec::new();
    for (li, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let text = unescape(
            fields
                .get(txt_col)
                .ok_or_else(|| format!("line {}: missing text", li + 2))?,
        );
        let raw_lbl = fields
            .get(lbl_col)
            .ok_or_else(|| format!("line {}: missing label", li + 2))?
            .trim()
            .to_ascii_lowercase();
        let pos = match raw_lbl.as_str() {
            "1" | "pass" | "good" | "true" => true,
            "0" | "fail" | "bad" | "false" => false,
            other => return Err(format!("line {}: invalid label {other:?}", li + 2)),
        };
        out.push((text, pos));
    }
    Ok(out)
}

fn load_judge_runs(runs: &[String], threshold: f64) -> Result<Vec<(String, bool)>, String> {
    let mut out = Vec::new();
    for dir in runs {
        let dir = Path::new(dir);
        let gen_txt = fs::read_to_string(dir.join("gen.tsv"))
            .map_err(|e| format!("{}: read gen.tsv: {e}", dir.display()))?;
        let mut docs: BTreeMap<u64, String> = BTreeMap::new();
        for line in gen_txt.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 5
                && let Ok(idx) = cols[0].parse::<u64>()
            {
                docs.insert(idx, unescape(cols[4]));
            }
        }
        let judge_txt = fs::read_to_string(dir.join("judge.tsv"))
            .map_err(|e| format!("{}: read judge.tsv: {e}", dir.display()))?;
        for line in judge_txt.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() != 8 || cols[3..7].contains(&"-") {
                continue;
            }
            let Ok(idx) = cols[0].parse::<u64>() else { continue };
            let Some(text) = docs.get(&idx) else { continue };
            let mut sum = 0.0;
            for c in &cols[3..7] {
                sum += c.parse::<f64>().map_err(|_| "invalid score in judge.tsv")?;
            }
            out.push((text.clone(), sum / 4.0 >= threshold));
        }
    }
    Ok(out)
}

/// `quality-fit (--labels FILE | --runs DIR...) --out MODEL.bin [--buckets 65536]
/// [--epochs 12] [--lr 0.5] [--l2 1e-4] [--threshold 3.5] [--seed 1]`
pub fn fit_cli(args: &[String]) -> Result<String, String> {
    let out_path = flag(args, "--out").ok_or("missing --out MODEL.bin")?;
    let buckets: usize = flag(args, "--buckets")
        .map_or(Ok(65_536), |v| v.parse())
        .map_err(|_| "invalid --buckets")?;
    let epochs: usize = flag(args, "--epochs")
        .map_or(Ok(12), |v| v.parse())
        .map_err(|_| "invalid --epochs")?;
    let lr: f64 = flag(args, "--lr")
        .map_or(Ok(0.5), |v| v.parse())
        .map_err(|_| "invalid --lr")?;
    let l2: f64 = flag(args, "--l2")
        .map_or(Ok(1e-4), |v| v.parse())
        .map_err(|_| "invalid --l2")?;
    let threshold: f64 = flag(args, "--threshold")
        .map_or(Ok(3.5), |v| v.parse())
        .map_err(|_| "invalid --threshold")?;
    let seed: u64 = flag(args, "--seed")
        .map_or(Ok(1), |v| v.parse())
        .map_err(|_| "invalid --seed")?;

    let examples = if let Some(lbl_path) = flag(args, "--labels") {
        load_labeled_tsv(Path::new(&lbl_path))?
    } else if let Some(at) = args.iter().position(|a| a == "--runs") {
        let runs: Vec<String> = args[at + 1..]
            .iter()
            .take_while(|a| !a.starts_with("--"))
            .cloned()
            .collect();
        if runs.is_empty() {
            return Err("--runs requires at least one directory".into());
        }
        load_judge_runs(&runs, threshold)?
    } else {
        return Err("quality-fit requires --labels FILE or --runs DIR...".into());
    };

    let pos_count = examples.iter().filter(|e| e.1).count();
    let model = QualityModel::fit(&examples, buckets, epochs, lr, l2, seed)?;
    let correct = examples
        .iter()
        .filter(|(txt, pos)| (model.score(txt) >= 0.5) == *pos)
        .count();
    let bytes = model.to_bytes();
    let digest = sha256_hex(&bytes);
    write_new(&out_path, &bytes)?;
    Ok(format!(
        "quality-fit: trained on {} examples ({} positive, {} negative), buckets={}, train_acc={}/{} ({:.1}%), wrote {out_path} ({digest})",
        examples.len(),
        pos_count,
        examples.len() - pos_count,
        buckets,
        correct,
        examples.len(),
        100.0 * correct as f64 / examples.len() as f64
    ))
}

/// `quality-score --model MODEL.bin --input DOCS.txt --out SCORES.tsv
/// [--downweight-frac 0.15] [--low-weight 0.25]`
/// Reads documents separated by `<|endoftext|>` (or one per nonempty line when
/// no separator is present) and outputs soft weights (never hard-drops).
pub fn score_cli(args: &[String]) -> Result<String, String> {
    let model_path = flag(args, "--model").ok_or("missing --model MODEL.bin")?;
    let input_path = flag(args, "--input").ok_or("missing --input FILE")?;
    let out_path = flag(args, "--out").ok_or("missing --out SCORES.tsv")?;
    let downweight_frac: f64 = flag(args, "--downweight-frac")
        .map_or(Ok(0.15), |v| v.parse())
        .map_err(|_| "invalid --downweight-frac")?;
    let low_weight: f64 = flag(args, "--low-weight")
        .map_or(Ok(0.25), |v| v.parse())
        .map_err(|_| "invalid --low-weight")?;

    let raw_model = fs::read(&model_path).map_err(|e| format!("read {model_path}: {e}"))?;
    let model = QualityModel::from_bytes(&raw_model)?;
    let raw_text = fs::read_to_string(&input_path).map_err(|e| format!("read {input_path}: {e}"))?;
    let docs: Vec<&str> = if raw_text.contains("<|endoftext|>") {
        raw_text
            .split("<|endoftext|>")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        raw_text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    };
    if docs.is_empty() {
        return Err("no documents found in --input".into());
    }

    let scores: Vec<f64> = docs.iter().map(|d| model.score(d)).collect();
    let weights = soft_downweights(&scores, downweight_frac, low_weight)?;
    let downweighted = weights.iter().filter(|&&w| w < 1.0).count();
    let mut tsv = String::from("doc_index\tdoc_sha256\tquality_prob\tsample_weight\n");
    for (i, ((doc, &prob), &w)) in docs.iter().zip(&scores).zip(&weights).enumerate() {
        writeln!(tsv, "{i}\t{}\t{prob:.6}\t{w:.4}", sha256_hex(doc.as_bytes())).unwrap();
    }
    write_new(&out_path, tsv.as_bytes())?;
    Ok(format!(
        "quality-score: scored {} docs, down-weighted {} ({:.1}%) to weight {low_weight:.2} (0 dropped), wrote {out_path}",
        docs.len(),
        downweighted,
        100.0 * downweighted as f64 / docs.len() as f64
    ))
}

#[derive(Clone, Copy, Debug)]
pub struct DiffDoc {
    pub doc_index: usize,
    pub tokens: usize,
    pub ref_nats: f64,
    pub teacher_nats: f64,
    pub diff_nats: f64,
    pub keep: bool,
}

/// Computes MiniPLM difference scores `L_ref(doc) - L_teacher(doc)` on the
/// `train` split of `corpus_dir` (never touches `dev` or `test`).
#[allow(clippy::too_many_arguments)]
pub fn compute_diff_scores(
    corpus_dir: &Path,
    teacher: &Checkpoint,
    reference: &Checkpoint,
    seq: usize,
    max_docs: usize,
    keep_frac: f64,
    loader_memory: bool,
    backend: &str,
) -> Result<Vec<DiffDoc>, String> {
    if !(0.05..=1.0).contains(&keep_frac) {
        return Err("--keep-frac must be in [0.05, 1.0]".into());
    }
    let manifest =
        fs::read(corpus_dir.join("manifest.tsv")).map_err(|e| format!("corpus manifest: {e}"))?;
    let train_data = if loader_memory {
        CorpusData::Memory(Split::read_with_manifest(corpus_dir, "train", &manifest)?)
    } else {
        CorpusData::Mapped(MmapSplit::open_verified(
            corpus_dir,
            "train",
            &manifest,
            EXPECTED_SHA256,
        )?)
    };
    let docs = train_data.doc_count().min(max_docs);
    if docs == 0 {
        return Err("empty train split".into());
    }
    let seq = seq.min(teacher.shape.context).min(reference.shape.context);
    if seq < 2 {
        return Err("seq must be at least 2".into());
    }

    let dev = device(backend)?.without_autodiff();
    let t_flat = model::upload(&teacher.families(), &dev);
    let r_flat = model::upload(&reference.families(), &dev);
    let t_params = Params::view(&t_flat, teacher.shape);
    let r_params = Params::view(&r_flat, reference.shape);
    let t_rope = Rope::new(seq, &teacher.shape, &dev);
    let r_rope = Rope::new(seq, &reference.shape, &dev);

    let mut results = Vec::with_capacity(docs);
    let mut row_buf = Vec::new();
    for d in 0..docs {
        let len = train_data.doc_len(d);
        if len < 2 {
            continue;
        }
        let mut total_tok = 0usize;
        let mut t_nats = 0.0f64;
        let mut r_nats = 0.0f64;
        for s in (0..len - 1).step_by(seq - 1) {
            let win_len = (len - s).min(seq);
            train_data.read_window_usize(d, s, win_len, &mut row_buf);
            let b = batch(&[(&row_buf, 1)], 1.0, &dev);
            let t_logits = model::forward(&t_params, b.tokens.clone(), &t_rope);
            let r_logits = model::forward(&r_params, b.tokens.clone(), &r_rope);
            t_nats += model::loss(t_logits, b.targets.clone(), b.weights.clone())
                .into_scalar::<f32>() as f64;
            r_nats += model::loss(r_logits, b.targets, b.weights).into_scalar::<f32>() as f64;
            total_tok += win_len - 1;
        }
        let mean_t = t_nats / total_tok as f64;
        let mean_r = r_nats / total_tok as f64;
        results.push(DiffDoc {
            doc_index: d,
            tokens: total_tok,
            ref_nats: mean_r,
            teacher_nats: mean_t,
            diff_nats: mean_r - mean_t,
            keep: false,
        });
    }

    // Rank descending by diff_nats = L_ref - L_teacher; mark top keep_frac as keep.
    let mut order: Vec<usize> = (0..results.len()).collect();
    order.sort_by(|&a, &b| {
        results[b]
            .diff_nats
            .total_cmp(&results[a].diff_nats)
            .then_with(|| results[a].doc_index.cmp(&results[b].doc_index))
    });
    let keep_n = ((results.len() as f64) * keep_frac).ceil() as usize;
    for &idx in &order[..keep_n.min(results.len())] {
        results[idx].keep = true;
    }
    Ok(results)
}

/// `diff-score --corpus DIR --teacher BIG.bin --reference SMALL.bin --out SCORES.tsv
/// [--keep-frac 0.35] [--seq 256] [--max-docs N] [--corpus-loader mmap|memory] [--backend cpu|cuda]`
pub fn diff_score_cli(args: &[String]) -> Result<String, String> {
    let corpus = flag(args, "--corpus").ok_or("missing --corpus DIR")?;
    let teacher_path = flag(args, "--teacher").ok_or("missing --teacher BIG.bin")?;
    let ref_path = flag(args, "--reference").ok_or("missing --reference SMALL.bin")?;
    let out_path = flag(args, "--out").ok_or("missing --out SCORES.tsv")?;
    let keep_frac: f64 = flag(args, "--keep-frac")
        .map_or(Ok(0.35), |v| v.parse())
        .map_err(|_| "invalid --keep-frac")?;
    let seq: usize = flag(args, "--seq")
        .map_or(Ok(256), |v| v.parse())
        .map_err(|_| "invalid --seq")?;
    let max_docs: usize = flag(args, "--max-docs")
        .map_or(Ok(usize::MAX), |v| v.parse())
        .map_err(|_| "invalid --max-docs")?;
    let loader_memory = match flag(args, "--corpus-loader").as_deref() {
        None | Some("mmap") => false,
        Some("memory") => true,
        Some(o) => return Err(format!("--corpus-loader {o}: expected mmap or memory")),
    };
    let backend = flag(args, "--backend").unwrap_or_else(|| crate::default_backend().into());

    let teacher = Checkpoint::parse(
        fs::read(&teacher_path).map_err(|e| format!("read {teacher_path}: {e}"))?,
    )?;
    let reference =
        Checkpoint::parse(fs::read(&ref_path).map_err(|e| format!("read {ref_path}: {e}"))?)?;
    let rows = compute_diff_scores(
        Path::new(&corpus),
        &teacher,
        &reference,
        seq,
        max_docs,
        keep_frac,
        loader_memory,
        &backend,
    )?;
    let kept = rows.iter().filter(|r| r.keep).count();
    let mut tsv = String::from("doc_index\ttokens\tref_nats\tteacher_nats\tdiff_nats\tkeep\n");
    for r in &rows {
        writeln!(
            tsv,
            "{}\t{}\t{:.6}\t{:.6}\t{:.6}\t{}",
            r.doc_index,
            r.tokens,
            r.ref_nats,
            r.teacher_nats,
            r.diff_nats,
            u8::from(r.keep)
        )
        .unwrap();
    }
    write_new(&out_path, tsv.as_bytes())?;
    Ok(format!(
        "diff-score: scored {} train docs, kept {kept} ({:.1}%), wrote {out_path}",
        rows.len(),
        100.0 * kept as f64 / rows.len().max(1) as f64
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ckpt::Shape;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-qual-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn quality_classifier_separates_clean_vs_noisy_and_soft_downweights_only() {
        let mut examples = Vec::new();
        for i in 0..20 {
            examples.push((
                format!("The harbor lantern shines bright across pier {i} at calm tide."),
                true,
            ));
            examples.push((
                format!("spam junk broken garbled xxx repeat {i} zzz noise."),
                false,
            ));
        }
        let model = QualityModel::fit(&examples, 4096, 15, 0.8, 1e-4, 7).unwrap();
        let bytes = model.to_bytes();
        let loaded = QualityModel::from_bytes(&bytes).unwrap();
        let good_p = loaded.score("The harbor lantern shines bright at calm tide.");
        let bad_p = loaded.score("spam junk broken garbled zzz noise.");
        assert!(good_p > 0.8 && bad_p < 0.2, "good={good_p} bad={bad_p}");

        // Tampered model checksum must fail closed.
        let mut bad_bytes = bytes;
        bad_bytes[20] ^= 0xff;
        assert!(QualityModel::from_bytes(&bad_bytes).is_err());

        // Soft down-weighting lowers bottom 20% to 0.25 and never sets weight 0.
        let scores = [0.95, 0.90, 0.80, 0.70, 0.60, 0.50, 0.40, 0.30, 0.20, 0.10];
        let w = soft_downweights(&scores, 0.20, 0.25).unwrap();
        assert_eq!(w, vec![1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.25, 0.25]);
        assert!(soft_downweights(&scores, 0.20, 0.0).is_err());
    }

    #[test]
    fn diff_score_ranks_train_documents_deterministically() {
        let dir = temp_dir("diff");
        let corpus = dir.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        let tok = crate::assist::tests::synthetic();
        crate::train::tests::write_tiny_corpus(&corpus, &tok);

        let shape_t = Shape::parse("8,16,2,2,1", 32).unwrap();
        let shape_r = Shape::parse("4,8,1,2,1", 32).unwrap();
        let teacher = Checkpoint::parse(
            Checkpoint::blank(shape_t)
                .with_families(&crate::train::init_scratch(&shape_t, 11))
                .unwrap(),
        )
        .unwrap();
        let reference = Checkpoint::parse(
            Checkpoint::blank(shape_r)
                .with_families(&crate::train::init_scratch(&shape_r, 29))
                .unwrap(),
        )
        .unwrap();

        let scores =
            compute_diff_scores(&corpus, &teacher, &reference, 16, 100, 0.5, false, "cpu").unwrap();
        assert_eq!(scores.len(), 6);
        assert_eq!(scores.iter().filter(|r| r.keep).count(), 3);
        for r in &scores {
            assert!(r.ref_nats.is_finite() && r.teacher_nats.is_finite());
            assert!((r.diff_nats - (r.ref_nats - r.teacher_nats)).abs() < 1e-12);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
