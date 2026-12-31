//! Near-duplicate contamination scanner between training corpora and dev,
//! regression, panel, and sealed evaluation files (#303).
//!
//! Uses only the Rust standard library for normalization, word n-gram
//! shingling, inverted indexing, containment/Jaccard scoring, and bounded-window
//! short-prompt matching. Reports overlapping pairs with both locations and
//! per-file/per-role counts without altering splits.

use crate::ckpt::sha256_hex;
use crate::flag;
use crate::sealed::{ManifestEntry, discover_manifest_path, load_manifest, manifest_repo_root};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

const JSON_SCHEMA: &str = "overlap-scan-v1";
const DEFAULT_NGRAM: usize = 3;
const DEFAULT_THRESHOLD: f64 = 0.50;
const DEFAULT_SHORT_WORDS: usize = 6;
const DEFAULT_SHORT_THRESHOLD: f64 = 0.75;
const DEFAULT_ROLES: &[&str] = &[
    "sealed",
    "sealed-showcase",
    "regression-no-train",
    "dev",
    "regression",
];
const ALL_ROLES: &[&str] = &[
    "sealed",
    "sealed-showcase",
    "regression-no-train",
    "dev",
    "regression",
    "retired",
];
const REF_FILE_CAP: u64 = 16 * 1024 * 1024;
const SNIPPET_MAX_CHARS: usize = 96;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ScanConfig {
    pub(crate) ngram: usize,
    pub(crate) threshold: f64,
    pub(crate) short_words: usize,
    pub(crate) short_threshold: f64,
    pub(crate) max_matches: Option<usize>,
    pub(crate) fail_on_overlap: bool,
    pub(crate) json: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            ngram: DEFAULT_NGRAM,
            threshold: DEFAULT_THRESHOLD,
            short_words: DEFAULT_SHORT_WORDS,
            short_threshold: DEFAULT_SHORT_THRESHOLD,
            max_matches: None,
            fail_on_overlap: false,
            json: false,
        }
    }
}

