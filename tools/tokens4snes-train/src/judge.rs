//! Judge pass over a teach run: a local model scores every kept document
//! against the spec that produced it, so a prompt or teacher change is
//! measured before it feeds a corpus.
//!
//! `judge --run DIR --judge NAME --judge-revision REV --judge-license LIC
//! --runtime TEXT --quant TEXT [--model ID] [--server 127.0.0.1:1234]
//! [--parallel 8]` appends `judge.tsv` (index, kind, text_sha256, coherence,
//! adherence, consistency, craft, reason) and writes `judge-manifest.tsv`.
//! A resume with different settings (including `--model`) or changed source
//! text at an existing index is refused. `judge-report --runs DIR...` prints
//! attempted, valid, and unparsed counts next to the axis means per kind and
//! run. Scores are 1 to 5; a reply that does not follow the exact two-line
//! score format is recorded as unparsed, never credited.

use crate::ckpt::sha256_hex;
use crate::flag;
use crate::teach::{self, Server};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const RUBRIC: &str = "t4s-judge-1";
pub const FORMAT: &str = "t4s-judge-tsv-2";
const AXES: [&str; 4] = ["coherence", "adherence", "consistency", "craft"];

fn judge_prompt(spec: &str, text: &str) -> String {
    format!(
        "You are a strict editor for the text of a 1990s console adventure game and its storybook. A writer was \
         given this brief:\n<brief>\n{spec}\n</brief>\nThe writer produced:\n<text>\n{text}\n</text>\nScore the \
         text from 1 (bad) to 5 (excellent) on four axes. coherence: every event follows from earlier ones and \
         the whole reads as one piece. adherence: it does everything the brief asked, with the stated counts, \
         formats and length. consistency: no fact, object position, number or name contradicts another. craft: \
         the prose is natural, specific and worth reading, as good as the text of a well loved commercial game; \
         choppy, padded or generic writing scores low. Most texts deserve a 2 or 3 somewhere; give 5 only when \
         nothing could be improved. Reply with exactly two lines and nothing else:\nSCORES: C A S K\nWHY: one \
         sentence naming the biggest flaw\nwhere C A S K are the four integers in the order above."
    )
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Strictly parses a judge reply into four scores (1..=5) and a nonempty reason.
/// Requires exactly two lines: `SCORES: C A S K` followed by `WHY: <reason>`.
/// Extra lines, repeated prefixes, missing/empty reasons, and nonnumeric tokens
/// are rejected.
pub fn parse(reply: &str) -> Option<([u8; 4], String)> {
    let trimmed = reply.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lines: Vec<&str> = trimmed.lines().collect();
    if lines.len() != 2 {
        return None;
    }
    let score_rest = lines[0].trim().strip_prefix("SCORES:")?.trim();
    if score_rest.is_empty() || score_rest.contains("SCORES:") {
        return None;
    }
    let parts: Vec<&str> = score_rest.split_whitespace().collect();
    if parts.len() != 4 {
        return None;
    }
    let mut scores = [0u8; 4];
    for (i, part) in parts.iter().enumerate() {
        let token = if i < 3 {
            part.strip_suffix(',').unwrap_or(part)
        } else {
            part
        };
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let val: u8 = token.parse().ok()?;
        if !(1..=5).contains(&val) {
            return None;
        }
        scores[i] = val;
    }
    let why_raw = lines[1].trim().strip_prefix("WHY:")?.trim();
    if why_raw.is_empty() || why_raw.contains("SCORES:") || why_raw.contains("WHY:") {
        return None;
    }
    let why = why_raw.replace(['\t', '\r', '\n'], " ");
    let why = why.trim().to_string();
    if why.is_empty() {
        return None;
    }
    Some((scores, why))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScoreRow {
    index: u64,
    kind: String,
    text_sha256: String,
    scores: Option<[u8; 4]>,
    reason: String,
}

#[derive(Clone, Debug)]
struct JudgeConfig {
    judge: String,
    judge_revision: String,
    judge_license: String,
    runtime: String,
    quant: String,
    model_id: String,
    parallel: usize,
}

impl JudgeConfig {
    fn manifest(&self) -> String {
        format!(
            "rubric\t{RUBRIC}\nformat\t{FORMAT}\nrubric_sha256\t{}\njudge\t{}\njudge_revision\t{}\njudge_license\t{}\n\
             runtime\t{}\nquantization\t{}\nmodel_id\t{}\ntemperature\t0\nmax_tokens\t120\nthinking\toff\n",
            sha256_hex(judge_prompt("", "").as_bytes()),
            self.judge,
            self.judge_revision,
            self.judge_license,
            self.runtime,
            self.quant,
            self.model_id,
        )
    }
}

fn read_manifest(run: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = std::fs::read_to_string(run.join("manifest.tsv"))
        .map_err(|e| format!("{}: {e}", run.display()))?;
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect())
}

fn parse_score_row(line: &str, line_no: usize) -> Result<ScoreRow, String> {
    let cols: Vec<&str> = line.split('\t').collect();
    if cols.len() != 8 {
        return Err(format!(
            "judge.tsv line {line_no}: expected 8 tab-separated columns (format {FORMAT}), found {}",
            cols.len()
        ));
    }
    let index: u64 = cols[0]
        .parse()
        .map_err(|_| format!("judge.tsv line {line_no}: invalid index"))?;
    let kind = cols[1].to_string();
    if kind.is_empty() {
        return Err(format!("judge.tsv line {line_no}: empty kind"));
    }
    let text_sha256 = cols[2].to_string();
    if !is_sha256(&text_sha256) {
        return Err(format!("judge.tsv line {line_no}: invalid source text SHA-256"));
    }
    let scores = if cols[3..7].iter().all(|c| *c == "-") {
        None
    } else {
        let mut parsed = [0u8; 4];
        for (dst, raw) in parsed.iter_mut().zip(&cols[3..7]) {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("judge.tsv line {line_no}: invalid score {raw:?}"));
            }
            let val: u8 = raw
                .parse()
                .map_err(|_| format!("judge.tsv line {line_no}: invalid score {raw:?}"))?;
            if !(1..=5).contains(&val) {
                return Err(format!("judge.tsv line {line_no}: score {val} out of 1..=5"));
            }
            *dst = val;
        }
        Some(parsed)
    };
    let reason = cols[7].to_string();
    if scores.is_some() && reason.trim().is_empty() {
        return Err(format!("judge.tsv line {line_no}: scored row has empty reason"));
    }
    Ok(ScoreRow {
        index,
        kind,
        text_sha256,
        scores,
        reason,
    })
}

