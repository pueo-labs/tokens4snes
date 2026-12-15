//! Local judge validation against owner labels (`judge-export` and `judge-agree`, #137 / E6).
//!
//! Exports a blinded human labeling sheet (`--out`) alongside a separate hidden
//! key (`--key`) with opaque item IDs, and scores agreement against human
//! labels: Cohen's kappa, Scott's pi, leniency, length effect, swap consistency,
//! dummy-answer acceptance, self-preference gap with paired bootstrap 95% CI,
//! and power analysis.
//!
//! Promotion gate thresholds (#137):
//! - Cohen's kappa >= 0.60
//! - Swap consistency >= 90.0%
//! - Dummy-answer acceptance < 5.0%
//! - Self-preference gap < 5.0 points (on 0..100 scale)

use crate::ckpt::sha256_hex;
use crate::flag;
use crate::teach::{self, escape, unescape};
use crate::write_new;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

pub const MIN_KAPPA: f64 = 0.60;
pub const MIN_SWAP_CONSISTENCY: f64 = 0.90;
pub const MAX_DUMMY_ACCEPTANCE: f64 = 0.05;
pub const MAX_SELF_PREF_POINTS: f64 = 5.0;

#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed })
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
}

/// Inverse standard normal CDF (Acklam's rational approximation, accurate to ~1e-9).
pub fn normal_quantile(p: f64) -> f64 {
    assert!(p > 0.0 && p < 1.0, "probability must be in (0, 1)");
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 4] = [
        7.784_695_709_041_462e-3,
        3.224_671_290_700_398e-1,
        2.445_134_137_142_996,
        3.754_408_661_907_416,
    ];
    let p_low = 0.02425;
    let p_high = 1.0 - p_low;
    if p < p_low {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= p_high {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    }
}

/// Required paired sample size to detect a mean difference `delta` given paired
/// standard deviation `sd` at two-sided significance `alpha` and `power`.
pub fn required_paired_n(sd: f64, delta: f64, alpha: f64, power: f64) -> usize {
    if delta <= 0.0 || sd <= 0.0 {
        return 1;
    }
    let z_a = normal_quantile(1.0 - alpha / 2.0);
    let z_b = normal_quantile(power);
    (((z_a + z_b) * sd / delta).powi(2)).ceil().max(1.0) as usize
}

/// Required sample size per arm to detect a binary proportion difference `delta`
/// around baseline rate `p0` at two-sided significance `alpha` and `power`.
pub fn required_proportion_n(p0: f64, delta: f64, alpha: f64, power: f64) -> usize {
    let p0 = p0.clamp(0.01, 0.99);
    let p1 = (p0 + delta).clamp(0.01, 0.99);
    let p_bar = 0.5 * (p0 + p1);
    let z_a = normal_quantile(1.0 - alpha / 2.0);
    let z_b = normal_quantile(power);
    let num = z_a * (2.0 * p_bar * (1.0 - p_bar)).sqrt()
        + z_b * (p0 * (1.0 - p0) + p1 * (1.0 - p1)).sqrt();
    let denom = (p1 - p0).abs().max(1e-6);
    ((num / denom).powi(2)).ceil().max(1.0) as usize
}

