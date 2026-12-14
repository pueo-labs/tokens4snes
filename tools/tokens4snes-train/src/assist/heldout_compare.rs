//! Paired family bootstrap for the versioned, model-free heldout receipt.

use super::assistant_cases::{HEADER, Kind, VERSION};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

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
fn compare_pairs(
    baseline: &Receipt<'_>,
    candidate: &Receipt<'_>,
    expected: Option<usize>,
    resamples: usize,
    seed: u64,
    decoders: bool,
) -> Result<String, String> {
    let mut settings = candidate.settings;
    if decoders {
        if baseline.model != candidate.model || baseline.settings.backend == settings.backend {
            return Err(
                "--compare-decoders needs one model digest and two different decoder labels".into(),
            );
        }
        settings.backend = baseline.settings.backend;
    }
    if baseline.settings != settings {
        return Err("heldout corpus, tokenizer, decoder settings or case population differ".into());
    }
    let expected = expected.unwrap_or(baseline.settings.total);
    complete(baseline, expected, "baseline")?;
    complete(candidate, expected, "candidate")?;
    let pairs: Vec<_> = baseline
        .cases
        .values()
        .zip(candidate.cases.values())
        .collect();
    for (index, (a, b)) in pairs.iter().enumerate() {
        if a.identity != b.identity {
            return Err(format!(
                "heldout case, family or stratum differs at index {index}"
            ));
        }
        if !decoders && baseline.model == candidate.model && a.scores != b.scores {
            return Err(format!("same-model receipts disagree at index {index}"));
        }
    }
    let mut out = format!(
        "heldout comparison, {expected}/{} cases, {resamples} paired family bootstrap draws, seed {seed}\n\
         baseline {} candidate {} export {} tokenizer {}\n\
         baseline backend {} candidate backend {} tokens {} positions {} effective {}\n\
         delta = candidate minus baseline; 95% percentile interval over observed families within each stratum\n\
         lexical tool metrics match line prefixes; good_form is reported separately\n",
        baseline.settings.total,
        baseline.model,
        candidate.model,
        baseline.settings.conversations,
        baseline.settings.tokenizer,
        baseline.settings.backend,
        candidate.settings.backend,
        baseline.settings.tokens,
        baseline.settings.positions,
        baseline.settings.effective_positions,
    );
    out.push_str("stratum\tmetric\tcases\tfamilies\tbaseline\tcandidate\tdelta\tlow_95\thigh_95\n");
    for kind in Kind::ALL {
        let mut families = BTreeMap::<_, Family>::new();
        let (mut sum_a, mut sum_b) = ([0.0; 3], [0.0; 3]);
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
            }
        }
        let families: Vec<_> = families.into_values().collect();
        let ranges = intervals(&families, resamples, seed);
        for (i, metric) in kind.metrics().iter().enumerate() {
            write!(
                out,
                "{}\t{metric}\t{count}\t{}",
                kind.name(),
                families.len()
            )
            .unwrap();
            if count == 0 {
                out.push_str("\t-\t-\t-\t-\t-\n");
                continue;
            }
            let a = sum_a[i] / count as f64;
            let b = sum_b[i] / count as f64;
            write!(out, "\t{a:.6}\t{b:.6}\t{:.6}", b - a).unwrap();
            if let Some((lo, hi)) = ranges[i] {
                writeln!(out, "\t{lo:.6}\t{hi:.6}").unwrap();
            } else {
                out.push_str("\t-\t-\n");
            }
        }
    }
    Ok(out)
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
        ],
        &["--compare-decoders"],
        None,
    )?;
    let file = |name: &str| -> Result<String, String> {
        let path = crate::flag(args, name)
            .filter(|value| !value.starts_with("--"))
            .ok_or_else(|| format!("{name} <case.tsv> is required"))?;
        std::fs::read_to_string(&path).map_err(|e| format!("read {path}: {e}"))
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
    let baseline = file("--baseline")?;
    let candidate = file("--candidate")?;
    let baseline = parse(&baseline).map_err(|e| format!("baseline: {e}"))?;
    let candidate = parse(&candidate).map_err(|e| format!("candidate: {e}"))?;
    if args.iter().any(|a| a == "--compare-decoders") {
        compare_pairs(
            &baseline,
            &candidate,
            expected,
            resamples as usize,
            seed,
            true,
        )
    } else {
        compare(&baseline, &candidate, expected, resamples as usize, seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