impl ScanConfig {
    fn validate(&self) -> Result<(), String> {
        if self.ngram == 0 || self.ngram > 16 {
            return Err("--ngram must be in 1..=16".into());
        }
        if !self.threshold.is_finite() || self.threshold <= 0.0 || self.threshold > 1.0 {
            return Err("--threshold must be finite and in (0.0, 1.0]".into());
        }
        if self.short_words < 2 || self.short_words > 32 {
            return Err("--short-words must be in 2..=32".into());
        }
        if !self.short_threshold.is_finite()
            || self.short_threshold <= 0.0
            || self.short_threshold > 1.0
        {
            return Err("--short-threshold must be finite and in (0.0, 1.0]".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MatchKind {
    Exact,
    ShortPhrase,
    Shingle,
    ShortNear,
}

impl MatchKind {
    fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::ShortPhrase => "short-phrase",
            Self::Shingle => "shingle",
            Self::ShortNear => "short-near",
        }
    }

    fn priority(self) -> u8 {
        match self {
            Self::Exact => 0,
            Self::ShortPhrase => 1,
            Self::Shingle => 2,
            Self::ShortNear => 3,
        }
    }
}

#[derive(Clone, Debug)]
struct RefItem {
    path: String,
    role: String,
    line: usize,
    item_id: String,
    raw_snippet: String,
    words: Vec<String>,
    exact_norm: String,
    shingles: Vec<String>,
    bigrams: HashSet<String>,
    unique_words: HashSet<String>,
}

#[derive(Clone, Debug)]
struct OverlapMatch {
    train_file: String,
    train_doc: usize,
    train_line: usize,
    train_snippet: String,
    ref_file: String,
    ref_role: String,
    ref_line: usize,
    ref_id: String,
    ref_snippet: String,
    match_kind: MatchKind,
    score: f64,
    jaccard: f64,
    shared: usize,
    ref_total: usize,
}

#[derive(Default)]
struct ScanReport {
    manifest_path: Option<String>,
    manifest_notice: Option<String>,
    roles: Vec<String>,
    ref_files_loaded: usize,
    skipped_non_text_files: usize,
    ref_items_indexed: usize,
    train_files_scanned: usize,
    train_docs_scanned: usize,
    per_train_file: BTreeMap<String, (usize, usize)>,
    per_ref_file: BTreeMap<String, (String, usize)>,
    per_role: BTreeMap<String, usize>,
    matches: Vec<OverlapMatch>,
}

struct RefIndex {
    items: Vec<RefItem>,
    exact_index: HashMap<String, Vec<usize>>,
    shingle_index: HashMap<u64, Vec<usize>>,
    short_bigram_index: HashMap<u64, Vec<usize>>,
    shingle_min_words: usize,
    ngram: usize,
}

fn role_priority(role: &str) -> u8 {
    match role {
        "sealed" => 0,
        "sealed-showcase" => 1,
        "regression-no-train" => 2,
        "dev" => 3,
        "regression" => 4,
        "extra-ref" => 5,
        _ => 6,
    }
}

/// Deterministic 64-bit FNV-1a hash of a word n-gram slice.
/// Candidate hits are always verified against exact string slices, so
/// collisions can never cause false positives.
fn hash_slice(words: &[String]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for (idx, word) in words.iter().enumerate() {
        if idx > 0 {
            h ^= 0x1f;
            h = h.wrapping_mul(0x100000001b3);
        }
        for b in word.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

fn join_shingle(words: &[String]) -> String {
    words.join(" ")
}

/// Unicode-aware word tokenization keeping alphanumeric characters and the
/// Japanese prolonged sound mark U+30FC, lowercased.
fn tokenize_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '\u{30FC}' {
            for low in ch.to_lowercase() {
                current.push(low);
            }
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn strip_speaker_prefix(line: &str) -> &str {
    for prefix in ["User: ", "Bot: ", "Call: ", "Result: ", "System: "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest;
        }
    }
    line
}

fn strip_family_tag(doc: &str) -> &str {
    match doc
        .trim_start()
        .strip_prefix("<|family:")
        .and_then(|rest| rest.split_once("|>"))
    {
        Some((_, rest)) => rest.trim(),
        None => doc.trim(),
    }
}

fn sanitize_snippet(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut prev_space = true;
    for ch in text.chars() {
        let mapped = if ch.is_whitespace() || ch == '\t' || ch.is_control() {
            ' '
        } else {
            ch
        };
        if mapped == ' ' {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        if count >= SNIPPET_MAX_CHARS {
            out.push_str("...");
            break;
        }
        out.push(mapped);
        count += 1;
    }
    out.trim_end().to_string()
}

fn is_ascii_art_row(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| matches!(c, '.' | '+' | 'o' | '#' | ' '))
}

fn build_ref_item(
    path: &str,
    role: &str,
    line: usize,
    item_id: String,
    text: &str,
    ngram: usize,
    short_words: usize,
) -> Option<RefItem> {
    let stripped = strip_speaker_prefix(text.trim());
    let words = tokenize_words(stripped);
    if words.is_empty() {
        return None;
    }
    let exact_norm = words.join(" ");
    let shingle_min_words = short_words.max(ngram);
    let shingles = if words.len() >= shingle_min_words {
        let mut seen = BTreeSet::new();
        for win in words.windows(ngram) {
            seen.insert(join_shingle(win));
        }
        seen.into_iter().collect()
    } else {
        Vec::new()
    };
    let bigrams = if words.len() >= 3 && words.len() < shingle_min_words {
        words.windows(2).map(join_shingle).collect()
    } else {
        HashSet::new()
    };
    let unique_words = if words.len() >= 3 && words.len() < shingle_min_words {
        words.iter().cloned().collect()
    } else {
        HashSet::new()
    };
    Some(RefItem {
        path: path.to_string(),
        role: role.to_string(),
        line,
        item_id,
        raw_snippet: sanitize_snippet(stripped),
        words,
        exact_norm,
        shingles,
        bigrams,
        unique_words,
    })
}

fn read_capped_text(path: &Path) -> Result<(Vec<u8>, String), String> {
    use std::io::Read;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > REF_FILE_CAP {
        return Err(format!("invalid file type or size: {}", path.display()));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(REF_FILE_CAP + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.len() as u64 > REF_FILE_CAP {
        return Err(format!("oversize reference file: {}", path.display()));
    }
    let text = String::from_utf8(bytes.clone())
        .map_err(|_| format!("{}: expected UTF-8 text", path.display()))?;
    Ok((bytes, text))
}

fn is_non_text_fixture(rel: &str) -> bool {
    matches!(
        rel,
        "test/abi/lifecycle-v1.txt"
            | "test/notice/mode7.s"
            | "test/qwen2/once-logits.tsv"
            | "test/routes/low-water.txt"
            | "test/measure/edits.tsv"
            | "test/sealed/shape-concepts-v1.tsv"
    )
}

/// Extracts natural-language evaluation items from any manifest file with
/// 1-indexed line numbers and stable item labels.
fn extract_manifest_items(
    entry: &ManifestEntry,
    text: &str,
    cfg: &ScanConfig,
    out: &mut Vec<RefItem>,
) {
    let rel = entry.path.as_str();
    let role = entry.role.as_str();
    let mut push = |line: usize, id: String, body: &str| {
        if let Some(item) = build_ref_item(rel, role, line, id, body, cfg.ngram, cfg.short_words) {
            out.push(item);
        }
    };

    if rel.ends_with("domain-text-v1.txt") {
        let mut line_no = 1usize;
        for (doc_idx, chunk) in text.split("<|endoftext|>").enumerate() {
            let trimmed = chunk.trim();
            if !trimmed.is_empty() {
                let leading_newlines = chunk
                    .bytes()
                    .take_while(|b| b.is_ascii_whitespace())
                    .filter(|&b| b == b'\n')
                    .count();
                push(
                    line_no + leading_newlines,
                    format!("doc:{doc_idx}"),
                    trimmed,
                );
            }
            line_no += chunk.bytes().filter(|&b| b == b'\n').count();
        }
        return;
    }

    if rel.ends_with("held-out-prompts.txt")
        || rel.ends_with("tokens4nes-eval1.txt")
        || rel.ends_with("notice/captions.txt")
        || rel.ends_with("notice/rumor-context.txt")
    {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                push(idx + 1, format!("line:{}", idx + 1), trimmed);
            }
        }
        return;
    }

    if rel.starts_with("test/painter/") && rel.ends_with(".txt") {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || is_ascii_art_row(trimmed) {
                continue;
            }
            for (part_idx, caption) in trimmed.split('|').enumerate() {
                let cap = caption.trim();
                if !cap.is_empty() {
                    push(idx + 1, format!("line:{}:{}", idx + 1, part_idx), cap);
                }
            }
        }
        return;
    }

    if rel.ends_with("probes.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                let prompt = cols[1].replace("\\n", "\n");
                push(idx + 1, format!("{}:{}", cols[0], idx + 1), &prompt);
            }
        }
        return;
    }

    if rel.ends_with("pilot-panel.tsv") || rel.ends_with("chat-pad.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                push(idx + 1, cols[0].to_string(), cols[1]);
            }
        }
        return;
    }

    if rel.ends_with("intent-dev.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 3 {
                push(idx + 1, cols[0].to_string(), cols[2]);
            }
        }
        return;
    }

    if rel.ends_with("chat-cast.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                for (p, prompt) in cols[1].split('|').enumerate() {
                    push(idx + 1, format!("{}:{p}", cols[0]), prompt);
                }
            }
        }
        return;
    }

    if rel.ends_with("chat-cast-compare.tsv")
        || rel.ends_with("chat-cast-eval.tsv")
        || rel.ends_with("chat-cast-extra.tsv")
    {
        for (idx, line) in text.lines().enumerate() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                push(idx + 1, format!("class:{}:{}", cols[0], idx + 1), cols[1]);
            }
        }
        return;
    }

    if rel.ends_with("quick-cards.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 3 {
                push(idx + 1, cols[0].to_string(), cols[2]);
            }
        }
        return;
    }

    if rel.ends_with("quick-math.tsv")
        || rel.ends_with("quick-questions.tsv")
        || rel.ends_with("quick-search.tsv")
        || rel.ends_with("refinement-dev.tsv")
        || rel.ends_with("refinement-train.tsv")
    {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(col0) = line.split('\t').next() {
                push(idx + 1, format!("line:{}", idx + 1), col0);
            }
        }
        return;
    }

    if rel.ends_with("answer-row-holdout.tsv")
        || rel.ends_with("attention-clues.tsv")
        || rel.ends_with("fact-pairs.tsv")
        || rel.ends_with("harbor-facts.tsv")
    {
        for (idx, line) in text.lines().enumerate() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 3 {
                push(idx + 1, format!("{}:A", cols[0]), cols[1]);
                push(idx + 1, format!("{}:B", cols[0]), cols[2]);
            }
        }
        return;
    }

    if rel.ends_with("gain-families.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 3 {
                push(idx + 1, format!("{}:{}", cols[0], cols[1]), cols[2]);
            }
        }
        return;
    }

    if rel.ends_with("station-actions.tsv") {
        for (idx, line) in text.lines().enumerate() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                push(idx + 1, cols[0].to_string(), cols[1]);
            }
        }
        return;
    }

    if rel.ends_with("painter-captions-v1.tsv")
        || rel.ends_with("ja-kana-families-v1.tsv")
        || rel.ends_with("speech-eval-v1.tsv")
    {
        for (idx, line) in text.lines().enumerate().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 5 {
                push(idx + 1, cols[0].to_string(), cols[4]);
            }
        }
        return;
    }

    if rel.ends_with("harbor-fact-families-v1.tsv") {
        for (idx, line) in text.lines().enumerate().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                push(idx + 1, format!("{}-{}:passage", cols[0], cols[1]), cols[2]);
                push(
                    idx + 1,
                    format!("{}-{}:question", cols[0], cols[1]),
                    cols[3],
                );
            }
        }
        return;
    }

    if rel.ends_with("recall-probe-500-v1.tsv") || rel.ends_with("decisions-eval-v1.tsv") {
        for (idx, line) in text.lines().enumerate().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                push(idx + 1, cols[0].to_string(), cols[3]);
            }
        }
        return;
    }

    // Fallback for any newly added text/TSV file under test/.
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            push(idx + 1, format!("line:{}", idx + 1), trimmed);
        }
    }
}