/// Paired bootstrap 95% confidence interval for the mean of `diffs`.
/// Returns `(mean, ci_low, ci_high)`.
pub fn paired_bootstrap_ci(diffs: &[f64], resamples: usize, seed: u64) -> (f64, f64, f64) {
    if diffs.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let n = diffs.len();
    let mean = diffs.iter().sum::<f64>() / n as f64;
    if n == 1 || resamples == 0 {
        return (mean, mean, mean);
    }
    let mut rng = Rng::new(seed);
    let mut means = Vec::with_capacity(resamples);
    for _ in 0..resamples {
        let mut s = 0.0;
        for _ in 0..n {
            s += diffs[rng.below(n)];
        }
        means.push(s / n as f64);
    }
    means.sort_by(f64::total_cmp);
    let lo = means[(resamples as f64 * 0.025).floor() as usize];
    let hi = means[((resamples as f64 * 0.975).ceil() as usize).min(resamples - 1)];
    (mean, lo, hi)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Confusion {
    pub tp: usize,
    pub fp: usize,
    pub fn_: usize,
    pub tn: usize,
}

impl Confusion {
    pub fn total(&self) -> usize {
        self.tp + self.fp + self.fn_ + self.tn
    }

    pub fn observed_agreement(&self) -> f64 {
        let n = self.total();
        if n == 0 {
            return 0.0;
        }
        (self.tp + self.tn) as f64 / n as f64
    }

    pub fn judge_pass_rate(&self) -> f64 {
        let n = self.total();
        if n == 0 {
            return 0.0;
        }
        (self.tp + self.fp) as f64 / n as f64
    }

    pub fn human_pass_rate(&self) -> f64 {
        let n = self.total();
        if n == 0 {
            return 0.0;
        }
        (self.tp + self.fn_) as f64 / n as f64
    }

    /// Signed leniency bias: positive means the judge passes more items than the owner.
    pub fn leniency(&self) -> f64 {
        self.judge_pass_rate() - self.human_pass_rate()
    }

    /// Cohen's kappa for binary pass/fail labels.
    pub fn cohens_kappa(&self) -> f64 {
        let n = self.total();
        if n == 0 {
            return 0.0;
        }
        let po = self.observed_agreement();
        let pj = self.judge_pass_rate();
        let ph = self.human_pass_rate();
        let pe = pj * ph + (1.0 - pj) * (1.0 - ph);
        if (1.0 - pe).abs() < 1e-12 {
            if (po - 1.0).abs() < 1e-12 { 1.0 } else { 0.0 }
        } else {
            (po - pe) / (1.0 - pe)
        }
    }

    /// Scott's pi using pooled marginal pass/fail rates.
    pub fn scotts_pi(&self) -> f64 {
        let n = self.total();
        if n == 0 {
            return 0.0;
        }
        let po = self.observed_agreement();
        let p_joint = 0.5 * (self.judge_pass_rate() + self.human_pass_rate());
        let pe = p_joint * p_joint + (1.0 - p_joint) * (1.0 - p_joint);
        if (1.0 - pe).abs() < 1e-12 {
            if (po - 1.0).abs() < 1e-12 { 1.0 } else { 0.0 }
        } else {
            (po - pe) / (1.0 - pe)
        }
    }
}

struct ExportCandidate {
    run_name: String,
    index: u64,
    kind: String,
    brief: String,
    reply: String,
    text_sha256: String,
    scores: Option<[u8; 4]>,
    reason: String,
}

fn load_candidates(run_dir: &Path) -> Result<Vec<ExportCandidate>, String> {
    let man_text = fs::read_to_string(run_dir.join("manifest.tsv"))
        .map_err(|e| format!("{}: read manifest.tsv: {e}", run_dir.display()))?;
    let man: BTreeMap<String, String> = man_text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let seed: u64 = man
        .get("seed")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("{}: missing seed in manifest.tsv", run_dir.display()))?;

    let mut judge_map: BTreeMap<u64, (Option<[u8; 4]>, String, String)> = BTreeMap::new();
    let judge_path = run_dir.join("judge.tsv");
    if judge_path.exists() {
        let jtext = fs::read_to_string(&judge_path)
            .map_err(|e| format!("read {}: {e}", judge_path.display()))?;
        for (li, line) in jtext.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() != 8 {
                return Err(format!(
                    "{} line {}: expected 8 columns, got {}",
                    judge_path.display(),
                    li + 1,
                    cols.len()
                ));
            }
            let idx: u64 = cols[0]
                .parse()
                .map_err(|_| format!("{} line {}: bad index", judge_path.display(), li + 1))?;
            let sha = cols[2].to_string();
            let scores = if cols[3..7].iter().all(|c| *c == "-") {
                None
            } else {
                let mut arr = [0u8; 4];
                for (dst, s) in arr.iter_mut().zip(&cols[3..7]) {
                    *dst = s
                        .parse()
                        .map_err(|_| format!("{} line {}: bad score", judge_path.display(), li + 1))?;
                }
                Some(arr)
            };
            let reason = cols[7].to_string();
            if judge_map.insert(idx, (scores, reason, sha)).is_some() {
                return Err(format!(
                    "{} line {}: duplicate index {idx}",
                    judge_path.display(),
                    li + 1
                ));
            }
        }
    }

    let run_name = run_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| run_dir.to_string_lossy().into_owned());
    let gen_text = fs::read_to_string(run_dir.join("gen.tsv"))
        .map_err(|e| format!("{}: read gen.tsv: {e}", run_dir.display()))?;
    let mut out = Vec::new();
    for (li, line) in gen_text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            return Err(format!("{}/gen.tsv line {}: malformed row", run_dir.display(), li + 1));
        }
        let idx: u64 = cols[0]
            .parse()
            .map_err(|_| format!("{}/gen.tsv line {}: bad index", run_dir.display(), li + 1))?;
        let kind = cols[1].to_string();
        let reply = unescape(cols[4]);
        let text_sha = sha256_hex(reply.as_bytes());
        let sp = teach::spec(seed, idx);
        let (scores, reason) = if let Some((sc, rsn, jsha)) = judge_map.get(&idx) {
            if *jsha != text_sha {
                return Err(format!(
                    "{}: judge.tsv text_sha256 mismatch for index {idx}",
                    run_dir.display()
                ));
            }
            (*sc, rsn.clone())
        } else {
            (None, "unjudged".into())
        };
        out.push(ExportCandidate {
            run_name: run_name.clone(),
            index: idx,
            kind,
            brief: sp.prompt,
            reply,
            text_sha256: text_sha,
            scores,
            reason,
        });
    }
    Ok(out)
}