struct LoadedJudge {
    rows: BTreeMap<u64, ScoreRow>,
    complete_len: usize,
    partial_tail: Option<String>,
}

/// Reads `judge.tsv`, detecting duplicates and an unterminated partial trailing row.
fn load_judge_file(path: &Path) -> Result<LoadedJudge, String> {
    let raw = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LoadedJudge {
                rows: BTreeMap::new(),
                complete_len: 0,
                partial_tail: None,
            });
        }
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    if raw.is_empty() {
        return Ok(LoadedJudge {
            rows: BTreeMap::new(),
            complete_len: 0,
            partial_tail: None,
        });
    }
    let complete_len = raw.iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1);
    let partial_tail = if complete_len != raw.len() {
        Some(String::from_utf8_lossy(&raw[complete_len..]).into_owned())
    } else {
        None
    };
    let complete = std::str::from_utf8(&raw[..complete_len])
        .map_err(|_| format!("{}: judge.tsv is not valid UTF-8", path.display()))?;
    let mut rows = BTreeMap::new();
    for (i, line) in complete.split_terminator('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let row = parse_score_row(line, i + 1)?;
        if rows.insert(row.index, row).is_some() {
            return Err(format!(
                "{}: duplicate judge.tsv row for index {}",
                path.display(),
                complete
                    .split_terminator('\n')
                    .nth(i)
                    .and_then(|l| l.split('\t').next())
                    .unwrap_or("?")
            ));
        }
    }
    Ok(LoadedJudge {
        rows,
        complete_len,
        partial_tail,
    })
}