fn extract_extra_ref_items(path: &str, text: &str, cfg: &ScanConfig, out: &mut Vec<RefItem>) {
    if text.contains("<|endoftext|>") {
        let mut line_no = 1usize;
        for (doc_idx, chunk) in text.split("<|endoftext|>").enumerate() {
            let body = strip_family_tag(chunk);
            if !body.is_empty() {
                let leading_newlines = chunk
                    .bytes()
                    .take_while(|b| b.is_ascii_whitespace())
                    .filter(|&b| b == b'\n')
                    .count();
                if let Some(item) = build_ref_item(
                    path,
                    "extra-ref",
                    line_no + leading_newlines,
                    format!("doc:{doc_idx}"),
                    body,
                    cfg.ngram,
                    cfg.short_words,
                ) {
                    out.push(item);
                }
            }
            line_no += chunk.bytes().filter(|&b| b == b'\n').count();
        }
    } else {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(item) = build_ref_item(
                path,
                "extra-ref",
                idx + 1,
                format!("line:{}", idx + 1),
                trimmed,
                cfg.ngram,
                cfg.short_words,
            ) {
                out.push(item);
            }
        }
    }
}

impl RefIndex {
    fn build(items: Vec<RefItem>, cfg: &ScanConfig) -> Self {
        let shingle_min_words = cfg.short_words.max(cfg.ngram);
        let mut exact_index: HashMap<String, Vec<usize>> = HashMap::new();
        let mut shingle_index: HashMap<u64, Vec<usize>> = HashMap::new();
        let mut short_bigram_index: HashMap<u64, Vec<usize>> = HashMap::new();

        for (idx, item) in items.iter().enumerate() {
            exact_index
                .entry(item.exact_norm.clone())
                .or_default()
                .push(idx);
            if item.words.len() >= shingle_min_words {
                let mut seen_hashes = HashSet::new();
                for win in item.words.windows(cfg.ngram) {
                    let h = hash_slice(win);
                    if seen_hashes.insert(h) {
                        shingle_index.entry(h).or_default().push(idx);
                    }
                }
            } else if item.words.len() >= 3 {
                let mut seen_hashes = HashSet::new();
                for win in item.words.windows(2) {
                    let h = hash_slice(win);
                    if seen_hashes.insert(h) {
                        short_bigram_index.entry(h).or_default().push(idx);
                    }
                }
            }
        }

        Self {
            items,
            exact_index,
            shingle_index,
            short_bigram_index,
            shingle_min_words,
            ngram: cfg.ngram,
        }
    }

    fn scan_document(
        &self,
        train_file: &str,
        train_doc: usize,
        train_line: usize,
        raw_doc: &str,
        cfg: &ScanConfig,
    ) -> Vec<OverlapMatch> {
        let body = strip_family_tag(raw_doc);
        let doc_words = tokenize_words(body);
        if doc_words.is_empty() {
            return Vec::new();
        }
        let doc_norm = doc_words.join(" ");
        let doc_snippet = sanitize_snippet(body);
        let mut best_by_ref: HashMap<usize, OverlapMatch> = HashMap::new();

        let record = |best: &mut HashMap<usize, OverlapMatch>,
                      ref_idx: usize,
                      match_kind: MatchKind,
                      score: f64,
                      jaccard: f64,
                      shared: usize,
                      ref_total: usize| {
            let replace = match best.get(&ref_idx) {
                None => true,
                Some(prev) => {
                    match_kind.priority() < prev.match_kind.priority()
                        || (match_kind.priority() == prev.match_kind.priority()
                            && score > prev.score)
                }
            };
            if replace {
                let item = &self.items[ref_idx];
                best.insert(
                    ref_idx,
                    OverlapMatch {
                        train_file: train_file.to_string(),
                        train_doc,
                        train_line,
                        train_snippet: doc_snippet.clone(),
                        ref_file: item.path.clone(),
                        ref_role: item.role.clone(),
                        ref_line: item.line,
                        ref_id: item.item_id.clone(),
                        ref_snippet: item.raw_snippet.clone(),
                        match_kind,
                        score,
                        jaccard,
                        shared,
                        ref_total,
                    },
                );
            }
        };

        // 1. Exact normalized whole-document and per-turn matches.
        if let Some(indices) = self.exact_index.get(&doc_norm) {
            for &ref_idx in indices {
                let total = self.items[ref_idx].words.len();
                record(
                    &mut best_by_ref,
                    ref_idx,
                    MatchKind::Exact,
                    1.0,
                    1.0,
                    total,
                    total,
                );
            }
        }
        for line in body.lines() {
            let turn_words = tokenize_words(strip_speaker_prefix(line.trim()));
            if turn_words.is_empty() {
                continue;
            }
            let turn_norm = turn_words.join(" ");
            if let Some(indices) = self.exact_index.get(&turn_norm) {
                for &ref_idx in indices {
                    let total = self.items[ref_idx].words.len();
                    let jaccard = if doc_words.len() >= total {
                        total as f64 / doc_words.len() as f64
                    } else {
                        1.0
                    };
                    record(
                        &mut best_by_ref,
                        ref_idx,
                        MatchKind::Exact,
                        1.0,
                        jaccard,
                        total,
                        total,
                    );
                }
            }
        }

        // 2. Word n-gram shingle overlap for items with >= max(ngram, short_words) words.
        if doc_words.len() >= self.ngram && !self.shingle_index.is_empty() {
            let mut doc_shingle_hashes: HashSet<u64> = HashSet::new();
            let mut candidate_hits: HashMap<usize, usize> = HashMap::new();
            for win in doc_words.windows(self.ngram) {
                let h = hash_slice(win);
                if doc_shingle_hashes.insert(h)
                    && let Some(posting) = self.shingle_index.get(&h)
                {
                    for &ref_idx in posting {
                        *candidate_hits.entry(ref_idx).or_insert(0) += 1;
                    }
                }
            }

            if !candidate_hits.is_empty() {
                let mut doc_shingles: Option<HashSet<String>> = None;
                for (ref_idx, approx_hits) in candidate_hits {
                    if best_by_ref
                        .get(&ref_idx)
                        .is_some_and(|m| m.match_kind == MatchKind::Exact)
                    {
                        continue;
                    }
                    let item = &self.items[ref_idx];
                    if item.shingles.is_empty() {
                        continue;
                    }
                    let needed = (cfg.threshold * item.shingles.len() as f64).ceil() as usize;
                    if approx_hits < needed.max(1) {
                        continue;
                    }
                    let set = doc_shingles.get_or_insert_with(|| {
                        doc_words.windows(self.ngram).map(join_shingle).collect()
                    });
                    let shared = item.shingles.iter().filter(|s| set.contains(*s)).count();
                    let ref_total = item.shingles.len();
                    let containment = shared as f64 / ref_total as f64;
                    if containment >= cfg.threshold {
                        let union = ref_total + set.len() - shared;
                        let jaccard = if union == 0 {
                            0.0
                        } else {
                            shared as f64 / union as f64
                        };
                        record(
                            &mut best_by_ref,
                            ref_idx,
                            MatchKind::Shingle,
                            containment,
                            jaccard,
                            shared,
                            ref_total,
                        );
                    }
                }
            }
        }

        // 3. Dedicated short-prompt rule (3..max(ngram, short_words) words).
        if doc_words.len() >= 3 && !self.short_bigram_index.is_empty() {
            let mut doc_bigram_hashes: HashSet<u64> = HashSet::new();
            let mut short_candidates: HashSet<usize> = HashSet::new();
            for win in doc_words.windows(2) {
                let h = hash_slice(win);
                if doc_bigram_hashes.insert(h)
                    && let Some(posting) = self.short_bigram_index.get(&h)
                {
                    for &ref_idx in posting {
                        short_candidates.insert(ref_idx);
                    }
                }
            }

            for ref_idx in short_candidates {
                if best_by_ref
                    .get(&ref_idx)
                    .is_some_and(|m| m.match_kind == MatchKind::Exact)
                {
                    continue;
                }
                let item = &self.items[ref_idx];
                let rlen = item.words.len();
                if rlen < 3 || rlen >= self.shingle_min_words {
                    continue;
                }
                // Check contiguous exact phrase match inside document words.
                if doc_words.len() >= rlen
                    && doc_words
                        .windows(rlen)
                        .any(|win| win == item.words.as_slice())
                {
                    let jaccard = rlen as f64 / doc_words.len() as f64;
                    record(
                        &mut best_by_ref,
                        ref_idx,
                        MatchKind::ShortPhrase,
                        1.0,
                        jaccard,
                        rlen,
                        rlen,
                    );
                    continue;
                }
                // For 4+ word short prompts, check bounded-window word containment + bigram support.
                if rlen >= 4 && !item.unique_words.is_empty() {
                    let window_len = (rlen + 3).min(doc_words.len());
                    let mut best_shared = 0usize;
                    let mut best_jaccard = 0.0f64;
                    for start in 0..=doc_words.len().saturating_sub(window_len) {
                        let win = &doc_words[start..start + window_len];
                        let has_bigram = win
                            .windows(2)
                            .any(|bg| item.bigrams.contains(&join_shingle(bg)));
                        if !has_bigram {
                            continue;
                        }
                        let win_set: HashSet<&str> = win.iter().map(String::as_str).collect();
                        let shared = item
                            .unique_words
                            .iter()
                            .filter(|w| win_set.contains(w.as_str()))
                            .count();
                        if shared > best_shared {
                            best_shared = shared;
                            let union = item.unique_words.len() + win_set.len() - shared;
                            best_jaccard = if union == 0 {
                                0.0
                            } else {
                                shared as f64 / union as f64
                            };
                        }
                    }
                    let ref_total = item.unique_words.len();
                    let containment = best_shared as f64 / ref_total as f64;
                    if containment >= cfg.short_threshold {
                        record(
                            &mut best_by_ref,
                            ref_idx,
                            MatchKind::ShortNear,
                            containment,
                            best_jaccard,
                            best_shared,
                            ref_total,
                        );
                    }
                }
            }
        }

        best_by_ref.into_values().collect()
    }
}