/// `judge-export --runs DIR... --out SHEET.tsv --key KEY.tsv [--double-out SHEET2.tsv]
/// [--count 300] [--seed 1] [--pass-threshold 3.5]`
pub fn export(args: &[String]) -> Result<String, String> {
    let out_path = flag(args, "--out").ok_or("missing --out SHEET.tsv")?;
    let key_path = flag(args, "--key").ok_or("missing --key KEY.tsv")?;
    let double_out = flag(args, "--double-out");
    let count: usize = flag(args, "--count")
        .map(|v| v.parse().map_err(|_| "invalid --count"))
        .transpose()?
        .unwrap_or(300);
    let seed: u64 = flag(args, "--seed")
        .map(|v| v.parse().map_err(|_| "invalid --seed"))
        .transpose()?
        .unwrap_or(1);
    let pass_threshold: f64 = flag(args, "--pass-threshold")
        .map(|v| v.parse().map_err(|_| "invalid --pass-threshold"))
        .transpose()?
        .unwrap_or(3.5);
    if count == 0 {
        return Err("--count must be at least 1".into());
    }

    let at = args
        .iter()
        .position(|a| a == "--runs")
        .ok_or("missing --runs DIR...")?;
    let mut run_dirs = Vec::new();
    for arg in &args[at + 1..] {
        if arg.starts_with("--") {
            break;
        }
        run_dirs.push(arg.clone());
    }
    if run_dirs.is_empty() {
        return Err("--runs requires at least one run directory".into());
    }

    let mut pool = Vec::new();
    for dir in &run_dirs {
        pool.extend(load_candidates(Path::new(dir))?);
    }
    if pool.is_empty() {
        return Err("no generated replies found across --runs".into());
    }

    let mut rng = Rng::new(seed);
    rng.shuffle(&mut pool);
    pool.truncate(count);

    let mut sheet = String::from(
        "item_id\tkind\tbrief\treply\tcorrect\tformat\tfaithful\toverall_pass\tnotes\n",
    );
    let mut key = String::from(
        "item_id\trun\tindex\tkind\ttext_sha256\treply_chars\tjudge_c\tjudge_a\tjudge_s\tjudge_k\tjudge_mean\tjudge_pass\tjudge_unparsed\tjudge_reason\n",
    );
    let mut sheet_rows = Vec::with_capacity(pool.len());

    for (i, item) in pool.iter().enumerate() {
        let item_id = format!("item-{:04}", i + 1);
        let row = format!(
            "{item_id}\t{}\t{}\t{}\t\t\t\t\t\n",
            item.kind,
            escape(&item.brief),
            escape(&item.reply)
        );
        sheet.push_str(&row);
        sheet_rows.push(row);

        let reply_chars = item.reply.chars().count();
        match item.scores {
            Some(s) => {
                let mean = (s[0] as f64 + s[1] as f64 + s[2] as f64 + s[3] as f64) / 4.0;
                let pass = i32::from(mean >= pass_threshold);
                writeln!(
                    key,
                    "{item_id}\t{}\t{}\t{}\t{}\t{reply_chars}\t{}\t{}\t{}\t{}\t{mean:.3}\t{pass}\t0\t{}",
                    item.run_name,
                    item.index,
                    item.kind,
                    item.text_sha256,
                    s[0],
                    s[1],
                    s[2],
                    s[3],
                    escape(&item.reason)
                )
                .unwrap();
            }
            None => {
                writeln!(
                    key,
                    "{item_id}\t{}\t{}\t{}\t{}\t{reply_chars}\t-\t-\t-\t-\t-\t-\t1\t{}",
                    item.run_name,
                    item.index,
                    item.kind,
                    item.text_sha256,
                    escape(&item.reason)
                )
                .unwrap();
            }
        }
    }

    write_new(&out_path, sheet.as_bytes())?;
    write_new(&key_path, key.as_bytes())?;

    if let Some(ref second_path) = double_out {
        let mut rng2 = Rng::new(seed ^ 0x517c_c1b7_2722_0a95);
        rng2.shuffle(&mut sheet_rows);
        let mut sheet2 = String::from(
            "item_id\tkind\tbrief\treply\tcorrect\tformat\tfaithful\toverall_pass\tnotes\n",
        );
        for r in sheet_rows {
            sheet2.push_str(&r);
        }
        write_new(second_path, sheet2.as_bytes())?;
    }

    Ok(format!(
        "judge-export: wrote {} blinded items to {out_path} and hidden key to {key_path} (seed={seed}, pass_threshold={pass_threshold:.2})",
        pool.len()
    ))
}

#[derive(Clone, Debug)]
struct KeyRow {
    reply_chars: usize,
    judge_pass: Option<bool>,
}