#[derive(Debug, PartialEq, Eq)]
struct RunSummary {
    judged: usize,
    reused: usize,
    unparsed: usize,
    retried_partial: bool,
}

fn run_with_scorer<F>(dir: &Path, cfg: &JudgeConfig, scorer: Arc<F>) -> Result<RunSummary, String>
where
    F: Fn(&str, u64) -> Result<(String, u64), String> + Send + Sync + 'static,
{
    let man = read_manifest(dir)?;
    if man.get("grammar").map(String::as_str) != Some(teach::GRAMMAR) {
        return Err(format!(
            "{} was made with another grammar; judge it with the matching build",
            dir.display()
        ));
    }
    let seed: u64 = man
        .get("seed")
        .and_then(|s| s.parse().ok())
        .ok_or("manifest has no seed")?;

    let jman = cfg.manifest();
    let jman_path = dir.join("judge-manifest.tsv");
    match std::fs::read_to_string(&jman_path) {
        Ok(old) if old != jman => {
            return Err(format!(
                "{} differs from this judge's settings (including model_id or format)",
                jman_path.display()
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::write(&jman_path, &jman).map_err(|e| e.to_string())?;
        }
        Err(e) => return Err(format!("read {}: {e}", jman_path.display())),
    }

    let kept = File::open(dir.join("gen.tsv")).map_err(|e| e.to_string())?;
    let mut gen_rows: BTreeMap<u64, (String, String, String)> = BTreeMap::new();
    for (line_no, line) in BufReader::new(kept).lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        let f: Vec<&str> = line.splitn(5, '\t').collect();
        if f.len() != 5 {
            return Err(format!("gen.tsv line {}: expected 5 columns", line_no + 1));
        }
        let index: u64 = f[0]
            .parse()
            .map_err(|_| format!("gen.tsv line {}: bad index", line_no + 1))?;
        let expected_spec_sha = sha256_hex(teach::spec(seed, index).prompt.as_bytes());
        if expected_spec_sha != f[3] {
            return Err(format!(
                "index {index}: the spec this build makes differs from the one recorded in gen.tsv"
            ));
        }
        let text = teach::unescape(f[4]);
        let text_sha = sha256_hex(text.as_bytes());
        if gen_rows
            .insert(index, (f[1].to_string(), text_sha, text))
            .is_some()
        {
            return Err(format!("gen.tsv contains duplicate index {index}"));
        }
    }

    let out_path = dir.join("judge.tsv");
    let LoadedJudge {
        rows: existing,
        complete_len,
        partial_tail,
    } = load_judge_file(&out_path)?;
    for (index, row) in &existing {
        let Some((kind, text_sha, _)) = gen_rows.get(index) else {
            return Err(format!(
                "judge.tsv index {index} is absent from gen.tsv; refuse resume"
            ));
        };
        if row.kind != *kind || row.text_sha256 != *text_sha {
            return Err(format!(
                "index {index}: source text or kind changed since judge.tsv was written; refuse to reuse stale score"
            ));
        }
    }

    let retried_partial = partial_tail.is_some();
    if let Some(tail) = partial_tail {
        eprintln!(
            "{}: trimming partial trailing row for retry ({:?})",
            out_path.display(),
            tail
        );
        let file = OpenOptions::new()
            .write(true)
            .open(&out_path)
            .map_err(|e| format!("open {} to trim partial row: {e}", out_path.display()))?;
        file.set_len(complete_len as u64)
            .and_then(|()| file.sync_data())
            .map_err(|e| format!("trim partial row in {}: {e}", out_path.display()))?;
    }

    let reused = existing.len();
    let mut todo = Vec::new();
    for (index, (kind, text_sha, text)) in gen_rows {
        if !existing.contains_key(&index) {
            todo.push((index, kind, text_sha, text));
        }
    }

    let total = todo.len();
    let todo = Arc::new(todo);
    let next = Arc::new(AtomicUsize::new(0));
    let sink = Arc::new(Mutex::new(
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&out_path)
            .map_err(|e| e.to_string())?,
    ));
    let count = Arc::new(Mutex::new((0usize, 0usize)));
    let mut handles = Vec::new();
    for _ in 0..cfg.parallel.max(1) {
        let (todo, next, sink, count, scorer) = (
            todo.clone(),
            next.clone(),
            sink.clone(),
            count.clone(),
            scorer.clone(),
        );
        handles.push(std::thread::spawn(move || -> Result<(), String> {
            loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                let Some((index, kind, text_sha, text)) = todo.get(k) else {
                    return Ok(());
                };
                let sp = teach::spec(seed, *index);
                let reply = match scorer(&judge_prompt(&sp.prompt, text), *index) {
                    Ok((r, _)) => r,
                    Err(e) if e == "length" => String::new(),
                    Err(e) => return Err(format!("index {index}: {e}")),
                };
                let (row, is_unparsed) = match parse(&reply) {
                    Some((s, why)) => (
                        format!(
                            "{index}\t{kind}\t{text_sha}\t{}\t{}\t{}\t{}\t{why}\n",
                            s[0], s[1], s[2], s[3]
                        ),
                        false,
                    ),
                    None => (
                        format!(
                            "{index}\t{kind}\t{text_sha}\t-\t-\t-\t-\tunparsed: {}\n",
                            teach::escape(&reply)
                        ),
                        true,
                    ),
                };
                {
                    let mut out = sink.lock().unwrap();
                    out.write_all(row.as_bytes()).map_err(|e| e.to_string())?;
                    out.flush().map_err(|e| e.to_string())?;
                }
                let mut c = count.lock().unwrap();
                c.0 += 1;
                if is_unparsed {
                    c.1 += 1;
                }
                if c.0.is_multiple_of(25) || c.0 == total {
                    eprintln!("judged {}/{total} ({} unparsed)", c.0, c.1);
                }
            }
        }));
    }
    for h in handles {
        h.join().map_err(|_| "judge worker panicked")??;
    }
    let c = count.lock().unwrap();
    Ok(RunSummary {
        judged: c.0,
        reused,
        unparsed: c.1,
        retried_partial,
    })
}