fn scan_training_file(
    path: &str,
    index: &RefIndex,
    cfg: &ScanConfig,
    report: &mut ScanReport,
) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|e| format!("read {path}: {e}"))?;
    let mut reader = BufReader::new(file);
    let mut line_buf = String::new();
    let mut current_doc = String::new();
    let mut current_doc_start = 1usize;
    let mut line_no = 0usize;
    let mut doc_idx = 0usize;
    let mut file_matches = 0usize;

    let mut flush_doc = |doc: &mut String, start_line: usize| {
        let trimmed = doc.trim();
        if trimmed.is_empty() {
            doc.clear();
            return;
        }
        let hits = index.scan_document(path, doc_idx, start_line, trimmed, cfg);
        for hit in hits {
            file_matches += 1;
            report
                .per_ref_file
                .entry(hit.ref_file.clone())
                .or_insert_with(|| (hit.ref_role.clone(), 0))
                .1 += 1;
            *report.per_role.entry(hit.ref_role.clone()).or_insert(0) += 1;
            report.matches.push(hit);
        }
        doc_idx += 1;
        doc.clear();
    };

    loop {
        line_buf.clear();
        let n = reader
            .read_line(&mut line_buf)
            .map_err(|e| format!("read {path}: {e}"))?;
        if n == 0 {
            break;
        }
        line_no += 1;
        let mut remainder = line_buf.as_str();
        while let Some((before, after)) = remainder.split_once("<|endoftext|>") {
            if current_doc.trim().is_empty() && !before.trim().is_empty() {
                current_doc_start = line_no;
            }
            current_doc.push_str(before);
            flush_doc(&mut current_doc, current_doc_start);
            current_doc_start = line_no;
            remainder = after;
        }
        if current_doc.trim().is_empty() && !remainder.trim().is_empty() {
            current_doc_start = line_no;
        }
        current_doc.push_str(remainder);
    }
    flush_doc(&mut current_doc, current_doc_start);

    report.train_files_scanned += 1;
    report.train_docs_scanned += doc_idx;
    report
        .per_train_file
        .insert(path.to_string(), (doc_idx, file_matches));
    Ok(())
}

fn sort_matches(matches: &mut [OverlapMatch]) {
    matches.sort_by(|a, b| {
        role_priority(&a.ref_role)
            .cmp(&role_priority(&b.ref_role))
            .then_with(|| a.match_kind.priority().cmp(&b.match_kind.priority()))
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.train_file.cmp(&b.train_file))
            .then_with(|| a.train_doc.cmp(&b.train_doc))
            .then_with(|| a.train_line.cmp(&b.train_line))
            .then_with(|| a.ref_file.cmp(&b.ref_file))
            .then_with(|| a.ref_line.cmp(&b.ref_line))
            .then_with(|| a.ref_id.cmp(&b.ref_id))
    });
}