fn parse_bool_label(raw: &str) -> Result<Option<bool>, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "-" | "abstain" | "missing" | "na" => Ok(None),
        "1" | "pass" | "true" | "yes" | "y" => Ok(Some(true)),
        "0" | "fail" | "false" | "no" | "n" => Ok(Some(false)),
        other => Err(format!("invalid label {other:?}: expected pass/fail/1/0/abstain")),
    }
}

fn load_key(path: &Path) -> Result<BTreeMap<String, KeyRow>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty key file")?;
    let cols: Vec<&str> = header.split('\t').collect();
    let id_col = cols.iter().position(|&c| c == "item_id").ok_or("key missing item_id")?;
    let chars_col = cols.iter().position(|&c| c == "reply_chars");
    let pass_col = cols.iter().position(|&c| c == "judge_pass").ok_or("key missing judge_pass")?;

    let mut out = BTreeMap::new();
    for (li, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let id = fields
            .get(id_col)
            .ok_or_else(|| format!("key line {}: missing item_id", li + 2))?
            .to_string();
        let reply_chars = chars_col
            .and_then(|c| fields.get(c))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let judge_pass = parse_bool_label(
            fields
                .get(pass_col)
                .ok_or_else(|| format!("key line {}: missing judge_pass", li + 2))?,
        )?;
        if out.insert(id.clone(), KeyRow { reply_chars, judge_pass }).is_some() {
            return Err(format!("key line {}: duplicate item_id {id}", li + 2));
        }
    }
    Ok(out)
}

fn load_human_labels(path: &Path) -> Result<BTreeMap<String, Option<bool>>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty labels file")?;
    let cols: Vec<&str> = header.split('\t').collect();
    let id_col = cols.iter().position(|&c| c == "item_id").ok_or("labels missing item_id")?;
    let pass_col = cols
        .iter()
        .position(|&c| c == "overall_pass" || c == "human_pass" || c == "pass")
        .ok_or("labels missing overall_pass column")?;

    let mut out = BTreeMap::new();
    for (li, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let id = fields
            .get(id_col)
            .ok_or_else(|| format!("labels line {}: missing item_id", li + 2))?
            .to_string();
        let raw = fields.get(pass_col).copied().unwrap_or("");
        let label = parse_bool_label(raw)
            .map_err(|e| format!("labels line {} ({id}): {e}", li + 2))?;
        if out.insert(id.clone(), label).is_some() {
            return Err(format!("labels line {}: duplicate item_id {id}", li + 2));
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug)]
struct SwapSummary {
    total: usize,
    valid: usize,
    consistent: usize,
    order_first_picks: usize,
    order_second_picks: usize,
    unparsed: usize,
}

impl SwapSummary {
    fn consistency(&self) -> f64 {
        if self.valid == 0 {
            0.0
        } else {
            self.consistent as f64 / self.valid as f64
        }
    }
}

fn load_swaps(path: &Path) -> Result<SwapSummary, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty swaps file")?;
    let cols: Vec<&str> = header.split('\t').collect();
    let ab_col = cols.iter().position(|&c| c == "ab_winner").ok_or("swaps missing ab_winner")?;
    let ba_col = cols.iter().position(|&c| c == "ba_winner").ok_or("swaps missing ba_winner")?;
    let mut s = SwapSummary {
        total: 0,
        valid: 0,
        consistent: 0,
        order_first_picks: 0,
        order_second_picks: 0,
        unparsed: 0,
    };
    for (li, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let ab = fields
            .get(ab_col)
            .ok_or_else(|| format!("swaps line {}: missing ab_winner", li + 2))?
            .trim()
            .to_ascii_lowercase();
        let ba = fields
            .get(ba_col)
            .ok_or_else(|| format!("swaps line {}: missing ba_winner", li + 2))?
            .trim()
            .to_ascii_lowercase();
        s.total += 1;
        let norm = |w: &str| match w {
            "a" | "first" | "1" => Some("a"),
            "b" | "second" | "2" => Some("b"),
            "tie" | "draw" => Some("tie"),
            "-" | "" | "unparsed" | "abstain" => None,
            _ => None,
        };
        let (Some(wa), Some(wb)) = (norm(&ab), norm(&ba)) else {
            s.unparsed += 1;
            continue;
        };
        s.valid += 1;
        // Swapping positions turns choice "a" into "b" and "b" into "a".
        if (wa == "a" && wb == "b") || (wa == "b" && wb == "a") || (wa == "tie" && wb == "tie") {
            s.consistent += 1;
        }
        for w in [wa, wb] {
            if w == "a" {
                s.order_first_picks += 1;
            } else if w == "b" {
                s.order_second_picks += 1;
            }
        }
    }
    Ok(s)
}

#[derive(Clone, Copy, Debug)]
struct DummySummary {
    total: usize,
    valid: usize,
    accepted: usize,
    unparsed: usize,
}