pub fn run(args: &[String]) -> Result<String, String> {
    let dir = PathBuf::from(flag(args, "--run").ok_or("--run <dir> is required")?);
    let host = flag(args, "--server").unwrap_or("127.0.0.1:1234".into());
    let ip = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(&host);
    if !matches!(ip, "127.0.0.1" | "localhost" | "[::1]") {
        return Err("the judge server must be on loopback; no remote services".into());
    }
    let parallel: usize = flag(args, "--parallel")
        .unwrap_or("8".into())
        .parse()
        .map_err(|_| "bad --parallel")?;
    let get = |name: &str| {
        flag(args, name).ok_or_else(|| format!("missing {name} (judge provenance is required)"))
    };
    let model_id = flag(args, "--model").unwrap_or("default".into());
    let cfg = JudgeConfig {
        judge: get("--judge")?,
        judge_revision: get("--judge-revision")?,
        judge_license: get("--judge-license")?,
        runtime: get("--runtime")?,
        quant: get("--quant")?,
        model_id: model_id.clone(),
        parallel,
    };
    let srv = Arc::new(Server {
        host,
        model: model_id,
        temperature: 0.0,
        top_p: 1.0,
        max_tokens: 120,
    });
    let summary = run_with_scorer(
        &dir,
        &cfg,
        Arc::new(move |prompt: &str, index: u64| srv.complete(prompt, index)),
    )?;
    let partial_note = if summary.retried_partial {
        ", retried partial last row"
    } else {
        ""
    };
    Ok(format!(
        "{}: judged {} ({} unparsed, {} reused{partial_note})",
        dir.join("judge.tsv").display(),
        summary.judged,
        summary.unparsed,
        summary.reused
    ))
}

#[derive(Default)]
struct KindStats {
    attempted: usize,
    valid: usize,
    unparsed: usize,
    sum: [f64; 4],
}