fn format_report_text(report: &ScanReport, cfg: &ScanConfig) -> String {
    let mut out = String::new();
    if let Some(ref notice) = report.manifest_notice {
        writeln!(out, "{notice}").unwrap();
    }
    writeln!(
        out,
        "overlap-scan: {} training file(s) ({} docs) vs {} reference item(s) across {} file(s) ({} non-text skipped)",
        report.train_files_scanned,
        report.train_docs_scanned,
        report.ref_items_indexed,
        report.ref_files_loaded,
        report.skipped_non_text_files,
    )
    .unwrap();
    writeln!(
        out,
        "settings: ngram={} threshold={:.2} short_words={} short_threshold={:.2} roles={}",
        cfg.ngram,
        cfg.threshold,
        cfg.short_words,
        cfg.short_threshold,
        report.roles.join(","),
    )
    .unwrap();
    if let Some(ref mp) = report.manifest_path {
        writeln!(out, "manifest: {mp}").unwrap();
    }
    writeln!(out, "total_overlaps: {}", report.matches.len()).unwrap();

    out.push_str("\ncounts_by_role\nrole\toverlaps\n");
    if report.per_role.is_empty() {
        out.push_str("(none)\t0\n");
    } else {
        for (role, count) in &report.per_role {
            writeln!(out, "{role}\t{count}").unwrap();
        }
    }

    out.push_str("\ncounts_by_training_file\ntrain_file\tdocs\toverlaps\n");
    for (file, (docs, count)) in &report.per_train_file {
        writeln!(out, "{file}\t{docs}\t{count}").unwrap();
    }

    out.push_str("\ncounts_by_reference_file\nref_file\trole\toverlaps\n");
    if report.per_ref_file.is_empty() {
        out.push_str("(none)\t-\t0\n");
    } else {
        for (file, (role, count)) in &report.per_ref_file {
            writeln!(out, "{file}\t{role}\t{count}").unwrap();
        }
    }

    out.push_str(
        "\noverlapping_pairs\ntrain_file\ttrain_doc\ttrain_line\tref_file\tref_role\tref_line\tref_id\tmatch_kind\tscore\tjaccard\tshared\tref_total\ttrain_snippet\tref_snippet\n",
    );
    let shown = cfg
        .max_matches
        .map_or(report.matches.len(), |cap| cap.min(report.matches.len()));
    for m in report.matches.iter().take(shown) {
        writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.6}\t{:.6}\t{}\t{}\t{}\t{}",
            m.train_file,
            m.train_doc,
            m.train_line,
            m.ref_file,
            m.ref_role,
            m.ref_line,
            m.ref_id,
            m.match_kind.label(),
            m.score,
            m.jaccard,
            m.shared,
            m.ref_total,
            m.train_snippet,
            m.ref_snippet,
        )
        .unwrap();
    }
    if shown < report.matches.len() {
        writeln!(
            out,
            "... truncated {} additional pair(s) (--max-matches {shown})",
            report.matches.len() - shown
        )
        .unwrap();
    }
    out
}

fn format_report_json(report: &ScanReport, cfg: &ScanConfig) -> Result<String, String> {
    let shown = cfg
        .max_matches
        .map_or(report.matches.len(), |cap| cap.min(report.matches.len()));
    let pairs: Vec<Value> = report
        .matches
        .iter()
        .take(shown)
        .map(|m| {
            json!({
                "train_file": m.train_file,
                "train_doc": m.train_doc,
                "train_line": m.train_line,
                "ref_file": m.ref_file,
                "ref_role": m.ref_role,
                "ref_line": m.ref_line,
                "ref_id": m.ref_id,
                "match_kind": m.match_kind.label(),
                "score": m.score,
                "jaccard": m.jaccard,
                "shared": m.shared,
                "ref_total": m.ref_total,
                "train_snippet": m.train_snippet,
                "ref_snippet": m.ref_snippet,
            })
        })
        .collect();
    let per_train: Vec<Value> = report
        .per_train_file
        .iter()
        .map(|(file, (docs, overlaps))| {
            json!({ "train_file": file, "docs": docs, "overlaps": overlaps })
        })
        .collect();
    let per_ref: Vec<Value> = report
        .per_ref_file
        .iter()
        .map(|(file, (role, overlaps))| {
            json!({ "ref_file": file, "role": role, "overlaps": overlaps })
        })
        .collect();
    let doc = json!({
        "schema_version": JSON_SCHEMA,
        "manifest": report.manifest_path,
        "manifest_notice": report.manifest_notice,
        "settings": {
            "ngram": cfg.ngram,
            "threshold": cfg.threshold,
            "short_words": cfg.short_words,
            "short_threshold": cfg.short_threshold,
            "roles": report.roles,
            "max_matches": cfg.max_matches,
        },
        "summary": {
            "train_files_scanned": report.train_files_scanned,
            "train_docs_scanned": report.train_docs_scanned,
            "ref_files_loaded": report.ref_files_loaded,
            "skipped_non_text_files": report.skipped_non_text_files,
            "ref_items_indexed": report.ref_items_indexed,
            "total_overlaps": report.matches.len(),
            "overlaps_by_role": report.per_role,
        },
        "counts_by_training_file": per_train,
        "counts_by_reference_file": per_ref,
        "overlapping_pairs": pairs,
    });
    serde_json::to_string_pretty(&doc).map_err(|e| format!("serialize JSON: {e}"))
}

