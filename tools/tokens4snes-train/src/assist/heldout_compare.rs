//! Paired family bootstrap for the versioned, model-free heldout receipt.

use super::assistant_cases::{HEADER, Kind, VERSION};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

const DEFAULT_F1_THRESHOLD: f64 = 0.5;
const JSON_SCHEMA: &str = "heldout-compare-v2";

impl Kind {
    fn metrics(self) -> &'static [&'static str] {
        match self {
            Self::Tool => &[
                "good_form",
                "lexical_call_prefix",
                "lexical_reference_tool_prefix",
            ],
            Self::Answer | Self::Chat => &["good_form", "word_f1"],
        }
    }

    fn is_binary_metric(self, metric_idx: usize) -> bool {
        self == Self::Tool || metric_idx == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Settings<'a> {
    conversations: &'a str,
    tokenizer: &'a str,
    backend: &'a str,
    tokens: usize,
    positions: usize,
    effective_positions: usize,
    total: usize,
}

#[derive(Debug, PartialEq, Eq)]
struct Identity<'a> {
    kind: Kind,
    case: &'a str,
    family: &'a str,
}

#[derive(Debug)]
struct Case<'a> {
    identity: Identity<'a>,
    scores: [f64; 3],
}

#[derive(Debug)]
struct Receipt<'a> {
    model: &'a str,
    settings: Settings<'a>,
    cases: BTreeMap<usize, Case<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transition {
    Lost,
    Gained,
    UnchangedPass,
    UnchangedFail,
}