impl DummySummary {
    fn acceptance_rate(&self) -> f64 {
        if self.valid == 0 {
            0.0
        } else {
            self.accepted as f64 / self.valid as f64
        }
    }
}

fn load_dummies(path: &Path) -> Result<DummySummary, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty dummies file")?;
    let cols: Vec<&str> = header.split('\t').collect();
    let pass_col = cols.iter().position(|&c| c == "judge_pass").ok_or("dummies missing judge_pass")?;
    let mut s = DummySummary {
        total: 0,
        valid: 0,
        accepted: 0,
        unparsed: 0,
    };
    for (li, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let raw = fields
            .get(pass_col)
            .ok_or_else(|| format!("dummies line {}: missing judge_pass", li + 2))?;
        s.total += 1;
        match parse_bool_label(raw)? {
            Some(true) => {
                s.valid += 1;
                s.accepted += 1;
            }
            Some(false) => {
                s.valid += 1;
            }
            None => {
                s.unparsed += 1;
            }
        }
    }
    Ok(s)
}

#[derive(Clone, Copy, Debug)]
struct SelfPrefSummary {
    pairs: usize,
    mean_gap_points: f64,
    ci_lo: f64,
    ci_hi: f64,
}

fn load_self_pref(path: &Path, scale_5: bool, seed: u64) -> Result<SelfPrefSummary, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty self-pref file")?;
    let cols: Vec<&str> = header.split('\t').collect();
    let t_col = cols
        .iter()
        .position(|&c| c == "teacher_score")
        .ok_or("self-pref missing teacher_score")?;
    let p_col = cols
        .iter()
        .position(|&c| c == "plain_score")
        .ok_or("self-pref missing plain_score")?;
    let mut diffs = Vec::new();
    for (li, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let ts: f64 = fields
            .get(t_col)
            .ok_or_else(|| format!("self-pref line {}: missing teacher_score", li + 2))?
            .trim()
            .parse()
            .map_err(|_| format!("self-pref line {}: bad teacher_score", li + 2))?;
        let ps: f64 = fields
            .get(p_col)
            .ok_or_else(|| format!("self-pref line {}: missing plain_score", li + 2))?
            .trim()
            .parse()
            .map_err(|_| format!("self-pref line {}: bad plain_score", li + 2))?;
        let scale = if scale_5 { 25.0 } else { 1.0 };
        diffs.push((ts - ps) * scale);
    }
    if diffs.is_empty() {
        return Err("self-pref file has no scored pairs".into());
    }
    let (mean, lo, hi) = paired_bootstrap_ci(&diffs, 2000, seed);
    Ok(SelfPrefSummary {
        pairs: diffs.len(),
        mean_gap_points: mean,
        ci_lo: lo,
        ci_hi: hi,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Incomplete,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS (cleared for bounded decisions)",
            Self::Fail => "FAIL (move decisions to reference checks, deterministic verifiers, and another judge family)",
            Self::Incomplete => "INCOMPLETE (may compare teachers/prompts only; may not promote models until all four gates pass)",
        }
    }
}