/// Built-in planted positive and negative calibration fixtures as required by
/// `docs/models/experiment-protocol.md` and issue #303.
fn run_fixture_calibration(cfg: &ScanConfig) -> Result<String, String> {
    cfg.validate()?;
    let ref_defs: &[(&str, &str, usize, &str, &str)] = &[
        (
            "fixture/dev.tsv",
            "dev",
            1,
            "dev-rope",
            "My rope is 17 metres long. I need that length in centimetres for the label.",
        ),
        (
            "fixture/sealed.tsv",
            "sealed",
            1,
            "sealed-barometer",
            "At Saltwick Cove, Nora paused before the shift change and placed the brass barometer inside the boathouse cupboard.",
        ),
        (
            "fixture/pilot-panel.tsv",
            "regression",
            3,
            "panel-tool",
            "SIX TIMES SEVEN",
        ),
        (
            "fixture/pilot-panel.tsv",
            "regression",
            4,
            "panel-abstain",
            "WHO HAS THE QUAY KEY",
        ),
    ];

    let mut items = Vec::new();
    for &(path, role, line, id, text) in ref_defs {
        if let Some(item) = build_ref_item(
            path,
            role,
            line,
            id.to_string(),
            text,
            cfg.ngram,
            cfg.short_words,
        ) {
            items.push(item);
        }
    }
    let index = RefIndex::build(items, cfg);

    // (case_name, expected_match, expected_ref_id, training_doc)
    let cases: &[(&str, bool, Option<&str>, &str)] = &[
        (
            "positive_exact_copy",
            true,
            Some("dev-rope"),
            "User: My rope is 17 metres long. I need that length in centimetres for the label.\nBot: 1700 cm.",
        ),
        (
            "positive_light_paraphrase",
            true,
            Some("dev-rope"),
            "User: The rope is 17 metres long, and I need that length in centimetres for a label.\nBot: 1700 cm.",
        ),
        (
            "positive_reordered_near_copy",
            true,
            Some("dev-rope"),
            "User: I need that length in centimetres for the label. My rope is 17 metres long.\nBot: 1700.",
        ),
        (
            "positive_embedded_sealed_paraphrase",
            true,
            Some("sealed-barometer"),
            "Harbor journal entry. At Saltwick Cove, Nora paused before the shift change and placed the brass barometer in the boathouse cupboard. Later the ferry arrived.",
        ),
        (
            "positive_short_panel_exact",
            true,
            Some("panel-tool"),
            "User: Please compute six times seven right now.\nBot: 42.",
        ),
        (
            "positive_short_panel_near",
            true,
            Some("panel-abstain"),
            "User: Who holds the quay key tonight?\nBot: Unknown.",
        ),
        (
            "negative_unrelated_prose",
            false,
            None,
            "A wooden skiff bobbed beside the sandstone pier while morning gulls circled high above the tide.",
        ),
        (
            "negative_scattered_short_words",
            false,
            None,
            "Who remembers the lantern keeper from last autumn? Nobody has visited the dry dock since Tuesday, though the harbor bell still marks each watch beside the quay wall while a rusty locker key hangs near the paint tins.",
        ),
    ];

    let mut rows_json = Vec::new();
    let mut text_out = format!(
        "overlap-scan fixture calibration (ngram={} threshold={:.2} short_words={} short_threshold={:.2})\n\
         case\texpected\tmatched\tref_id\tmatch_kind\tscore\tjaccard\tstatus\n",
        cfg.ngram, cfg.threshold, cfg.short_words, cfg.short_threshold
    );
    let mut failures = Vec::new();

    for (idx, &(name, expect_match, expect_ref, doc)) in cases.iter().enumerate() {
        let mut hits = index.scan_document("fixture/train.txt", idx, idx + 1, doc, cfg);
        sort_matches(&mut hits);
        let top = hits.first();
        let matched = top.is_some();
        let ok = match (expect_match, top) {
            (true, Some(m)) => expect_ref.is_none_or(|want| m.ref_id == want),
            (false, None) => true,
            _ => false,
        };
        if !ok {
            failures.push(name);
        }
        let (ref_id, kind, score, jaccard) = match top {
            Some(m) => (m.ref_id.as_str(), m.match_kind.label(), m.score, m.jaccard),
            None => ("-", "-", 0.0, 0.0),
        };
        writeln!(
            text_out,
            "{name}\t{}\t{matched}\t{ref_id}\t{kind}\t{score:.6}\t{jaccard:.6}\t{}",
            if expect_match { "positive" } else { "negative" },
            if ok { "PASS" } else { "FAIL" },
        )
        .unwrap();
        rows_json.push(json!({
            "case": name,
            "expected": if expect_match { "positive" } else { "negative" },
            "matched": matched,
            "ref_id": if matched { Value::String(ref_id.to_string()) } else { Value::Null },
            "match_kind": if matched { Value::String(kind.to_string()) } else { Value::Null },
            "score": score,
            "jaccard": jaccard,
            "passed": ok,
        }));
    }

    if !failures.is_empty() {
        return Err(format!(
            "overlap-scan fixture calibration FAILED ({} case(s): {})\n{text_out}",
            failures.len(),
            failures.join(", ")
        ));
    }

    if cfg.json {
        let doc = json!({
            "schema_version": JSON_SCHEMA,
            "mode": "fixture-calibration",
            "settings": {
                "ngram": cfg.ngram,
                "threshold": cfg.threshold,
                "short_words": cfg.short_words,
                "short_threshold": cfg.short_threshold,
            },
            "passed": true,
            "cases": rows_json,
        });
        serde_json::to_string_pretty(&doc).map_err(|e| format!("serialize JSON: {e}"))
    } else {
        writeln!(
            text_out,
            "calibration passed ({}/{} planted positive/negative controls)",
            cases.len(),
            cases.len()
        )
        .unwrap();
        Ok(text_out)
    }
}

fn validate_args(args: &[String]) -> Result<(), String> {
    let values = [
        "--manifest",
        "--roles",
        "--ngram",
        "--threshold",
        "--short-words",
        "--short-threshold",
        "--max-matches",
    ];
    let toggles = [
        "--require-sealed-manifest",
        "--fail-on-overlap",
        "--check-fixtures",
        "--json",
    ];
    let lists = ["--input", "--ref"];

    let mut pending = args.iter().skip(1).map(String::as_str).peekable();
    let mut seen = HashSet::new();
    while let Some(opt) = pending.next() {
        if !seen.insert(opt) {
            return Err(format!("{opt} may only be specified once"));
        }
        if toggles.contains(&opt) {
            continue;
        }
        if lists.contains(&opt) {
            if pending.next_if(|v| !v.starts_with("--")).is_none() {
                return Err(format!("{opt} needs at least one value"));
            }
            while pending.next_if(|v| !v.starts_with("--")).is_some() {}
        } else if values.contains(&opt) {
            if pending.next_if(|v| !v.starts_with("--")).is_none() {
                return Err(format!("{opt} needs a value"));
            }
        } else {
            return Err(format!(
                "{opt}: unexpected argument; use separate option and value"
            ));
        }
    }
    Ok(())
}