impl Transition {
    fn classify(base_pass: bool, cand_pass: bool) -> Self {
        match (base_pass, cand_pass) {
            (true, false) => Self::Lost,
            (false, true) => Self::Gained,
            (true, true) => Self::UnchangedPass,
            (false, false) => Self::UnchangedFail,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Lost => "lost",
            Self::Gained => "gained",
            Self::UnchangedPass => "unchanged_pass",
            Self::UnchangedFail => "unchanged_fail",
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::Lost => 0,
            Self::Gained => 1,
            Self::UnchangedPass => 2,
            Self::UnchangedFail => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SeedConsistency {
    AllSeedsLost,
    SomeSeedsLost,
    AllSeedsGained,
    SomeSeedsGained,
    Unchanged,
}

impl SeedConsistency {
    fn classify(lost_count: usize, gained_count: usize, seed_count: usize) -> Self {
        debug_assert!(seed_count > 0);
        debug_assert!(!(lost_count > 0 && gained_count > 0));
        if lost_count == seed_count {
            Self::AllSeedsLost
        } else if lost_count > 0 {
            Self::SomeSeedsLost
        } else if gained_count == seed_count {
            Self::AllSeedsGained
        } else if gained_count > 0 {
            Self::SomeSeedsGained
        } else {
            Self::Unchanged
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::AllSeedsLost => "all_seeds_lost",
            Self::SomeSeedsLost => "some_seeds_lost",
            Self::AllSeedsGained => "all_seeds_gained",
            Self::SomeSeedsGained => "some_seeds_gained",
            Self::Unchanged => "unchanged",
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::AllSeedsLost => 0,
            Self::SomeSeedsLost => 1,
            Self::AllSeedsGained => 2,
            Self::SomeSeedsGained => 3,
            Self::Unchanged => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TransitionCounts {
    lost: usize,
    gained: usize,
    unchanged_pass: usize,
    unchanged_fail: usize,
}

impl TransitionCounts {
    fn record(&mut self, transition: Transition) {
        match transition {
            Transition::Lost => self.lost += 1,
            Transition::Gained => self.gained += 1,
            Transition::UnchangedPass => self.unchanged_pass += 1,
            Transition::UnchangedFail => self.unchanged_fail += 1,
        }
    }

    fn unchanged(self) -> usize {
        self.unchanged_pass + self.unchanged_fail
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ConsistencyCounts {
    all_seeds_lost: usize,
    some_seeds_lost: usize,
    all_seeds_gained: usize,
    some_seeds_gained: usize,
    all_seeds_unchanged: usize,
}

impl ConsistencyCounts {
    fn record(&mut self, status: SeedConsistency) {
        match status {
            SeedConsistency::AllSeedsLost => self.all_seeds_lost += 1,
            SeedConsistency::SomeSeedsLost => self.some_seeds_lost += 1,
            SeedConsistency::AllSeedsGained => self.all_seeds_gained += 1,
            SeedConsistency::SomeSeedsGained => self.some_seeds_gained += 1,
            SeedConsistency::Unchanged => self.all_seeds_unchanged += 1,
        }
    }
}

struct StratumRow {
    seed_label: String,
    kind: Kind,
    metric: &'static str,
    cases: usize,
    families: usize,
    baseline: Option<f64>,
    candidate: Option<f64>,
    delta: Option<f64>,
    interval: Option<(f64, f64)>,
    transitions: TransitionCounts,
}

struct SeedCaseOutcome {
    seed_label: String,
    transition: Transition,
    candidate_score: f64,
    delta: f64,
}

struct CaseTransitionRow {
    index: usize,
    kind: Kind,
    metric_idx: usize,
    metric: &'static str,
    baseline_score: f64,
    case_sha: String,
    family_sha: String,
    status: SeedConsistency,
    lost_count: usize,
    gained_count: usize,
    by_seed: Vec<SeedCaseOutcome>,
}

struct CandidateInfo {
    seed_label: String,
    model: String,
    backend: String,
}

struct CompareOptions {
    expected: Option<usize>,
    resamples: usize,
    seed: u64,
    compare_decoders: bool,
    f1_threshold: f64,
    include_transitions: bool,
    lost_only: bool,
    json: bool,
    multi_seed: bool,
}

struct ComparisonReport {
    expected: usize,
    total: usize,
    resamples: usize,
    seed: u64,
    compare_decoders: bool,
    f1_threshold: f64,
    multi_seed: bool,
    baseline_model: String,
    baseline_backend: String,
    conversations: String,
    tokenizer: String,
    tokens: usize,
    positions: usize,
    effective_positions: usize,
    candidates: Vec<CandidateInfo>,
    strata: Vec<StratumRow>,
    consistency: Vec<(Kind, &'static str, usize, ConsistencyCounts)>,
    transitions: Vec<CaseTransitionRow>,
}

fn passed(kind: Kind, metric_idx: usize, score: f64, f1_threshold: f64) -> bool {
    if kind.is_binary_metric(metric_idx) {
        score >= 0.5
    } else {
        score >= f1_threshold
    }
}

fn kind_rank(kind: Kind) -> u8 {
    match kind {
        Kind::Tool => 0,
        Kind::Answer => 1,
        Kind::Chat => 2,
    }
}

fn supported_backend(backend: &str) -> bool {
    if matches!(backend, "cpu" | "cuda" | "vulkan" | "metal" | "rocm") {
        return true;
    }
    let mut parts = backend.split('-');
    parts.next() == Some("int8")
        && matches!(parts.next(), Some("single" | "legacy"))
        && matches!(parts.next(), Some("6" | "7" | "8" | "9" | "10" | "11"))
        && matches!(parts.next(), Some("6" | "7" | "8" | "9" | "10" | "11"))
        && matches!(parts.next(), Some("8" | "9" | "10" | "11"))
        && matches!(parts.next(), None | Some("rg5"))
        && parts.next().is_none()
}

fn parse(text: &str) -> Result<Receipt<'_>, String> {
    let mut metadata = None;
    let mut cases = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut saw_header = false;
    for (line, row) in text.lines().enumerate() {
        let row = row.trim_start_matches('\u{feff}');
        if row.is_empty() {
            continue;
        }
        if row == HEADER {
            saw_header = true;
            continue;
        }
        if !saw_header {
            return Err("missing versioned heldout case TSV header".into());
        }
        let error = |why: &str| format!("line {}: {why}", line + 1);
        let fields: Vec<_> = row.split('\t').collect();
        let [
            version,
            model,
            conversations,
            tokenizer,
            backend,
            tokens,
            positions,
            effective,
            total,
            index,
            kind,
            case,
            family,
            form,
            called,
            right,
            f1,
        ] = fields[..]
        else {
            return Err(error("incorrect case TSV column count"));
        };
        if version != VERSION {
            return Err(error("unsupported heldout scorer version"));
        }
        if [model, conversations, tokenizer, case, family]
            .iter()
            .any(|value| {
                value.len() != 64
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            })
        {
            return Err(error("invalid lowercase SHA-256 field"));
        }
        let number = |value: &str| {
            value
                .parse::<usize>()
                .map_err(|_| error("invalid numeric header field"))
        };
        let settings = Settings {
            conversations,
            tokenizer,
            backend,
            tokens: number(tokens)?,
            positions: number(positions)?,
            effective_positions: number(effective)?,
            total: number(total)?,
        };
        let index = number(index)?;
        if !supported_backend(backend) {
            return Err(error("unsupported heldout backend label"));
        }
        if settings.tokens == 0
            || (backend.starts_with("int8-") && (settings.tokens > 256 || settings.positions > 256))
            || settings.effective_positions == 0
            || settings.effective_positions > settings.positions
            || index >= settings.total
        {
            return Err(error("invalid decoder budget or case index"));
        }
        let current = (model, settings);
        if metadata.as_ref().is_some_and(|first| first != &current) {
            return Err(error("mixed provenance in one model receipt"));
        }
        metadata.get_or_insert(current);
        let kind = Kind::ALL
            .into_iter()
            .find(|k| k.name() == kind)
            .ok_or_else(|| error("unknown case stratum"))?;
        let binary = |value: &str| match value {
            "0" => Ok(0.0),
            "1" => Ok(1.0),
            _ => Err(error("expected a binary score")),
        };
        let form = binary(form)?;
        let scores = if kind == Kind::Tool {
            let called = binary(called)?;
            let right = binary(right)?;
            if f1 != "-" || right > called {
                return Err(error("inconsistent tool scores"));
            }
            [form, called, right]
        } else {
            let f1 = f1
                .parse::<f64>()
                .ok()
                .filter(|value| (0.0..=1.0).contains(value));
            if called != "-" || right != "-" {
                return Err(error(
                    "tool scores must be absent for answer and chat cases",
                ));
            }
            [form, f1.ok_or_else(|| error("invalid word F1"))?, 0.0]
        };
        let case_data = Case {
            identity: Identity { kind, case, family },
            scores,
        };
        if !seen.insert(case) || cases.insert(index, case_data).is_some() {
            return Err(error("duplicate case digest or case index"));
        }
    }
    let (model, settings) = metadata.ok_or("no heldout case rows")?;
    Ok(Receipt {
        model,
        settings,
        cases,
    })
}

fn complete(receipt: &Receipt<'_>, expected: usize, label: &str) -> Result<(), String> {
    if expected == 0 || expected > receipt.settings.total {
        return Err(format!(
            "expected case count must be in 1..={}",
            receipt.settings.total
        ));
    }
    if !receipt.cases.keys().copied().eq(0..expected) {
        return Err(format!(
            "{label} receipt must contain exactly cases 0 through {}",
            expected - 1
        ));
    }
    Ok(())
}

#[derive(Default)]
struct Family {
    cases: usize,
    delta: [f64; 3],
}

/// SplitMix64 with rejection sampling for a uniform family index.
fn next_index(state: &mut u64, limit: usize) -> usize {
    let limit = limit as u64;
    let threshold = limit.wrapping_neg() % limit;
    loop {
        *state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^= z >> 31;
        if z >= threshold {
            return (z % limit) as usize;
        }
    }
}

fn intervals(families: &[Family], resamples: usize, seed: u64) -> [Option<(f64, f64)>; 3] {
    if families.len() < 2 {
        return [None; 3];
    }
    let mut state = seed;
    let mut draws = std::array::from_fn::<_, 3, _>(|_| Vec::with_capacity(resamples));
    for _ in 0..resamples {
        let mut count = 0;
        let mut total = [0.0; 3];
        for _ in families {
            let family = &families[next_index(&mut state, families.len())];
            count += family.cases;
            for (total, delta) in total.iter_mut().zip(family.delta) {
                *total += delta;
            }
        }
        for (draw, total) in draws.iter_mut().zip(total) {
            draw.push(total / count as f64);
        }
    }
    draws.map(|mut draw| {
        draw.sort_unstable_by(f64::total_cmp);
        let last = draw.len() - 1;
        Some((draw[last / 40], draw[(last * 39).div_ceil(40)]))
    })
}

fn build_comparison(
    baseline: &Receipt<'_>,
    candidates: &[(&str, &Receipt<'_>)],
    opts: &CompareOptions,
) -> Result<ComparisonReport, String> {
    if candidates.is_empty() {
        return Err("at least one candidate receipt is required".into());
    }
    if !opts.f1_threshold.is_finite() || opts.f1_threshold <= 0.0 || opts.f1_threshold > 1.0 {
        return Err("--f1-threshold must be finite and in (0.0, 1.0]".into());
    }
    let expected = opts.expected.unwrap_or(baseline.settings.total);
    complete(baseline, expected, "baseline")?;

    for (label, candidate) in candidates {
        let mut settings = candidate.settings;
        if opts.compare_decoders {
            if baseline.model != candidate.model || baseline.settings.backend == settings.backend {
                return Err(
                    "--compare-decoders needs one model digest and two different decoder labels"
                        .into(),
                );
            }
            settings.backend = baseline.settings.backend;
        }
        if baseline.settings != settings {
            return Err(
                "heldout corpus, tokenizer, decoder settings or case population differ".into(),
            );
        }
        let receipt_label = if opts.multi_seed {
            format!("candidate ({label})")
        } else {
            "candidate".to_string()
        };
        complete(candidate, expected, &receipt_label)?;
        for (index, (a, b)) in baseline
            .cases
            .values()
            .zip(candidate.cases.values())
            .enumerate()
        {
            if a.identity != b.identity {
                return Err(format!(
                    "heldout case, family or stratum differs at index {index}"
                ));
            }
            if !opts.compare_decoders && baseline.model == candidate.model && a.scores != b.scores {
                return Err(format!("same-model receipts disagree at index {index}"));
            }
        }
    }

    let mut strata = Vec::new();
    for (seed_label, candidate) in candidates {
        let pairs: Vec<_> = baseline
            .cases
            .values()
            .zip(candidate.cases.values())
            .collect();
        for kind in Kind::ALL {
            let mut families = BTreeMap::<_, Family>::new();
            let (mut sum_a, mut sum_b) = ([0.0; 3], [0.0; 3]);
            let mut counts = [TransitionCounts::default(); 3];
            let mut count = 0;
            for &(a, b) in &pairs {
                if a.identity.kind != kind {
                    continue;
                }
                let family = families.entry(a.identity.family).or_default();
                family.cases += 1;
                count += 1;
                for i in 0..kind.metrics().len() {
                    sum_a[i] += a.scores[i];
                    sum_b[i] += b.scores[i];
                    family.delta[i] += b.scores[i] - a.scores[i];
                    let base_pass = passed(kind, i, a.scores[i], opts.f1_threshold);
                    let cand_pass = passed(kind, i, b.scores[i], opts.f1_threshold);
                    counts[i].record(Transition::classify(base_pass, cand_pass));
                }
            }
            let families: Vec<_> = families.into_values().collect();
            let ranges = intervals(&families, opts.resamples, opts.seed);
            for (i, &metric) in kind.metrics().iter().enumerate() {
                let (base_mean, cand_mean, delta) = if count == 0 {
                    (None, None, None)
                } else {
                    let a = sum_a[i] / count as f64;
                    let b = sum_b[i] / count as f64;
                    (Some(a), Some(b), Some(b - a))
                };
                strata.push(StratumRow {
                    seed_label: (*seed_label).to_string(),
                    kind,
                    metric,
                    cases: count,
                    families: families.len(),
                    baseline: base_mean,
                    candidate: cand_mean,
                    delta,
                    interval: if count == 0 { None } else { ranges[i] },
                    transitions: counts[i],
                });
            }
        }
    }

    let seed_count = candidates.len();
    let mut consistency_map: BTreeMap<(u8, usize), (Kind, &'static str, usize, ConsistencyCounts)> =
        BTreeMap::new();
    for kind in Kind::ALL {
        for (metric_idx, &metric) in kind.metrics().iter().enumerate() {
            consistency_map.insert(
                (kind_rank(kind), metric_idx),
                (kind, metric, 0, ConsistencyCounts::default()),
            );
        }
    }

    let mut transitions = Vec::new();
    for (&index, base_case) in &baseline.cases {
        let kind = base_case.identity.kind;
        for (metric_idx, &metric) in kind.metrics().iter().enumerate() {
            let base_score = base_case.scores[metric_idx];
            let base_pass = passed(kind, metric_idx, base_score, opts.f1_threshold);
            let mut by_seed = Vec::with_capacity(seed_count);
            let mut lost_count = 0usize;
            let mut gained_count = 0usize;
            for (seed_label, cand_receipt) in candidates {
                let cand_case = &cand_receipt.cases[&index];
                let cand_score = cand_case.scores[metric_idx];
                let cand_pass = passed(kind, metric_idx, cand_score, opts.f1_threshold);
                let transition = Transition::classify(base_pass, cand_pass);
                if transition == Transition::Lost {
                    lost_count += 1;
                } else if transition == Transition::Gained {
                    gained_count += 1;
                }
                by_seed.push(SeedCaseOutcome {
                    seed_label: (*seed_label).to_string(),
                    transition,
                    candidate_score: cand_score,
                    delta: cand_score - base_score,
                });
            }
            let status = SeedConsistency::classify(lost_count, gained_count, seed_count);
            if let Some(entry) = consistency_map.get_mut(&(kind_rank(kind), metric_idx)) {
                entry.2 += 1;
                entry.3.record(status);
            }
            transitions.push(CaseTransitionRow {
                index,
                kind,
                metric_idx,
                metric,
                baseline_score: base_score,
                case_sha: base_case.identity.case.to_string(),
                family_sha: base_case.identity.family.to_string(),
                status,
                lost_count,
                gained_count,
                by_seed,
            });
        }
    }

    transitions.sort_by(|a, b| {
        if opts.multi_seed {
            a.status
                .sort_rank()
                .cmp(&b.status.sort_rank())
                .then_with(|| b.lost_count.cmp(&a.lost_count))
                .then_with(|| b.gained_count.cmp(&a.gained_count))
                .then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind)))
                .then_with(|| a.metric_idx.cmp(&b.metric_idx))
                .then_with(|| a.index.cmp(&b.index))
        } else {
            a.by_seed[0]
                .transition
                .sort_rank()
                .cmp(&b.by_seed[0].transition.sort_rank())
                .then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind)))
                .then_with(|| a.metric_idx.cmp(&b.metric_idx))
                .then_with(|| a.index.cmp(&b.index))
        }
    });

    Ok(ComparisonReport {
        expected,
        total: baseline.settings.total,
        resamples: opts.resamples,
        seed: opts.seed,
        compare_decoders: opts.compare_decoders,
        f1_threshold: opts.f1_threshold,
        multi_seed: opts.multi_seed,
        baseline_model: baseline.model.to_string(),
        baseline_backend: baseline.settings.backend.to_string(),
        conversations: baseline.settings.conversations.to_string(),
        tokenizer: baseline.settings.tokenizer.to_string(),
        tokens: baseline.settings.tokens,
        positions: baseline.settings.positions,
        effective_positions: baseline.settings.effective_positions,
        candidates: candidates
            .iter()
            .map(|(label, r)| CandidateInfo {
                seed_label: (*label).to_string(),
                model: r.model.to_string(),
                backend: r.settings.backend.to_string(),
            })
            .collect(),
        strata,
        consistency: consistency_map.into_values().collect(),
        transitions,
    })
}

fn format_transitions_tsv(report: &ComparisonReport, lost_only: bool) -> String {
    let mut out = String::new();
    let rows = report
        .transitions
        .iter()
        .filter(|row| !lost_only || row.lost_count > 0);
    if report.multi_seed {
        out.push_str(
            "index\tstratum\tmetric\tstatus\tlost_seeds\tgained_seeds\tbaseline\tby_seed\tcase_sha256\tfamily_sha256\n",
        );
        let seed_count = report.candidates.len();
        for row in rows {
            let by_seed = row
                .by_seed
                .iter()
                .map(|s| {
                    format!(
                        "{}={}({:.6})",
                        s.seed_label,
                        s.transition.label(),
                        s.candidate_score
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}/{}\t{}/{}\t{:.6}\t{}\t{}\t{}",
                row.index,
                row.kind.name(),
                row.metric,
                row.status.label(),
                row.lost_count,
                seed_count,
                row.gained_count,
                seed_count,
                row.baseline_score,
                by_seed,
                row.case_sha,
                row.family_sha,
            )
            .unwrap();
        }
    } else {
        out.push_str(
            "index\tstratum\tmetric\ttransition\tbaseline\tcandidate\tdelta\tcase_sha256\tfamily_sha256\n",
        );
        for row in rows {
            let outcome = &row.by_seed[0];
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{:.6}\t{:.6}\t{:.6}\t{}\t{}",
                row.index,
                row.kind.name(),
                row.metric,
                outcome.transition.label(),
                row.baseline_score,
                outcome.candidate_score,
                outcome.delta,
                row.case_sha,
                row.family_sha,
            )
            .unwrap();
        }
    }
    out
}

fn format_text(
    report: &ComparisonReport,
    include_transitions: bool,
    lost_only: bool,
    transitions_out: Option<&str>,
) -> String {
    let mut out = if report.multi_seed {
        let mut head = format!(
            "heldout comparison, {}/{} cases, {} candidate seeds, {} paired family bootstrap draws, seed {}\n\
             baseline {} export {} tokenizer {}\n\
             baseline backend {} tokens {} positions {} effective {}\n",
            report.expected,
            report.total,
            report.candidates.len(),
            report.resamples,
            report.seed,
            report.baseline_model,
            report.conversations,
            report.tokenizer,
            report.baseline_backend,
            report.tokens,
            report.positions,
            report.effective_positions,
        );
        for cand in &report.candidates {
            writeln!(
                head,
                "candidate {} model {} backend {}",
                cand.seed_label, cand.model, cand.backend
            )
            .unwrap();
        }
        head.push_str(
            "delta = candidate minus baseline; 95% percentile interval over observed families within each stratum\n\
             lexical tool metrics match line prefixes; good_form is reported separately\n",
        );
        head
    } else {
        let cand = &report.candidates[0];
        format!(
            "heldout comparison, {}/{} cases, {} paired family bootstrap draws, seed {}\n\
             baseline {} candidate {} export {} tokenizer {}\n\
             baseline backend {} candidate backend {} tokens {} positions {} effective {}\n\
             delta = candidate minus baseline; 95% percentile interval over observed families within each stratum\n\
             lexical tool metrics match line prefixes; good_form is reported separately\n",
            report.expected,
            report.total,
            report.resamples,
            report.seed,
            report.baseline_model,
            cand.model,
            report.conversations,
            report.tokenizer,
            report.baseline_backend,
            cand.backend,
            report.tokens,
            report.positions,
            report.effective_positions,
        )
    };

    if report.multi_seed {
        out.push_str(
            "seed\tstratum\tmetric\tcases\tfamilies\tbaseline\tcandidate\tdelta\tlow_95\thigh_95\n",
        );
    } else {
        out.push_str(
            "stratum\tmetric\tcases\tfamilies\tbaseline\tcandidate\tdelta\tlow_95\thigh_95\n",
        );
    }
    for row in &report.strata {
        if report.multi_seed {
            write!(out, "{}\t", row.seed_label).unwrap();
        }
        write!(
            out,
            "{}\t{}\t{}\t{}",
            row.kind.name(),
            row.metric,
            row.cases,
            row.families
        )
        .unwrap();
        match (row.baseline, row.candidate, row.delta) {
            (Some(a), Some(b), Some(d)) => {
                write!(out, "\t{a:.6}\t{b:.6}\t{d:.6}").unwrap();
                if let Some((lo, hi)) = row.interval {
                    writeln!(out, "\t{lo:.6}\t{hi:.6}").unwrap();
                } else {
                    out.push_str("\t-\t-\n");
                }
            }
            _ => out.push_str("\t-\t-\t-\t-\t-\n"),
        }
    }

    writeln!(
        out,
        "\ntransition_summary (word_f1 pass threshold {:.6})",
        report.f1_threshold
    )
    .unwrap();
    if report.multi_seed {
        out.push_str(
            "seed\tstratum\tmetric\tcases\tlost\tgained\tunchanged\tunchanged_pass\tunchanged_fail\n",
        );
    } else {
        out.push_str(
            "stratum\tmetric\tcases\tlost\tgained\tunchanged\tunchanged_pass\tunchanged_fail\n",
        );
    }
    for row in &report.strata {
        if report.multi_seed {
            write!(out, "{}\t", row.seed_label).unwrap();
        }
        writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.kind.name(),
            row.metric,
            row.cases,
            row.transitions.lost,
            row.transitions.gained,
            row.transitions.unchanged(),
            row.transitions.unchanged_pass,
            row.transitions.unchanged_fail,
        )
        .unwrap();
    }

    if report.multi_seed {
        writeln!(
            out,
            "\nseed_consistency ({} seeds)",
            report.candidates.len()
        )
        .unwrap();
        out.push_str(
            "stratum\tmetric\tcases\tall_seeds_lost\tsome_seeds_lost\tall_seeds_gained\tsome_seeds_gained\tall_seeds_unchanged\n",
        );
        for (kind, metric, cases, counts) in &report.consistency {
            writeln!(
                out,
                "{}\t{metric}\t{cases}\t{}\t{}\t{}\t{}\t{}",
                kind.name(),
                counts.all_seeds_lost,
                counts.some_seeds_lost,
                counts.all_seeds_gained,
                counts.some_seeds_gained,
                counts.all_seeds_unchanged,
            )
            .unwrap();
        }
    }

    if include_transitions || lost_only {
        out.push_str("\ncase_transitions\n");
        out.push_str(&format_transitions_tsv(report, lost_only));
    }

    if let Some(path) = transitions_out {
        writeln!(out, "\nwrote transitions TSV: {path}").unwrap();
    }
    out
}

fn format_json(
    report: &ComparisonReport,
    lost_only: bool,
    transitions_out: Option<&str>,
) -> Result<String, String> {
    let strata: Vec<Value> = report
        .strata
        .iter()
        .map(|row| {
            json!({
                "seed": row.seed_label,
                "stratum": row.kind.name(),
                "metric": row.metric,
                "cases": row.cases,
                "families": row.families,
                "baseline": row.baseline,
                "candidate": row.candidate,
                "delta": row.delta,
                "low_95": row.interval.map(|(lo, _)| lo),
                "high_95": row.interval.map(|(_, hi)| hi),
                "lost": row.transitions.lost,
                "gained": row.transitions.gained,
                "unchanged": row.transitions.unchanged(),
                "unchanged_pass": row.transitions.unchanged_pass,
                "unchanged_fail": row.transitions.unchanged_fail,
            })
        })
        .collect();
    let consistency: Vec<Value> = report
        .consistency
        .iter()
        .map(|(kind, metric, cases, counts)| {
            json!({
                "stratum": kind.name(),
                "metric": metric,
                "cases": cases,
                "all_seeds_lost": counts.all_seeds_lost,
                "some_seeds_lost": counts.some_seeds_lost,
                "all_seeds_gained": counts.all_seeds_gained,
                "some_seeds_gained": counts.some_seeds_gained,
                "all_seeds_unchanged": counts.all_seeds_unchanged,
            })
        })
        .collect();
    let transitions: Vec<Value> = report
        .transitions
        .iter()
        .filter(|row| !lost_only || row.lost_count > 0)
        .map(|row| {
            let by_seed: Vec<Value> = row
                .by_seed
                .iter()
                .map(|s| {
                    json!({
                        "seed": s.seed_label,
                        "transition": s.transition.label(),
                        "candidate": s.candidate_score,
                        "delta": s.delta,
                    })
                })
                .collect();
            json!({
                "index": row.index,
                "stratum": row.kind.name(),
                "metric": row.metric,
                "status": if report.multi_seed {
                    row.status.label()
                } else {
                    row.by_seed[0].transition.label()
                },
                "lost_seeds": row.lost_count,
                "gained_seeds": row.gained_count,
                "seed_count": report.candidates.len(),
                "baseline": row.baseline_score,
                "case_sha256": row.case_sha,
                "family_sha256": row.family_sha,
                "by_seed": by_seed,
            })
        })
        .collect();
    let candidates: Vec<Value> = report
        .candidates
        .iter()
        .map(|c| {
            json!({
                "seed": c.seed_label,
                "model_sha256": c.model,
                "backend": c.backend,
            })
        })
        .collect();
    let doc = json!({
        "schema_version": JSON_SCHEMA,
        "baseline": {
            "model_sha256": report.baseline_model,
            "backend": report.baseline_backend,
        },
        "candidates": candidates,
        "settings": {
            "conversations_sha256": report.conversations,
            "tokenizer_sha256": report.tokenizer,
            "tokens": report.tokens,
            "positions": report.positions,
            "effective_positions": report.effective_positions,
            "expected_cases": report.expected,
            "total_cases": report.total,
            "resamples": report.resamples,
            "bootstrap_seed": report.seed,
            "compare_decoders": report.compare_decoders,
            "word_f1_threshold": report.f1_threshold,
            "lost_only": lost_only,
            "multi_seed": report.multi_seed,
        },
        "transitions_out": transitions_out,
        "strata": strata,
        "seed_consistency": consistency,
        "case_transitions": transitions,
    });
    serde_json::to_string_pretty(&doc).map_err(|e| format!("serialize JSON: {e}"))
}

#[cfg(test)]
fn compare(
    baseline: &Receipt<'_>,
    candidate: &Receipt<'_>,
    expected: Option<usize>,
    resamples: usize,
    seed: u64,
) -> Result<String, String> {
    compare_pairs(baseline, candidate, expected, resamples, seed, false)
}

/// Change one axis at a time. The explicit decoder ablation holds the
/// checkpoint fixed. Budget, input and family checks apply to both modes.
#[cfg(test)]
fn compare_pairs(
    baseline: &Receipt<'_>,
    candidate: &Receipt<'_>,
    expected: Option<usize>,
    resamples: usize,
    seed: u64,
    decoders: bool,
) -> Result<String, String> {
    let opts = CompareOptions {
        expected,
        resamples,
        seed,
        compare_decoders: decoders,
        f1_threshold: DEFAULT_F1_THRESHOLD,
        include_transitions: false,
        lost_only: false,
        json: false,
        multi_seed: false,
    };
    let report = build_comparison(baseline, &[("candidate", candidate)], &opts)?;
    Ok(format_text(&report, false, false, None))
}

fn is_valid_seed_label(label: &str) -> bool {
    !label.is_empty()
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn parse_candidate_spec(raw: &str, ordinal: usize) -> Result<(String, String), String> {
    if let Some((label, path)) = raw.split_once('=')
        && !label.contains(['/', '\\'])
    {
        if !is_valid_seed_label(label) || path.is_empty() {
            return Err(format!(
                "invalid --candidates entry {raw:?}: use <path> or <label>=<path> with ASCII label"
            ));
        }
        return Ok((label.to_string(), path.to_string()));
    }
    Ok((format!("seed{ordinal}"), raw.to_string()))
}

/// These receipt commands must reject typos and duplicate options rather
/// than silently substitute a default case window or decode budget.
pub(super) fn validate_flags(
    args: &[String],
    values: &[&str],
    toggles: &[&str],
    list: Option<&str>,
) -> Result<(), String> {
    let mut pending = args.iter().skip(1).map(String::as_str).peekable();
    let mut seen = HashSet::new();
    while let Some(option) = pending.next() {
        if !seen.insert(option) {
            return Err(format!("{option} may only be specified once"));
        }
        if toggles.contains(&option) {
            continue;
        }
        if list == Some(option) {
            if pending.next_if(|value| !value.starts_with("--")).is_none() {
                return Err(format!("{option} needs at least one value"));
            }
            while pending.next_if(|value| !value.starts_with("--")).is_some() {}
        } else if !values.contains(&option) {
            return Err(format!(
                "{option}: unexpected argument; use separate option and value"
            ));
        } else if pending.next_if(|value| !value.starts_with("--")).is_none() {
            return Err(format!("{option} needs a value"));
        }
    }
    Ok(())
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    validate_flags(
        args,
        &[
            "--baseline",
            "--candidate",
            "--cases",
            "--resamples",
            "--seed",
            "--f1-threshold",
            "--transitions-out",
        ],
        &[
            "--compare-decoders",
            "--transitions",
            "--lost-only",
            "--json",
        ],
        Some("--candidates"),
    )?;
    let read_file = |path: &str| -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))
    };
    let number = |name: &str| -> Result<Option<u64>, String> {
        args.iter()
            .position(|arg| arg == name)
            .map(|index| {
                args.get(index + 1)
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| format!("{name} requires a nonnegative integer"))
            })
            .transpose()
    };
    let expected = number("--cases")?
        .map(usize::try_from)
        .transpose()
        .map_err(|_| "case count too large")?;
    let resamples = number("--resamples")?.unwrap_or(2000);
    if !(100..=100_000).contains(&resamples) {
        return Err("--resamples must be in 100..=100000".into());
    }
    let seed = number("--seed")?.unwrap_or(1);
    let f1_threshold = match crate::flag(args, "--f1-threshold") {
        Some(raw) => raw
            .parse::<f64>()
            .map_err(|_| "--f1-threshold requires a number in (0.0, 1.0]".to_string())?,
        None => DEFAULT_F1_THRESHOLD,
    };
    if !f1_threshold.is_finite() || f1_threshold <= 0.0 || f1_threshold > 1.0 {
        return Err("--f1-threshold must be finite and in (0.0, 1.0]".into());
    }
    let baseline_path = crate::flag(args, "--baseline")
        .filter(|value| !value.starts_with("--"))
        .ok_or("--baseline <case.tsv> is required")?;
    let single_candidate =
        crate::flag(args, "--candidate").filter(|value| !value.starts_with("--"));
    let multi_candidates: Vec<String> = args
        .iter()
        .position(|a| a == "--candidates")
        .map(|pos| {
            args[pos + 1..]
                .iter()
                .take_while(|a| !a.starts_with("--"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if single_candidate.is_some() && !multi_candidates.is_empty() {
        return Err("choose either --candidate or --candidates, not both".into());
    }
    if single_candidate.is_none() && multi_candidates.is_empty() {
        return Err("--candidate <case.tsv> or --candidates <spec>... is required".into());
    }

    let baseline_raw = read_file(&baseline_path)?;
    let baseline = parse(&baseline_raw).map_err(|e| format!("baseline: {e}"))?;

    let multi_seed = !multi_candidates.is_empty();
    let candidate_specs: Vec<(String, String)> = if multi_seed {
        let mut seen_labels = HashSet::new();
        let mut specs = Vec::with_capacity(multi_candidates.len());
        for (idx, raw) in multi_candidates.iter().enumerate() {
            let (label, path) = parse_candidate_spec(raw, idx + 1)?;
            if !seen_labels.insert(label.clone()) {
                return Err(format!("duplicate candidate seed label {label:?}"));
            }
            specs.push((label, path));
        }
        specs
    } else {
        vec![("candidate".to_string(), single_candidate.unwrap())]
    };

    let mut candidate_texts = Vec::with_capacity(candidate_specs.len());
    for (label, path) in &candidate_specs {
        candidate_texts.push((label.as_str(), read_file(path)?));
    }
    let mut parsed_candidates = Vec::with_capacity(candidate_texts.len());
    for (label, text) in &candidate_texts {
        let receipt = parse(text).map_err(|e| format!("candidate {label}: {e}"))?;
        parsed_candidates.push((*label, receipt));
    }
    let candidate_refs: Vec<(&str, &Receipt<'_>)> = parsed_candidates
        .iter()
        .map(|(label, receipt)| (*label, receipt))
        .collect();

    let opts = CompareOptions {
        expected,
        resamples: resamples as usize,
        seed,
        compare_decoders: args.iter().any(|a| a == "--compare-decoders"),
        f1_threshold,
        include_transitions: args.iter().any(|a| a == "--transitions"),
        lost_only: args.iter().any(|a| a == "--lost-only"),
        json: args.iter().any(|a| a == "--json"),
        multi_seed,
    };
    let report = build_comparison(&baseline, &candidate_refs, &opts)?;
    let transitions_out = crate::flag(args, "--transitions-out");
    if let Some(ref out_path) = transitions_out {
        let tsv = format_transitions_tsv(&report, opts.lost_only);
        crate::write_new(out_path, tsv.as_bytes())?;
    }
    if opts.json {
        format_json(&report, opts.lost_only, transitions_out.as_deref())
    } else {
        Ok(format_text(
            &report,
            opts.include_transitions,
            opts.lost_only,
            transitions_out.as_deref(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-heldout-compare-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn heldout_compare_rejects_misspelled_duplicate_and_valueless_options() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(|value| (*value).to_string())
                .collect::<Vec<_>>()
        };
        for option in ["--cases=60", "--resampels"] {
            assert!(
                run(&args(&["heldout-compare", option]))
                    .unwrap_err()
                    .contains("unexpected argument")
            );
        }
        assert!(
            run(&args(&["heldout-compare", "--cases", "4", "--cases", "5"]))
                .unwrap_err()
                .contains("only be specified once")
        );
        assert!(
            run(&args(&["heldout-compare", "--baseline", "--cases", "4"]))
                .unwrap_err()
                .contains("--baseline needs a value")
        );
        assert!(
            run(&args(&[
                "heldout-compare",
                "--baseline",
                "a.tsv",
                "--candidate",
                "b.tsv",
                "--candidates",
                "c.tsv"
            ]))
            .unwrap_err()
            .contains("not both")
        );
        assert!(
            run(&args(&[
                "heldout-compare",
                "--baseline",
                "a.tsv",
                "--candidate",
                "b.tsv",
                "--f1-threshold",
                "0"
            ]))
            .unwrap_err()
            .contains("--f1-threshold")
        );
        assert!(
            validate_flags(
                &args(&[
                    "heldout", "--models", "a.bin", "b.bin", "--tsv", "--offset", "20"
                ]),
                &["--offset"],
                &["--tsv"],
                Some("--models"),
            )
            .is_ok()
        );
    }

    fn row(
        model: &str,
        index: usize,
        case: usize,
        family: char,
        kind: &str,
        scores: &str,
    ) -> String {
        format!(
            "{VERSION}\t{}\t{}\t{}\tcpu\t120\t256\t256\t4\t{index}\t{kind}\t{case:064x}\t{}\t{scores}\n",
            model.repeat(64),
            "1".repeat(64),
            "2".repeat(64),
            family.to_string().repeat(64),
        )
    }

    fn rows(model: &str, improved: bool) -> [String; 4] {
        let good = "1\t1\t1\t-";
        let bad = "0\t0\t0\t-";
        let (first, third) = if improved { (good, bad) } else { (bad, good) };
        [
            row(model, 0, 10, 'a', "tool", first),
            row(model, 1, 11, 'a', "tool", first),
            row(model, 2, 12, 'b', "tool", third),
            row(model, 3, 13, 'b', "answer", "1\t-\t-\t0.5"),
        ]
    }

    fn file(rows: &[String]) -> String {
        format!("{HEADER}\n{}", rows.concat())
    }

    #[test]
    fn heldout_pairs_case_weighted_deltas_and_samples_whole_families() {
        let baseline = file(&rows("a", false));
        let mut shuffled = rows("b", true);
        shuffled.reverse();
        let candidate = format!("{}{}", file(&shuffled[..2]), file(&shuffled[2..]));
        let a = parse(&baseline).unwrap();
        let b = parse(&candidate).unwrap();
        let result = compare(&a, &b, None, 200, 9).unwrap();
        assert!(result.lines().nth(1).unwrap().starts_with("baseline "));
        assert!(result.contains("tool\tlexical_call_prefix\t"));
        assert!(result.contains("tool\tlexical_reference_tool_prefix\t"));
        assert!(
            result.contains(
                "tool\tgood_form\t3\t2\t0.333333\t0.666667\t0.333333\t-1.000000\t1.000000"
            )
        );
        assert!(result.contains("answer\tword_f1\t1\t1\t0.500000\t0.500000\t0.000000\t-\t-"));
        assert!(result.contains("chat\tword_f1\t0\t0\t-\t-\t-\t-\t-"));
        // Per-stratum transition summary appears alongside totals.
        assert!(result.contains("transition_summary"));
        assert!(result.contains("tool\tgood_form\t3\t1\t2\t0\t0\t0"));
        assert!(result.contains("answer\tword_f1\t1\t0\t0\t1\t1\t0"));
        let ordered = file(&rows("b", true));
        assert_eq!(
            result,
            compare(&a, &parse(&ordered).unwrap(), None, 200, 9).unwrap()
        );
        let unchanged = compare(&a, &a, None, 200, 9).unwrap();
        assert!(
            unchanged.contains(
                "tool\tgood_form\t3\t2\t0.333333\t0.333333\t0.000000\t0.000000\t0.000000"
            )
        );
        assert!(unchanged.contains("tool\tgood_form\t3\t0\t0\t3\t1\t2"));
        assert!(!result.contains("Call:"));
        let changed_same_model = file(&rows("a", true));
        let changed_same_model = parse(&changed_same_model).unwrap();
        assert!(
            compare(&a, &changed_same_model, None, 200, 9)
                .unwrap_err()
                .contains("same-model")
        );
    }

    #[test]
    fn heldout_refuses_incomplete_mismatched_and_invalid_case_receipts() {
        let a_text = file(&rows("a", false));
        let baseline = parse(&a_text).unwrap();
        let changed = rows("b", true);
        let prefix = file(&changed[..3]);
        let prefix_b = parse(&prefix).unwrap();
        assert!(
            compare(&baseline, &prefix_b, None, 200, 9)
                .unwrap_err()
                .contains("candidate receipt")
        );
        let prefix_a = file(&rows("a", false)[..3]);
        assert!(compare(&parse(&prefix_a).unwrap(), &prefix_b, None, 200, 9).is_err());
        assert!(compare(&parse(&prefix_a).unwrap(), &prefix_b, Some(3), 200, 9).is_ok());
        assert!(compare(&baseline, &prefix_b, Some(3), 200, 9).is_err());
        let gap = file(&[changed[0].clone(), changed[3].clone()]);
        assert!(
            compare(
                &parse(&gap).unwrap(),
                &parse(&gap).unwrap(),
                Some(2),
                200,
                9
            )
            .is_err()
        );
        let duplicate = file(&[changed[0].clone(), changed[0].clone()]);
        assert!(parse(&duplicate).unwrap_err().contains("duplicate"));

        let mismatched = file(&changed).replace("\tcpu\t", "\tcuda\t");
        assert!(
            compare(&baseline, &parse(&mismatched).unwrap(), None, 200, 9)
                .unwrap_err()
                .contains("settings")
        );
        let mut mismatched = rows("b", true);
        mismatched[1] = row("b", 1, 11, 'c', "tool", "1\t1\t1\t-");
        let mismatch = file(&mismatched);
        assert!(
            compare(&baseline, &parse(&mismatch).unwrap(), None, 200, 9)
                .unwrap_err()
                .contains("index 1")
        );
        let mixed = file(&[changed[0].clone(), rows("a", false)[1].clone()]);
        assert!(parse(&mixed).unwrap_err().contains("mixed provenance"));
        assert!(parse(&file(&[row("b", 0, 10, 'a', "chat", "1\t-\t-\tNaN")])).is_err());
        assert!(parse(&file(&[row("b", 0, 10, 'a', "tool", "1\t0\t1\t-")])).is_err());
        assert!(parse(&changed[0]).is_err());
    }

    #[test]
    fn decoder_comparison_pins_checkpoint_budget_and_case_identity() {
        let a = file(&rows("a", false));
        let same = file(&rows("a", true)).replace("\tcpu\t", "\tint8-single-8-8-9\t");
        let baseline = parse(&a).unwrap();
        let compare_to =
            |text: &str| compare_pairs(&baseline, &parse(text).unwrap(), None, 200, 7, true);
        let report = compare_to(&same).unwrap();
        assert!(report.contains("baseline backend cpu candidate backend int8-single-8-8-9"));
        assert!(compare_to(&a).is_err());
        assert!(compare_to(&same.replace(&"a".repeat(64), &"c".repeat(64))).is_err());
        assert!(compare_to(&same.replace("\t120\t", "\t121\t")).is_err());
        assert!(compare_to(&same.replace(&"1".repeat(64), &"c".repeat(64))).is_err());
        assert!(
            compare_to(&same.replace(&format!("{:064x}", 10), &format!("{:064x}", 42))).is_err()
        );
        assert!(parse(&same.replace("\t120\t", "\t257\t")).is_err());
        assert!(parse(&same.replace("\t256\t256\t", "\t257\t256\t")).is_err());
        assert!(compare(&baseline, &parse(&same).unwrap(), None, 200, 7).is_err());
    }

    #[test]
    fn heldout_compares_only_identical_supported_integer_formats() {
        let a_text = file(&rows("a", false)).replace("\tcpu\t", "\tint8-single-8-8-9\t");
        let b_text = file(&rows("b", true)).replace("\tcpu\t", "\tint8-single-8-8-9\t");
        let a = parse(&a_text).unwrap();
        assert!(compare(&a, &parse(&b_text).unwrap(), None, 200, 9).is_ok());
        let legacy = b_text.replace("int8-single-8-8-9", "int8-legacy-11-11-11");
        assert!(
            compare(&a, &parse(&legacy).unwrap(), None, 200, 9)
                .unwrap_err()
                .contains("settings")
        );
        let guarded_a = a_text.replace("int8-single-8-8-9", "int8-single-8-8-9-rg5");
        let guarded_b = b_text.replace("int8-single-8-8-9", "int8-single-8-8-9-rg5");
        let guarded_a = parse(&guarded_a).unwrap();
        let guarded_b = parse(&guarded_b).unwrap();
        assert!(compare(&guarded_a, &guarded_b, None, 200, 9).is_ok());
        assert!(
            compare(&a, &guarded_b, None, 200, 9)
                .unwrap_err()
                .contains("settings")
        );
        let guarded_legacy = legacy.replace("int8-legacy-11-11-11", "int8-legacy-11-11-11-rg5");
        assert!(parse(&guarded_legacy).is_ok());
        for invalid in [
            "int8-single",
            "int8-other-8-8-9",
            "int8-single-08-8-9",
            "int8-single-8-8-7",
            "int8-single-8-8-9-extra",
            "int8-single-8-8-9-",
            "int8-single-8-8-9-rg05",
            "int8-single-8-8-9-rg4",
            "int8-single-8-8-9-RG5",
            "int8-single-8-8-9-rg5-rg5",
            "int8-single-8-8-9-rg5-",
            "cuda-rg5",
            "oracle",
        ] {
            let invalid_text = b_text.replace("int8-single-8-8-9", invalid);
            assert!(
                parse(&invalid_text)
                    .unwrap_err()
                    .contains("unsupported heldout backend label"),
                "{invalid}"
            );
        }
    }

    #[test]
    fn transitions_list_lost_gained_and_unchanged_cases_with_ids_and_json() {
        let dir = temp_dir("single");
        let base_path = dir.join("parent.tsv");
        let cand_path = dir.join("cand.tsv");
        let out_tsv = dir.join("transitions.tsv");

        // Parent passes tool case 2 and answer case 3 (word_f1=0.75); fails cases 0, 1.
        // Candidate gains case 0, loses case 2, loses case 3 word_f1 (0.75 -> 0.25), keeps case 1 failed.
        let base_rows = [
            row("a", 0, 10, 'a', "tool", "0\t0\t0\t-"),
            row("a", 1, 11, 'a', "tool", "0\t0\t0\t-"),
            row("a", 2, 12, 'b', "tool", "1\t1\t1\t-"),
            row("a", 3, 13, 'b', "answer", "1\t-\t-\t0.75"),
        ];
        let cand_rows = [
            row("b", 0, 10, 'a', "tool", "1\t1\t1\t-"),
            row("b", 1, 11, 'a', "tool", "0\t0\t0\t-"),
            row("b", 2, 12, 'b', "tool", "0\t0\t0\t-"),
            row("b", 3, 13, 'b', "answer", "1\t-\t-\t0.25"),
        ];
        std::fs::write(&base_path, file(&base_rows)).unwrap();
        std::fs::write(&cand_path, file(&cand_rows)).unwrap();

        let text = run(&[
            "heldout-compare".into(),
            "--baseline".into(),
            base_path.to_string_lossy().into_owned(),
            "--candidate".into(),
            cand_path.to_string_lossy().into_owned(),
            "--resamples".into(),
            "200".into(),
            "--transitions".into(),
            "--transitions-out".into(),
            out_tsv.to_string_lossy().into_owned(),
        ])
        .unwrap();

        // Totals match (1/3 -> 1/3 on tool good_form), yet case 2 was lost and case 0 was gained!
        assert!(text.contains("tool\tgood_form\t3\t1\t1\t1\t0\t1"), "{text}");
        assert!(text.contains("answer\tword_f1\t1\t1\t0\t0\t0\t0"), "{text}");
        assert!(text.contains("case_transitions\n"), "{text}");
        let case2_sha = format!("{:064x}", 12);
        let fam_b_sha = "b".repeat(64);
        assert!(
            text.contains(&format!(
                "2\ttool\tgood_form\tlost\t1.000000\t0.000000\t-1.000000\t{case2_sha}\t{fam_b_sha}"
            )),
            "{text}"
        );
        let case3_sha = format!("{:064x}", 13);
        assert!(
            text.contains(&format!(
                "3\tanswer\tword_f1\tlost\t0.750000\t0.250000\t-0.500000\t{case3_sha}\t{fam_b_sha}"
            )),
            "{text}"
        );
        assert!(text.contains("0\ttool\tgood_form\tgained\t"), "{text}");
        assert!(
            text.contains("1\ttool\tgood_form\tunchanged_fail\t"),
            "{text}"
        );
        assert!(
            text.contains("3\tanswer\tgood_form\tunchanged_pass\t"),
            "{text}"
        );

        // Pure TSV written to --transitions-out; attempting overwrite fails closed.
        let saved = std::fs::read_to_string(&out_tsv).unwrap();
        assert!(saved.starts_with("index\tstratum\tmetric\ttransition\t"));
        assert!(saved.contains(&case2_sha));
        assert!(
            run(&[
                "heldout-compare".into(),
                "--baseline".into(),
                base_path.to_string_lossy().into_owned(),
                "--candidate".into(),
                cand_path.to_string_lossy().into_owned(),
                "--resamples".into(),
                "200".into(),
                "--transitions-out".into(),
                out_tsv.to_string_lossy().into_owned(),
            ])
            .unwrap_err()
            .contains("never overwritten")
        );

        // --lost-only filters out gained and unchanged rows.
        let lost_only = run(&[
            "heldout-compare".into(),
            "--baseline".into(),
            base_path.to_string_lossy().into_owned(),
            "--candidate".into(),
            cand_path.to_string_lossy().into_owned(),
            "--resamples".into(),
            "200".into(),
            "--lost-only".into(),
        ])
        .unwrap();
        let trans_section = lost_only.split("\ncase_transitions\n").nth(1).unwrap();
        assert!(trans_section.contains("\tlost\t"), "{trans_section}");
        assert!(!trans_section.contains("\tgained\t"), "{trans_section}");
        assert!(!trans_section.contains("\tunchanged_"), "{trans_section}");

        // --json is deterministic and machine-readable.
        let json_a = run(&[
            "heldout-compare".into(),
            "--baseline".into(),
            base_path.to_string_lossy().into_owned(),
            "--candidate".into(),
            cand_path.to_string_lossy().into_owned(),
            "--resamples".into(),
            "200".into(),
            "--json".into(),
        ])
        .unwrap();
        let json_b = run(&[
            "heldout-compare".into(),
            "--baseline".into(),
            base_path.to_string_lossy().into_owned(),
            "--candidate".into(),
            cand_path.to_string_lossy().into_owned(),
            "--resamples".into(),
            "200".into(),
            "--json".into(),
        ])
        .unwrap();
        assert_eq!(json_a, json_b);
        let parsed: Value = serde_json::from_str(&json_a).unwrap();
        assert_eq!(parsed["schema_version"], JSON_SCHEMA);
        let items = parsed["case_transitions"].as_array().unwrap();
        assert_eq!(items.len(), 11); // 3 tool cases * 3 metrics + 1 answer case * 2 metrics
        assert_eq!(items[0]["status"], "lost");
        assert_eq!(items[0]["case_sha256"], case2_sha);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_seed_candidates_separate_consistent_regressions_from_single_seed_flips() {
        let dir = temp_dir("multiseed");
        let base_path = dir.join("parent.tsv");
        let s138_path = dir.join("s138.tsv");
        let s139_path = dir.join("s139.tsv");

        // Parent passes cases 0 and 1 (tool), fails case 2 (tool), passes answer 3 (f1=0.8).
        let base_rows = [
            row("a", 0, 10, 'a', "tool", "1\t1\t1\t-"),
            row("a", 1, 11, 'a', "tool", "1\t1\t1\t-"),
            row("a", 2, 12, 'b', "tool", "0\t0\t0\t-"),
            row("a", 3, 13, 'b', "answer", "1\t-\t-\t0.8"),
        ];
        // Seed 138 loses BOTH case 0 and case 1; gains case 2; keeps answer 3.
        let s138_rows = [
            row("b", 0, 10, 'a', "tool", "0\t0\t0\t-"),
            row("b", 1, 11, 'a', "tool", "0\t0\t0\t-"),
            row("b", 2, 12, 'b', "tool", "1\t1\t1\t-"),
            row("b", 3, 13, 'b', "answer", "1\t-\t-\t0.8"),
        ];
        // Seed 139 loses ONLY case 0 (consistent loss across both seeds!), keeps case 1 (single-seed noise on s138), gains case 2.
        let s139_rows = [
            row("c", 0, 10, 'a', "tool", "0\t0\t0\t-"),
            row("c", 1, 11, 'a', "tool", "1\t1\t1\t-"),
            row("c", 2, 12, 'b', "tool", "1\t1\t1\t-"),
            row("c", 3, 13, 'b', "answer", "1\t-\t-\t0.2"),
        ];
        std::fs::write(&base_path, file(&base_rows)).unwrap();
        std::fs::write(&s138_path, file(&s138_rows)).unwrap();
        std::fs::write(&s139_path, file(&s139_rows)).unwrap();

        let report = run(&[
            "heldout-compare".into(),
            "--baseline".into(),
            base_path.to_string_lossy().into_owned(),
            "--candidates".into(),
            format!("s138={}", s138_path.display()),
            format!("s139={}", s139_path.display()),
            "--resamples".into(),
            "200".into(),
            "--transitions".into(),
        ])
        .unwrap();

        // Cross-seed summary distinguishes all_seeds_lost=1 from some_seeds_lost=1.
        assert!(report.contains("seed_consistency (2 seeds)"), "{report}");
        assert!(
            report.contains("tool\tgood_form\t3\t1\t1\t1\t0\t0"),
            "{report}"
        );
        assert!(
            report.contains("answer\tword_f1\t1\t0\t1\t0\t0\t0"),
            "{report}"
        );
        // Case 0 is all_seeds_lost (2/2), case 1 is some_seeds_lost (1/2) with per-seed breakdown.
        assert!(
            report.contains("0\ttool\tgood_form\tall_seeds_lost\t2/2\t0/2\t1.000000\ts138=lost(0.000000),s139=lost(0.000000)"),
            "{report}"
        );
        assert!(
            report.contains("1\ttool\tgood_form\tsome_seeds_lost\t1/2\t0/2\t1.000000\ts138=lost(0.000000),s139=unchanged_pass(1.000000)"),
            "{report}"
        );
        assert!(
            report.contains("2\ttool\tgood_form\tall_seeds_gained\t0/2\t2/2\t0.000000\ts138=gained(1.000000),s139=gained(1.000000)"),
            "{report}"
        );

        // JSON preserves exact per-seed and consistency structure.
        let json_out = run(&[
            "heldout-compare".into(),
            "--baseline".into(),
            base_path.to_string_lossy().into_owned(),
            "--candidates".into(),
            format!("s138={}", s138_path.display()),
            format!("s139={}", s139_path.display()),
            "--resamples".into(),
            "200".into(),
            "--json".into(),
        ])
        .unwrap();
        let parsed: Value = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed["settings"]["multi_seed"], true);
        assert_eq!(parsed["candidates"].as_array().unwrap().len(), 2);
        let first = &parsed["case_transitions"][0];
        assert_eq!(first["status"], "all_seeds_lost");
        assert_eq!(first["lost_seeds"], 2);
        assert_eq!(first["by_seed"][0]["seed"], "s138");
        assert_eq!(first["by_seed"][1]["seed"], "s139");

        // Duplicate seed labels are rejected.
        assert!(
            run(&[
                "heldout-compare".into(),
                "--baseline".into(),
                base_path.to_string_lossy().into_owned(),
                "--candidates".into(),
                format!("dup={}", s138_path.display()),
                format!("dup={}", s139_path.display()),
            ])
            .unwrap_err()
            .contains("duplicate candidate seed label")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