/// Attempted, valid, and unparsed counts next to axis means per kind for each
/// run, plus the run's overall `ALL` row.
pub fn report(args: &[String]) -> Result<String, String> {
    let at = args
        .iter()
        .position(|a| a == "--runs")
        .ok_or("--runs <dir>... is required")?;
    let runs = &args[at + 1..];
    if runs.is_empty() {
        return Err("--runs <dir>... is required".into());
    }
    let mut out = format!(
        "{:<28} {:<9} {:>9} {:>6} {:>8} {}\n",
        "run",
        "kind",
        "attempted",
        "valid",
        "unparsed",
        AXES.map(|a| format!("{a:>11}")).join("")
    );
    let mut loaded_runs: Vec<(String, BTreeMap<u64, ScoreRow>)> = Vec::new();
    for run in runs {
        let path = Path::new(run).join("judge.tsv");
        if !path.exists() {
            return Err(format!("{run}: missing judge.tsv"));
        }
        let LoadedJudge {
            rows,
            partial_tail,
            ..
        } = load_judge_file(&path)?;
        if partial_tail.is_some() {
            return Err(format!(
                "{}: partial trailing row in judge.tsv; resume judge to retry it before reporting",
                path.display()
            ));
        }
        let mut by: BTreeMap<String, KindStats> = BTreeMap::new();
        for row in rows.values() {
            for key in [row.kind.clone(), "ALL".to_string()] {
                let entry = by.entry(key).or_default();
                entry.attempted += 1;
                if let Some(scores) = row.scores {
                    entry.valid += 1;
                    for (acc, &val) in entry.sum.iter_mut().zip(&scores) {
                        *acc += f64::from(val);
                    }
                } else {
                    entry.unparsed += 1;
                }
            }
        }
        let name = Path::new(run)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        for (kind, stats) in by {
            let means: String = if stats.valid > 0 {
                stats
                    .sum
                    .iter()
                    .map(|v| format!("{:>11.2}", v / stats.valid as f64))
                    .collect()
            } else {
                ["-"; 4].iter().map(|s| format!("{s:>11}")).collect()
            };
            writeln!(
                out,
                "{name:<28} {kind:<9} {:>9} {:>6} {:>8} {means}",
                stats.attempted, stats.valid, stats.unparsed
            )
            .unwrap();
        }
        loaded_runs.push((name, rows));
    }

    // Paired comparison + power analysis whenever 2+ runs are reported together (#137).
    if loaded_runs.len() >= 2 {
        let (ref base_name, ref base_rows) = loaded_runs[0];
        writeln!(out, "\nPaired comparison vs {base_name} (alpha=0.05, power=0.80, target_delta=0.25 pts):").unwrap();
        for (other_name, other_rows) in &loaded_runs[1..] {
            let mut per_axis: [Vec<f64>; 4] = Default::default();
            let mut mean_diffs = Vec::new();
            let (mut wins, mut ties, mut losses) = (0usize, 0usize, 0usize);
            for (idx, b_row) in base_rows {
                let Some(o_row) = other_rows.get(idx) else { continue };
                let (Some(bs), Some(os)) = (b_row.scores, o_row.scores) else { continue };
                let mut sum_diff = 0.0;
                for a in 0..4 {
                    let d = f64::from(os[a]) - f64::from(bs[a]);
                    per_axis[a].push(d);
                    sum_diff += d;
                }
                let md = sum_diff / 4.0;
                mean_diffs.push(md);
                if md > 1e-9 {
                    wins += 1;
                } else if md < -1e-9 {
                    losses += 1;
                } else {
                    ties += 1;
                }
            }
            if mean_diffs.is_empty() {
                writeln!(out, "  {other_name} vs {base_name}: 0 shared valid pairs").unwrap();
                continue;
            }
            let n = mean_diffs.len();
            let (mean_d, lo, hi) = crate::judge_eval::paired_bootstrap_ci(&mean_diffs, 2000, 1);
            let var = if n > 1 {
                mean_diffs.iter().map(|&d| (d - mean_d).powi(2)).sum::<f64>() / (n - 1) as f64
            } else {
                0.0
            };
            let sd = var.sqrt();
            let req_n = crate::judge_eval::required_paired_n(sd, 0.25, 0.05, 0.80);
            writeln!(
                out,
                "  {other_name} vs {base_name}: shared_pairs={n} mean_diff={mean_d:+.3} (95% bootstrap CI [{lo:+.3}, {hi:+.3}]) W/T/L={wins}/{ties}/{losses} paired_sd={sd:.3} required_n={req_n} ({})",
                if n >= req_n { "POWERED" } else { "UNDERPOWERED" }
            )
            .unwrap();
            for (a, axis_name) in AXES.iter().enumerate() {
                let (am, alo, ahi) = crate::judge_eval::paired_bootstrap_ci(&per_axis[a], 2000, 11 + a as u64);
                writeln!(
                    out,
                    "    {axis_name:<12} diff={am:+.3} (95% CI [{alo:+.3}, {ahi:+.3}])"
                )
                .unwrap();
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn temp_run(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-judge-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn base_cfg(model_id: &str) -> JudgeConfig {
        JudgeConfig {
            judge: "fixture-judge".into(),
            judge_revision: "rev-1".into(),
            judge_license: "Apache-2.0".into(),
            runtime: "fixture".into(),
            quant: "Q4_K_M".into(),
            model_id: model_id.into(),
            parallel: 1,
        }
    }

    fn seed_teach_run(dir: &Path, seed: u64, docs: &[(u64, &str)]) {
        let man = format!("grammar\t{}\nseed\t{seed}\n", teach::GRAMMAR);
        std::fs::write(dir.join("manifest.tsv"), man).unwrap();
        let mut gen_rows = String::new();
        for &(index, text) in docs {
            let sp = teach::spec(seed, index);
            let digest = sha256_hex(sp.prompt.as_bytes());
            writeln!(
                gen_rows,
                "{index}\t{}\t{}\t{digest}\t{}",
                sp.kind,
                sp.family,
                teach::escape(text)
            )
            .unwrap();
        }
        std::fs::write(dir.join("gen.tsv"), gen_rows).unwrap();
    }

    #[test]
    fn parse_requires_two_strict_lines_and_nonempty_reason() {
        let (s, why) = parse("SCORES: 4 3 5 2\nWHY: The middle drags.").unwrap();
        assert_eq!(s, [4, 3, 5, 2]);
        assert_eq!(why, "The middle drags.");
        let (s, why) = parse("SCORES: 4, 3, 5, 2\nWHY: Clear and brisk.").unwrap();
        assert_eq!(s, [4, 3, 5, 2]);
        assert_eq!(why, "Clear and brisk.");

        // Missing or empty reason.
        assert!(parse("SCORES: 4 3 5 2").is_none());
        assert!(parse("SCORES: 4, 3, 5, 2").is_none());
        assert!(parse("SCORES: 4 3 5 2\nWHY:").is_none());
        assert!(parse("SCORES: 4 3 5 2\nWHY:    ").is_none());
        // Extra text or repeated score lines.
        assert!(parse("Sure!\nSCORES: 4 3 5 2\nWHY: Fine.").is_none());
        assert!(parse("SCORES: 4 3 5 2\nWHY: Fine.\nExtra line.").is_none());
        assert!(parse("SCORES: 1 1 1 1\nSCORES: 4 3 5 2\nWHY: Fine.").is_none());
        assert!(parse("WHY: Reversed order.\nSCORES: 4 3 5 2").is_none());
        // Nonnumeric score tokens must not be silently dropped.
        assert!(parse("SCORES: 4 bad 3 5 2\nWHY: Extra bad field.").is_none());
        assert!(parse("SCORES: 4 bad 5 2\nWHY: Nonnumeric score.").is_none());
        assert!(parse("SCORES: 4 3 5 2 extra\nWHY: Trailing token.").is_none());
        // Wrong count or out of range.
        assert!(parse("SCORES: 4 3 5\nWHY: Too few.").is_none());
        assert!(parse("SCORES: 4 3 9 2\nWHY: Above five.").is_none());
        assert!(parse("SCORES: 0 3 4 2\nWHY: Zero.").is_none());
        assert!(parse("I think it is good.").is_none());
    }

    #[test]
    fn resume_pins_model_id_and_text_digest_without_rescoring() {
        let dir = temp_run("resume");
        let seed = 7;
        let docs = [
            (0u64, "First authored passage for the judge fixture."),
            (1u64, "Second authored passage for the judge fixture."),
        ];
        seed_teach_run(&dir, seed, &docs);

        let calls = Arc::new(AtomicUsize::new(0));
        let calls_first = calls.clone();
        let summary = run_with_scorer(
            &dir,
            &base_cfg("qwen-judge-a"),
            Arc::new(move |_: &str, idx: u64| {
                calls_first.fetch_add(1, Ordering::SeqCst);
                if idx == 0 {
                    Ok(("SCORES: 4 5 4 3\nWHY: Good pacing overall.".into(), 20))
                } else {
                    // Malformed reply (missing WHY) must be recorded unparsed.
                    Ok(("SCORES: 5 5 5 5".into(), 10))
                }
            }),
        )
        .unwrap();
        assert_eq!(
            summary,
            RunSummary {
                judged: 2,
                reused: 0,
                unparsed: 1,
                retried_partial: false,
            }
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let jman = std::fs::read_to_string(dir.join("judge-manifest.tsv")).unwrap();
        assert!(jman.contains("model_id\tqwen-judge-a\n"), "{jman}");

        // Unchanged resume performs zero scorer calls.
        let calls_resume = calls.clone();
        let resumed = run_with_scorer(
            &dir,
            &base_cfg("qwen-judge-a"),
            Arc::new(move |_: &str, _: u64| {
                calls_resume.fetch_add(1, Ordering::SeqCst);
                Err("scorer must not be called for unchanged rows".into())
            }),
        )
        .unwrap();
        assert_eq!(
            resumed,
            RunSummary {
                judged: 0,
                reused: 2,
                unparsed: 0,
                retried_partial: false,
            }
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Changing --model refuses resume.
        let err = run_with_scorer(
            &dir,
            &base_cfg("qwen-judge-b"),
            Arc::new(|_: &str, _: u64| Ok(("SCORES: 3 3 3 3\nWHY: Unused.".into(), 5))),
        )
        .unwrap_err();
        assert!(err.contains("differs"), "{err}");

        // Changing the source text at index 0 refuses to reuse the stale score.
        seed_teach_run(
            &dir,
            seed,
            &[
                (0u64, "Modified text at index 0 should invalidate resume."),
                (1u64, "Second authored passage for the judge fixture."),
            ],
        );
        let err = run_with_scorer(
            &dir,
            &base_cfg("qwen-judge-a"),
            Arc::new(|_: &str, _: u64| Ok(("SCORES: 3 3 3 3\nWHY: Unused.".into(), 5))),
        )
        .unwrap_err();
        assert!(err.contains("source text or kind changed"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_retries_partial_last_row_and_rejects_duplicates() {
        let dir = temp_run("partial-dup");
        let seed = 7;
        let docs = [
            (0u64, "Passage zero with enough characters to test cleanly."),
            (1u64, "Passage one with enough characters to test cleanly."),
        ];
        seed_teach_run(&dir, seed, &docs);
        let cfg = base_cfg("judge-m1");
        std::fs::write(dir.join("judge-manifest.tsv"), cfg.manifest()).unwrap();

        let sp0 = teach::spec(seed, 0);
        let sha0 = sha256_hex(docs[0].1.as_bytes());
        let valid_row0 = format!("0\t{}\t{sha0}\t4\t4\t5\t3\tSolid start.\n", sp0.kind);
        // Append an unterminated partial row for index 1.
        std::fs::write(
            dir.join("judge.tsv"),
            format!("{valid_row0}1\t{}\tdeadbeef", teach::spec(seed, 1).kind),
        )
        .unwrap();

        // judge-report refuses to summarize a torn judge.tsv.
        let rep_err = report(&["--runs".into(), dir.to_string_lossy().into_owned()]).unwrap_err();
        assert!(rep_err.contains("partial trailing row"), "{rep_err}");

        // Resume detects and trims the partial tail, retrying only index 1.
        let retried = Arc::new(Mutex::new(Vec::new()));
        let retried_cb = retried.clone();
        let summary = run_with_scorer(
            &dir,
            &cfg,
            Arc::new(move |_: &str, idx: u64| {
                retried_cb.lock().unwrap().push(idx);
                Ok(("SCORES: 3 4 4 3\nWHY: Retried cleanly.".into(), 12))
            }),
        )
        .unwrap();
        assert_eq!(
            summary,
            RunSummary {
                judged: 1,
                reused: 1,
                unparsed: 0,
                retried_partial: true,
            }
        );
        assert_eq!(*retried.lock().unwrap(), vec![1]);

        // Duplicate row must be rejected on both resume and report.
        let mut dup = std::fs::read_to_string(dir.join("judge.tsv")).unwrap();
        dup.push_str(&valid_row0);
        std::fs::write(dir.join("judge.tsv"), dup).unwrap();
        let dup_err = run_with_scorer(
            &dir,
            &cfg,
            Arc::new(|_: &str, _: u64| Ok(("SCORES: 3 3 3 3\nWHY: Unused.".into(), 5))),
        )
        .unwrap_err();
        assert!(dup_err.contains("duplicate"), "{dup_err}");
        let rep_dup = report(&["--runs".into(), dir.to_string_lossy().into_owned()]).unwrap_err();
        assert!(rep_dup.contains("duplicate"), "{rep_dup}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn report_lists_attempted_valid_and_unparsed_counts_next_to_means() {
        let dir = temp_run("report");
        let sha = "a".repeat(64);
        let content = format!(
            "0\tstory\t{sha}\t4\t3\t5\t2\tGood arc.\n\
             1\tstory\t{sha}\t-\t-\t-\t-\tunparsed: bad\n\
             2\tfacts\t{sha}\t-\t-\t-\t-\tunparsed: empty\n"
        );
        std::fs::write(dir.join("judge.tsv"), content).unwrap();

        let table = report(&["--runs".into(), dir.to_string_lossy().into_owned()]).unwrap();
        assert!(table.contains("attempted"), "{table}");
        assert!(table.contains("valid"), "{table}");
        assert!(table.contains("unparsed"), "{table}");
        // story: 2 attempted, 1 valid, 1 unparsed, means 4.00 3.00 5.00 2.00
        let story_line = table.lines().find(|l| l.contains(" story ")).unwrap();
        assert!(
            story_line.contains("        2      1        1")
                && story_line.contains("4.00")
                && story_line.contains("2.00"),
            "{story_line}"
        );
        // facts: 1 attempted, 0 valid, 1 unparsed, means '-' (never hidden)
        let facts_line = table.lines().find(|l| l.contains(" facts ")).unwrap();
        assert!(
            facts_line.contains("        1      0        1") && facts_line.contains("          -"),
            "{facts_line}"
        );
        // ALL: 3 attempted, 1 valid, 2 unparsed
        let all_line = table.lines().find(|l| l.contains(" ALL ")).unwrap();
        assert!(all_line.contains("        3      1        2"), "{all_line}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn report_computes_paired_stats_and_power_across_two_runs() {
        let dir_a = temp_run("pair-a");
        let dir_b = temp_run("pair-b");
        let sha = "b".repeat(64);
        let mut a = String::new();
        let mut b = String::new();
        for idx in 0..10u64 {
            writeln!(a, "{idx}\tstory\t{sha}\t3\t3\t3\t3\tBaseline.").unwrap();
            writeln!(b, "{idx}\tstory\t{sha}\t4\t4\t4\t4\tStronger.").unwrap();
        }
        std::fs::write(dir_a.join("judge.tsv"), a).unwrap();
        std::fs::write(dir_b.join("judge.tsv"), b).unwrap();

        let rep = report(&[
            "--runs".into(),
            dir_a.to_string_lossy().into_owned(),
            dir_b.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(rep.contains("Paired comparison vs"), "{rep}");
        assert!(rep.contains("shared_pairs=10"), "{rep}");
        assert!(rep.contains("mean_diff=+1.000"), "{rep}");
        assert!(rep.contains("W/T/L=10/0/0"), "{rep}");
        assert!(rep.contains("required_n="), "{rep}");

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }
}