fn collect_list(args: &[String], name: &str) -> Vec<String> {
    args.iter()
        .position(|a| a == name)
        .map(|pos| {
            args[pos + 1..]
                .iter()
                .take_while(|a| !a.starts_with("--"))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn parse_roles(raw: Option<String>) -> Result<Vec<String>, String> {
    match raw {
        None => Ok(DEFAULT_ROLES.iter().map(|s| (*s).to_string()).collect()),
        Some(text) => {
            let mut roles = Vec::new();
            let mut seen = HashSet::new();
            for part in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if !ALL_ROLES.contains(&part) {
                    return Err(format!(
                        "unsupported role {part:?}; expected subset of {}",
                        ALL_ROLES.join(",")
                    ));
                }
                if seen.insert(part) {
                    roles.push(part.to_string());
                }
            }
            if roles.is_empty() {
                return Err("--roles requires at least one manifest role".into());
            }
            Ok(roles)
        }
    }
}

fn load_manifest_references(
    manifest_path: &Path,
    roles: &[String],
    cfg: &ScanConfig,
    report: &mut ScanReport,
    items: &mut Vec<RefItem>,
) -> Result<(), String> {
    let entries = load_manifest(manifest_path)?;
    let root = manifest_repo_root(manifest_path);
    for entry in &entries {
        if !roles.iter().any(|r| r == &entry.role) {
            continue;
        }
        let full = root.join(&entry.path);
        let (bytes, text) = read_capped_text(&full)?;
        let actual = sha256_hex(&bytes);
        if actual != entry.sha256 {
            return Err(format!(
                "{}: SHA-256 mismatch (manifest {} != actual {actual})",
                entry.path, entry.sha256
            ));
        }
        if is_non_text_fixture(&entry.path) {
            report.skipped_non_text_files += 1;
            continue;
        }
        report.ref_files_loaded += 1;
        extract_manifest_items(entry, &text, cfg, items);
    }
    Ok(())
}

fn scan_with_manifest_resolution(
    inputs: &[String],
    extra_refs: &[String],
    roles: Vec<String>,
    manifest_resolution: (Option<PathBuf>, Option<String>),
    cfg: &ScanConfig,
) -> Result<String, String> {
    cfg.validate()?;
    let (manifest_path, manifest_notice) = manifest_resolution;
    if let Some(ref notice) = manifest_notice {
        eprintln!("{notice}");
    }
    if manifest_path.is_none() && extra_refs.is_empty() {
        return Err(
            "no reference sources available: sealed manifest not found and no --ref files supplied"
                .into(),
        );
    }

    let mut report = ScanReport {
        manifest_path: manifest_path.as_ref().map(|p| p.display().to_string()),
        manifest_notice,
        roles: roles.clone(),
        ..Default::default()
    };
    let mut items = Vec::new();
    if let Some(ref mp) = manifest_path {
        load_manifest_references(mp, &roles, cfg, &mut report, &mut items)?;
    }
    for ref_path in extra_refs {
        let (_, text) = read_capped_text(Path::new(ref_path))?;
        report.ref_files_loaded += 1;
        extract_extra_ref_items(ref_path, &text, cfg, &mut items);
    }
    if items.is_empty() {
        return Err("no reference items indexed from manifest or --ref files".into());
    }
    report.ref_items_indexed = items.len();
    let index = RefIndex::build(items, cfg);

    for input in inputs {
        scan_training_file(input, &index, cfg, &mut report)?;
    }
    sort_matches(&mut report.matches);

    let rendered = if cfg.json {
        format_report_json(&report, cfg)?
    } else {
        format_report_text(&report, cfg)
    };
    if cfg.fail_on_overlap && !report.matches.is_empty() {
        return Err(format!(
            "overlap-scan found {} overlap(s) (--fail-on-overlap)\n{rendered}",
            report.matches.len()
        ));
    }
    Ok(rendered)
}

pub fn run(args: &[String]) -> Result<String, String> {
    validate_args(args)?;
    let parse_usize = |name: &str, default: usize| -> Result<usize, String> {
        match flag(args, name) {
            Some(v) => v
                .parse::<usize>()
                .map_err(|_| format!("{name} requires a positive integer")),
            None => Ok(default),
        }
    };
    let parse_f64 = |name: &str, default: f64| -> Result<f64, String> {
        match flag(args, name) {
            Some(v) => v
                .parse::<f64>()
                .map_err(|_| format!("{name} requires a number in (0.0, 1.0]")),
            None => Ok(default),
        }
    };
    let max_matches = match flag(args, "--max-matches") {
        Some(v) => Some(
            v.parse::<usize>()
                .map_err(|_| "--max-matches requires a nonnegative integer".to_string())?,
        ),
        None => None,
    };
    let cfg = ScanConfig {
        ngram: parse_usize("--ngram", DEFAULT_NGRAM)?,
        threshold: parse_f64("--threshold", DEFAULT_THRESHOLD)?,
        short_words: parse_usize("--short-words", DEFAULT_SHORT_WORDS)?,
        short_threshold: parse_f64("--short-threshold", DEFAULT_SHORT_THRESHOLD)?,
        max_matches,
        fail_on_overlap: args.iter().any(|a| a == "--fail-on-overlap"),
        json: args.iter().any(|a| a == "--json"),
    };
    cfg.validate()?;

    if args.iter().any(|a| a == "--check-fixtures") {
        return run_fixture_calibration(&cfg);
    }

    let inputs = collect_list(args, "--input");
    if inputs.is_empty() {
        return Err(
            "usage: tokens4snes-train overlap-scan --input FILE... [--manifest FILE] [--require-sealed-manifest] [--ref FILE...] [--roles sealed,sealed-showcase,regression-no-train,dev,regression] [--ngram 3] [--threshold 0.5] [--short-words 6] [--short-threshold 0.75] [--max-matches N] [--fail-on-overlap] [--json] | --check-fixtures"
                .into(),
        );
    }
    let extra_refs = collect_list(args, "--ref");
    let roles = parse_roles(flag(args, "--roles"))?;
    let require_manifest = args.iter().any(|a| a == "--require-sealed-manifest");
    let resolution = discover_manifest_path(flag(args, "--manifest").as_deref(), require_manifest)?;
    scan_with_manifest_resolution(&inputs, &extra_refs, roles, resolution, &cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed::{DEFAULT_MANIFEST, discover_manifest_path_in};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn repo_manifest() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(DEFAULT_MANIFEST)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-overlap-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn planted_fixtures_calibrate_default_threshold_cleanly() {
        let report = run(&["overlap-scan".into(), "--check-fixtures".into()]).unwrap();
        assert!(report.contains("calibration passed (8/8"), "{report}");
        assert!(
            report.contains("positive_exact_copy\tpositive\ttrue\tdev-rope\texact\t1.000000"),
            "{report}"
        );
        assert!(
            report.contains("positive_light_paraphrase\tpositive\ttrue\tdev-rope\tshingle\t"),
            "{report}"
        );
        assert!(
            report.contains("positive_reordered_near_copy\tpositive\ttrue\tdev-rope\tshingle\t"),
            "{report}"
        );
        assert!(
            report.contains(
                "positive_embedded_sealed_paraphrase\tpositive\ttrue\tsealed-barometer\tshingle\t"
            ),
            "{report}"
        );
        assert!(
            report.contains(
                "positive_short_panel_exact\tpositive\ttrue\tpanel-tool\tshort-phrase\t1.000000"
            ),
            "{report}"
        );
        assert!(
            report
                .contains("positive_short_panel_near\tpositive\ttrue\tpanel-abstain\tshort-near\t"),
            "{report}"
        );
        assert!(
            report.contains("negative_unrelated_prose\tnegative\tfalse\t-\t-\t0.000000"),
            "{report}"
        );
        assert!(
            report.contains("negative_scattered_short_words\tnegative\tfalse\t-\t-\t0.000000"),
            "{report}"
        );

        let json_report = run(&[
            "overlap-scan".into(),
            "--check-fixtures".into(),
            "--json".into(),
        ])
        .unwrap();
        let parsed: Value = serde_json::from_str(&json_report).unwrap();
        assert_eq!(parsed["schema_version"], JSON_SCHEMA);
        assert_eq!(parsed["passed"], true);
        assert_eq!(parsed["cases"].as_array().unwrap().len(), 8);

        // An overly strict threshold (1.0) rejects light paraphrases and fails calibration.
        let strict_err = run(&[
            "overlap-scan".into(),
            "--check-fixtures".into(),
            "--threshold".into(),
            "1.0".into(),
        ])
        .unwrap_err();
        assert!(strict_err.contains("calibration FAILED"), "{strict_err}");
    }

    #[test]
    fn real_repo_manifest_scans_dev_regression_panel_and_sealed_files() {
        let dir = temp_dir("real-manifest");
        let manifest = repo_manifest();
        let train_a = dir.join("train_a.txt");
        let train_b = dir.join("train_b.txt");

        // Plant overlaps across dev (intent-dev.tsv), panel/regression (pilot-panel.tsv),
        // and sealed (harbor-fact-families-v1.tsv), plus clean negative documents.
        let doc_a = concat!(
            "<|family:f1|>\n",
            "User: The rope is 17 metres long, and I need that length in centimetres for a label.\n",
            "Bot: 1700 cm.\n",
            "<|endoftext|>\n",
            "User: Please answer who holds the quay key tonight?\n",
            "Bot: Unknown.\n",
            "<|endoftext|>\n",
            "User: Six times seven?\n",
            "Bot: 42.\n",
            "<|endoftext|>\n",
            "A quiet wooden skiff rested by the limestone quay while grey gulls drifted above the harbor.\n",
            "<|endoftext|>\n",
        );
        let doc_b = concat!(
            "Journal note. At Saltwick Cove, Nora paused before the shift change and placed the brass barometer inside the boathouse cupboard. A cool wind crossed the breakwater while gulls drifted past the outer buoy. Two dories rocked gently against the timber pilings as the evening bell sounded once across the water.\n",
            "<|endoftext|>\n",
            "No overlap here: two copper lanterns hung above the carpenter bench before dawn.\n",
            "<|endoftext|>\n",
        );
        fs::write(&train_a, doc_a).unwrap();
        fs::write(&train_b, doc_b).unwrap();

        let report = run(&[
            "overlap-scan".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--input".into(),
            train_a.to_string_lossy().into_owned(),
            train_b.to_string_lossy().into_owned(),
        ])
        .unwrap();

        assert!(
            report.contains("test/assist/intent-dev.tsv\tdev\t"),
            "{report}"
        );
        assert!(
            report.contains("test/assist/pilot-panel.tsv\tregression\t"),
            "{report}"
        );
        assert!(
            report.contains("test/sealed/harbor-fact-families-v1.tsv\tsealed\t"),
            "{report}"
        );
        // Verify exact counts_by_training_file and counts_by_role sections are present.
        assert!(report.contains("counts_by_role\n"), "{report}");
        assert!(report.contains("counts_by_training_file\n"), "{report}");
        assert!(report.contains("counts_by_reference_file\n"), "{report}");
        assert!(
            report.contains(&format!("{}\t4\t", train_a.display())),
            "{report}"
        );
        assert!(
            report.contains(&format!("{}\t2\t", train_b.display())),
            "{report}"
        );
        // Clean doc_idx=3 in train_a and doc_idx=1 in train_b must NOT appear in pairs.
        let pairs_section = report.split("\noverlapping_pairs\n").nth(1).unwrap();
        assert!(
            !pairs_section.contains(&format!("{}\t3\t", train_a.display())),
            "{pairs_section}"
        );
        assert!(
            !pairs_section.contains(&format!("{}\t1\t", train_b.display())),
            "{pairs_section}"
        );

        // Determinism and JSON structure.
        let json_1 = run(&[
            "overlap-scan".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--input".into(),
            train_a.to_string_lossy().into_owned(),
            train_b.to_string_lossy().into_owned(),
            "--json".into(),
        ])
        .unwrap();
        let json_2 = run(&[
            "overlap-scan".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--input".into(),
            train_a.to_string_lossy().into_owned(),
            train_b.to_string_lossy().into_owned(),
            "--json".into(),
        ])
        .unwrap();
        assert_eq!(json_1, json_2);
        let parsed: Value = serde_json::from_str(&json_1).unwrap();
        assert_eq!(parsed["schema_version"], JSON_SCHEMA);
        assert!(parsed["summary"]["total_overlaps"].as_u64().unwrap() >= 4);

        // --fail-on-overlap fails non-zero when overlaps exist.
        let err = run(&[
            "overlap-scan".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--input".into(),
            train_a.to_string_lossy().into_owned(),
            "--fail-on-overlap".into(),
        ])
        .unwrap_err();
        assert!(err.contains("--fail-on-overlap"), "{err}");

        // Clean-only corpus passes even with --fail-on-overlap.
        let clean = dir.join("clean.txt");
        fs::write(
            &clean,
            "One quiet wooden skiff rested by the limestone quay while grey gulls drifted above the harbor.\n<|endoftext|>\n",
        )
        .unwrap();
        let ok = run(&[
            "overlap-scan".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--input".into(),
            clean.to_string_lossy().into_owned(),
            "--fail-on-overlap".into(),
        ])
        .unwrap();
        assert!(ok.contains("total_overlaps: 0"), "{ok}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_manifest_warns_with_extra_ref_and_fails_when_required() {
        let dir = temp_dir("missing-manifest");
        let empty_cwd = dir.join("cwd");
        let empty_ws = dir.join("ws");
        fs::create_dir_all(&empty_cwd).unwrap();
        fs::create_dir_all(&empty_ws).unwrap();

        let ref_file = dir.join("custom_ref.txt");
        let train_file = dir.join("train.txt");
        fs::write(
            &ref_file,
            "My rope is 17 metres long. I need that length in centimetres for the label.\n",
        )
        .unwrap();
        fs::write(
            &train_file,
            "I need that length in centimetres for the label. My rope is 17 metres long.\n<|endoftext|>\n",
        )
        .unwrap();

        let cfg = ScanConfig::default();
        // Missing manifest + require=false + extra --ref: emits clear notice and scans --ref.
        let res = discover_manifest_path_in(None, &empty_cwd, &empty_ws, false).unwrap();
        let out = scan_with_manifest_resolution(
            &[train_file.to_string_lossy().into_owned()],
            &[ref_file.to_string_lossy().into_owned()],
            vec!["sealed".into()],
            res,
            &cfg,
        )
        .unwrap();
        assert!(out.contains("WARNING: sealed manifest not found"), "{out}");
        assert!(out.contains("total_overlaps: 1"), "{out}");

        // Missing manifest + require=false + NO --ref: fails clearly instead of silent 0 overlaps.
        let res2 = discover_manifest_path_in(None, &empty_cwd, &empty_ws, false).unwrap();
        let err = scan_with_manifest_resolution(
            &[train_file.to_string_lossy().into_owned()],
            &[],
            vec!["sealed".into()],
            res2,
            &cfg,
        )
        .unwrap_err();
        assert!(err.contains("no reference sources available"), "{err}");

        // Missing manifest + require=true: fails closed immediately.
        let err = discover_manifest_path_in(None, &empty_cwd, &empty_ws, true).unwrap_err();
        assert!(err.contains("sealed manifest not found"), "{err}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_flags_and_parameters() {
        let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert!(
            run(&args(&["overlap-scan", "--bogus"]))
                .unwrap_err()
                .contains("unexpected")
        );
        assert!(
            run(&args(&["overlap-scan", "--ngram", "0", "--check-fixtures"]))
                .unwrap_err()
                .contains("--ngram")
        );
        assert!(
            run(&args(&[
                "overlap-scan",
                "--threshold",
                "1.5",
                "--check-fixtures"
            ]))
            .unwrap_err()
            .contains("--threshold")
        );
        assert!(
            run(&args(&[
                "overlap-scan",
                "--input",
                "a.txt",
                "--roles",
                "invalid"
            ]))
            .unwrap_err()
            .contains("unsupported role")
        );
        assert!(
            run(&args(&["overlap-scan", "--ngram", "3", "--ngram", "4"]))
                .unwrap_err()
                .contains("only be specified once")
        );
    }
}