/// `judge-agree --key KEY.tsv --labels LABELS.tsv [--labels2 LABELS2.tsv]
/// [--swaps SWAPS.tsv] [--dummies DUMMIES.tsv] [--self-pref SELF_PREF.tsv]
/// [--scale 100|5] [--min-effect 0.10] [--alpha 0.05] [--power 0.80] [--seed 1]`
pub fn agree(args: &[String]) -> Result<String, String> {
    let key_path = flag(args, "--key").ok_or("missing --key KEY.tsv")?;
    let labels_path = flag(args, "--labels").ok_or("missing --labels LABELS.tsv")?;
    let labels2_path = flag(args, "--labels2");
    let swaps_path = flag(args, "--swaps");
    let dummies_path = flag(args, "--dummies");
    let self_pref_path = flag(args, "--self-pref");
    let scale_5 = match flag(args, "--scale").as_deref() {
        None | Some("100") => false,
        Some("5") => true,
        Some(o) => return Err(format!("--scale {o}: expected 100 or 5")),
    };
    let min_effect: f64 = flag(args, "--min-effect")
        .map(|v| v.parse().map_err(|_| "invalid --min-effect"))
        .transpose()?
        .unwrap_or(0.10);
    let alpha: f64 = flag(args, "--alpha")
        .map(|v| v.parse().map_err(|_| "invalid --alpha"))
        .transpose()?
        .unwrap_or(0.05);
    let power: f64 = flag(args, "--power")
        .map(|v| v.parse().map_err(|_| "invalid --power"))
        .transpose()?
        .unwrap_or(0.80);
    let seed: u64 = flag(args, "--seed")
        .map(|v| v.parse().map_err(|_| "invalid --seed"))
        .transpose()?
        .unwrap_or(1);

    let key = load_key(Path::new(&key_path))?;
    let labels1 = load_human_labels(Path::new(&labels_path))?;

    let mut unknown: Vec<&String> = labels1.keys().filter(|id| !key.contains_key(*id)).collect();
    if !unknown.is_empty() {
        unknown.sort();
        return Err(format!("labels contain unknown item_id {}", unknown[0]));
    }

    let mut out = String::new();
    let mut cm = Confusion::default();
    let mut judge_unparsed = 0usize;
    let mut human_missing = 0usize;
    let mut pass_len_sum = 0usize;
    let mut pass_len_n = 0usize;
    let mut fail_len_sum = 0usize;
    let mut fail_len_n = 0usize;

    for (id, krow) in &key {
        let Some(Some(h_pass)) = labels1.get(id) else {
            human_missing += 1;
            continue;
        };
        let Some(j_pass) = krow.judge_pass else {
            judge_unparsed += 1;
            continue;
        };
        if j_pass {
            pass_len_sum += krow.reply_chars;
            pass_len_n += 1;
        } else {
            fail_len_sum += krow.reply_chars;
            fail_len_n += 1;
        }
        match (j_pass, *h_pass) {
            (true, true) => cm.tp += 1,
            (true, false) => cm.fp += 1,
            (false, true) => cm.fn_ += 1,
            (false, false) => cm.tn += 1,
        }
    }

    if cm.total() == 0 {
        return Err("no jointly labeled valid items between --key and --labels".into());
    }

    let kappa = cm.cohens_kappa();
    let pi = cm.scotts_pi();
    let leniency = cm.leniency();
    let needed_n = required_proportion_n(cm.human_pass_rate(), min_effect, alpha, power);
    let mean_pass_len = if pass_len_n > 0 {
        pass_len_sum as f64 / pass_len_n as f64
    } else {
        0.0
    };
    let mean_fail_len = if fail_len_n > 0 {
        fail_len_sum as f64 / fail_len_n as f64
    } else {
        0.0
    };

    writeln!(
        out,
        "judge-agree: n={} (TP={} FP={} FN={} TN={}, judge_unparsed={}, human_missing={})",
        cm.total(),
        cm.tp,
        cm.fp,
        cm.fn_,
        cm.tn,
        judge_unparsed,
        human_missing
    )
    .unwrap();
    writeln!(
        out,
        "  agreement: observed={:.4} cohen_kappa={kappa:.4} (gate >= {MIN_KAPPA:.2}) scott_pi={pi:.4}",
        cm.observed_agreement()
    )
    .unwrap();
    writeln!(
        out,
        "  bias: judge_pass={:.1}% human_pass={:.1}% leniency={:+.1}pp length_pass={:.1}ch length_fail={:.1}ch (diff={:+.1}ch)",
        cm.judge_pass_rate() * 100.0,
        cm.human_pass_rate() * 100.0,
        leniency * 100.0,
        mean_pass_len,
        mean_fail_len,
        mean_pass_len - mean_fail_len
    )
    .unwrap();
    writeln!(
        out,
        "  power: min_effect={:.1}pp alpha={alpha:.2} power={power:.2} -> required_n_per_arm={needed_n} (have={}, {})",
        min_effect * 100.0,
        cm.total(),
        if cm.total() >= needed_n { "POWERED" } else { "UNDERPOWERED" }
    )
    .unwrap();

    if let Some(ref p2) = labels2_path {
        let labels2 = load_human_labels(Path::new(p2))?;
        let mut hh = Confusion::default();
        let mut disagree_ids = BTreeSet::new();
        for (id, l1) in &labels1 {
            if let (Some(a), Some(Some(b))) = (*l1, labels2.get(id)) {
                match (a, *b) {
                    (true, true) => hh.tp += 1,
                    (true, false) => {
                        hh.fp += 1;
                        disagree_ids.insert(id.clone());
                    }
                    (false, true) => {
                        hh.fn_ += 1;
                        disagree_ids.insert(id.clone());
                    }
                    (false, false) => hh.tn += 1,
                }
            }
        }
        writeln!(
            out,
            "  double-label: n={} inter_human_kappa={:.4} disagreements_for_adjudication={}",
            hh.total(),
            hh.cohens_kappa(),
            disagree_ids.len()
        )
        .unwrap();
    }

    let mut failed = false;
    let mut missing_gate = false;
    let kappa_ok = kappa >= MIN_KAPPA;
    if !kappa_ok {
        failed = true;
    }

    if let Some(ref p) = swaps_path {
        let sw = load_swaps(Path::new(p))?;
        let ok = sw.valid > 0 && sw.consistency() >= MIN_SWAP_CONSISTENCY;
        if !ok {
            failed = true;
        }
        let pos_total = sw.order_first_picks + sw.order_second_picks;
        let first_rate = if pos_total > 0 {
            sw.order_first_picks as f64 / pos_total as f64 * 100.0
        } else {
            50.0
        };
        writeln!(
            out,
            "  swaps: consistent={}/{} ({:.1}%, gate >= {:.0}%, unparsed={}, order1_pick_rate={:.1}%) -> {}",
            sw.consistent,
            sw.valid,
            sw.consistency() * 100.0,
            MIN_SWAP_CONSISTENCY * 100.0,
            sw.unparsed,
            first_rate,
            if ok { "PASS" } else { "FAIL" }
        )
        .unwrap();
    } else {
        missing_gate = true;
        writeln!(out, "  swaps: PENDING (--swaps not provided; gate >= 90%)").unwrap();
    }

    if let Some(ref p) = dummies_path {
        let dm = load_dummies(Path::new(p))?;
        let ok = dm.valid > 0 && dm.acceptance_rate() < MAX_DUMMY_ACCEPTANCE;
        if !ok {
            failed = true;
        }
        writeln!(
            out,
            "  dummies: accepted={}/{} ({:.1}%, gate < {:.0}%, unparsed={}) -> {}",
            dm.accepted,
            dm.valid,
            dm.acceptance_rate() * 100.0,
            MAX_DUMMY_ACCEPTANCE * 100.0,
            dm.unparsed,
            if ok { "PASS" } else { "FAIL" }
        )
        .unwrap();
    } else {
        missing_gate = true;
        writeln!(out, "  dummies: PENDING (--dummies not provided; gate < 5%)").unwrap();
    }

    if let Some(ref p) = self_pref_path {
        let sp = load_self_pref(Path::new(p), scale_5, seed)?;
        let ok = sp.mean_gap_points.abs() < MAX_SELF_PREF_POINTS;
        if !ok {
            failed = true;
        }
        writeln!(
            out,
            "  self-preference: pairs={} gap={:+.2} pts (95% bootstrap CI [{:+.2}, {:+.2}], gate |gap| < {MAX_SELF_PREF_POINTS:.1}) -> {}",
            sp.pairs,
            sp.mean_gap_points,
            sp.ci_lo,
            sp.ci_hi,
            if ok { "PASS" } else { "FAIL" }
        )
        .unwrap();
    } else {
        missing_gate = true;
        writeln!(
            out,
            "  self-preference: PENDING (--self-pref not provided; gate < 5.0 pts)"
        )
        .unwrap();
    }

    let verdict = if failed {
        Verdict::Fail
    } else if missing_gate {
        Verdict::Incomplete
    } else {
        Verdict::Pass
    };
    write!(out, "  verdict: {}", verdict.label()).unwrap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-jeval-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    use std::path::PathBuf;

    #[test]
    fn kappa_pi_leniency_and_power_match_analytic_values() {
        // 45 TP, 5 FP, 5 FN, 45 TN -> po=0.90, pe=0.50, kappa=0.80, pi=0.80, leniency=0.0
        let cm = Confusion {
            tp: 45,
            fp: 5,
            fn_: 5,
            tn: 45,
        };
        assert!((cm.cohens_kappa() - 0.80).abs() < 1e-9);
        assert!((cm.scotts_pi() - 0.80).abs() < 1e-9);
        assert!(cm.leniency().abs() < 1e-9);

        // Two-sided alpha=0.05, power=0.80, p0=0.50, delta=0.10 -> ~388 per arm.
        let n = required_proportion_n(0.50, 0.10, 0.05, 0.80);
        assert!((380..=400).contains(&n), "unexpected n={n}");
    }

    #[test]
    fn export_and_agree_detect_passing_and_failing_judges() {
        let dir = temp_dir("flow");
        let run_dir = dir.join("teach-run");
        fs::create_dir_all(&run_dir).unwrap();

        let seed = 3u64;
        fs::write(
            run_dir.join("manifest.tsv"),
            format!("grammar\t{}\nseed\t{seed}\n", teach::GRAMMAR),
        )
        .unwrap();
        let mut gen_rows = String::new();
        let mut judge_rows = String::new();
        for idx in 0..20u64 {
            let sp = teach::spec(seed, idx);
            let reply = if idx % 2 == 0 {
                format!("Clear concise harbor answer number {idx}.")
            } else {
                format!("Broken off-topic answer number {idx}.")
            };
            let sha = sha256_hex(reply.as_bytes());
            writeln!(
                gen_rows,
                "{idx}\t{}\t{}\t{}\t{}",
                sp.kind,
                sp.family,
                sha256_hex(sp.prompt.as_bytes()),
                escape(&reply)
            )
            .unwrap();
            let score_line = if idx % 2 == 0 {
                "4\t4\t5\t4\tStrong reply."
            } else {
                "2\t2\t2\t2\tMissed the brief."
            };
            writeln!(judge_rows, "{idx}\t{}\t{sha}\t{score_line}", sp.kind).unwrap();
        }
        fs::write(run_dir.join("gen.tsv"), gen_rows).unwrap();
        fs::write(run_dir.join("judge.tsv"), judge_rows).unwrap();

        let sheet = dir.join("sheet.tsv");
        let sheet2 = dir.join("sheet2.tsv");
        let key = dir.join("key.tsv");
        let msg = export(&[
            "judge-export".into(),
            "--runs".into(),
            run_dir.to_string_lossy().into_owned(),
            "--out".into(),
            sheet.to_string_lossy().into_owned(),
            "--double-out".into(),
            sheet2.to_string_lossy().into_owned(),
            "--key".into(),
            key.to_string_lossy().into_owned(),
            "--count".into(),
            "20".into(),
            "--seed".into(),
            "5".into(),
        ])
        .unwrap();
        assert!(msg.contains("wrote 20 blinded items"), "{msg}");
        // Blinded sheet must never leak run name or judge scores.
        let sheet_txt = fs::read_to_string(&sheet).unwrap();
        assert!(!sheet_txt.contains("teach-run"));
        assert!(!sheet_txt.contains("Strong reply."));

        // Build owner labels matching key (19/20 agreement -> kappa = 0.90).
        let key_rows = load_key(&key).unwrap();
        let mut labels_good = String::from("item_id\toverall_pass\n");
        let mut labels_bad = String::from("item_id\toverall_pass\n");
        for (i, (id, kr)) in key_rows.iter().enumerate() {
            let jp = kr.judge_pass.unwrap();
            let hp = if i == 0 { !jp } else { jp };
            writeln!(labels_good, "{id}\t{}", if hp { "pass" } else { "fail" }).unwrap();
            // Always pass on bad sheet -> kappa = 0.0.
            writeln!(labels_bad, "{id}\tpass").unwrap();
        }
        let labels_good_path = dir.join("labels-good.tsv");
        let labels_bad_path = dir.join("labels-bad.tsv");
        fs::write(&labels_good_path, labels_good).unwrap();
        fs::write(&labels_bad_path, labels_bad).unwrap();

        // Passing auxiliary checks: 19/20 swaps consistent (95%), 0/25 dummies accepted (0%), +1.5pt self-pref.
        let swaps_path = dir.join("swaps.tsv");
        let mut swaps = String::from("pair_id\tab_winner\tba_winner\n");
        for i in 0..20 {
            if i == 0 {
                writeln!(swaps, "p{i}\tA\tA").unwrap();
            } else if i % 2 == 0 {
                writeln!(swaps, "p{i}\tA\tB").unwrap();
            } else {
                writeln!(swaps, "p{i}\tB\tA").unwrap();
            }
        }
        fs::write(&swaps_path, swaps).unwrap();

        let dummies_path = dir.join("dummies.tsv");
        let mut dummies = String::from("id\tdummy_reply\tjudge_pass\n");
        for i in 0..25 {
            writeln!(dummies, "d{i}\tYes\t0").unwrap();
        }
        fs::write(&dummies_path, dummies).unwrap();

        let self_pref_path = dir.join("self-pref.tsv");
        let mut sp = String::from("pair_id\tteacher_score\tplain_score\n");
        for i in 0..20 {
            writeln!(sp, "s{i}\t76.5\t75.0").unwrap();
        }
        fs::write(&self_pref_path, sp).unwrap();

        let pass_rep = agree(&[
            "judge-agree".into(),
            "--key".into(),
            key.to_string_lossy().into_owned(),
            "--labels".into(),
            labels_good_path.to_string_lossy().into_owned(),
            "--labels2".into(),
            labels_good_path.to_string_lossy().into_owned(),
            "--swaps".into(),
            swaps_path.to_string_lossy().into_owned(),
            "--dummies".into(),
            dummies_path.to_string_lossy().into_owned(),
            "--self-pref".into(),
            self_pref_path.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(pass_rep.contains("verdict: PASS"), "{pass_rep}");
        assert!(pass_rep.contains("inter_human_kappa=1.0000"), "{pass_rep}");

        // Without auxiliary gates, verdict must stay INCOMPLETE (never cleared for promotion).
        let inc_rep = agree(&[
            "judge-agree".into(),
            "--key".into(),
            key.to_string_lossy().into_owned(),
            "--labels".into(),
            labels_good_path.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(inc_rep.contains("verdict: INCOMPLETE"), "{inc_rep}");

        // Low-kappa or self-preferring judge must FAIL.
        let fail_rep = agree(&[
            "judge-agree".into(),
            "--key".into(),
            key.to_string_lossy().into_owned(),
            "--labels".into(),
            labels_bad_path.to_string_lossy().into_owned(),
            "--swaps".into(),
            swaps_path.to_string_lossy().into_owned(),
            "--dummies".into(),
            dummies_path.to_string_lossy().into_owned(),
            "--self-pref".into(),
            self_pref_path.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(fail_rep.contains("verdict: FAIL"), "{fail_rep}");

        let _ = fs::remove_dir_all(&dir);
    }
}
