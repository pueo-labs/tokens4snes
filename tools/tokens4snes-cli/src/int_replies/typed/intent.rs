//! Offline routing study. The intent classifier, argument binder and existing rules
//! all see the raw request. Only scoring sees reference calls or initial RNG state.
mod augment;
mod bind;
mod data;
mod model;
mod native;

use super::{Call, observed, rules};
use crate::assistant_cases::{
    norm_turn,
    typed::{Case, parse, recover},
};
use crate::sfc::{read_capped, sha256_hex};
use model::Model;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::path::Path;

const NAMES: [&str; 4] = ["none", "multiply", "convert", "dice"];
const POLICIES: [&str; 5] = [
    "rules",
    "binding alone",
    "learned + binding",
    "rules then binding",
    "rules then learned",
];

fn label(call: Option<Call>) -> usize {
    match call {
        None => 0,
        Some(Call::Multiply { .. }) => 1,
        Some(Call::Convert { .. }) => 2,
        Some(Call::Dice { .. }) => 3,
    }
}

// Swapping factors or changing dice RNG must not create a new held-out operation.
fn family(call: Call) -> (u8, u16, u16) {
    match call {
        Call::Multiply { a, b } => (1, a.min(b), a.max(b)),
        Call::Convert { metres } => (2, metres, 0),
        Call::Dice { count, sides } => (3, count, sides),
    }
}

fn disjoint(train: &[(String, u8)], cases: &[Case<'_>]) -> Result<(), String> {
    let mut texts = HashSet::new();
    let mut calls = HashSet::new();
    for (request, kind) in train {
        texts.insert(norm_turn(request));
        if *kind != 0 {
            calls.insert(family(recover(request)?));
        }
    }
    for case in cases {
        if case.request.len() > 256 {
            return Err(format!("case {} exceeds 256 request bytes", case.id));
        }
        if texts.contains(&norm_turn(case.request))
            || case.call.is_some_and(|c| calls.contains(&family(c)))
        {
            return Err(format!(
                "development case {} overlaps a training request or operation",
                case.id
            ));
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Choice {
    scores: [i32; 4],
    intent: usize,
    calls: [Option<Call>; POLICIES.len()],
}

fn propose(request: &str, scores: [i32; 4]) -> Choice {
    let intent = usize::from(native::predict(scores));
    let rules = rules::route(request);
    let bound = [
        None,
        bind::bind(request, 1),
        bind::bind(request, 2),
        bind::bind(request, 3),
    ];
    // A single compatible binding is an independent, model-free control.
    let mut legal = bound.iter().flatten();
    let first = legal.next().copied();
    let unique = if legal.next().is_none() { first } else { None };
    let learned = bound[intent];
    Choice {
        scores,
        intent,
        calls: [rules, unique, learned, rules.or(unique), rules.or(learned)],
    }
}

fn describe(choice: &Choice) -> String {
    let calls = choice
        .calls
        .map(|c| c.map(|x| x.to_string()).unwrap_or_else(|| "-".into()));
    format!(
        "scores {:?} intent {} proposals {}",
        choice.scores,
        NAMES[choice.intent],
        calls.join(" | ")
    )
}

#[derive(Default)]
struct Metric {
    exact: usize,
    wrong: usize,
    false_calls: usize,
    added: usize,
}

impl Metric {
    fn record(&mut self, proposal: Option<Call>, case: &Case<'_>, uncovered: bool) {
        if let Some(call) = proposal {
            if case.call.is_none() {
                self.false_calls += 1;
            } else if case.call == proposal && observed(proposal, case.start) == case.expected {
                self.exact += 1;
                self.added += usize::from(uncovered);
            } else {
                self.wrong += 1;
            }
            debug_assert!(call.validate().is_ok());
        }
    }
}

fn check(
    model: &Model,
    train: &[(String, u8)],
    original: usize,
    raw: &str,
    show: bool,
) -> Result<String, String> {
    let cases = parse(raw)?;
    if cases.is_empty() {
        return Err("empty intent evaluation".into());
    }
    disjoint(&train[..original], &cases)?;
    let extras = train[original..]
        .iter()
        .map(|(s, _)| norm_turn(s))
        .collect::<HashSet<_>>();
    if let Some(case) = cases
        .iter()
        .find(|c| extras.contains(&norm_turn(c.request)))
    {
        return Err(format!(
            "development case {} overlaps a generated training request",
            case.id
        ));
    }
    let mut seen = BTreeMap::new();
    for (text, class) in train {
        seen.entry(model.hits(text)?).or_insert([0usize; 4])[usize::from(*class)] += 1;
    }
    let mut conflicts = 0;
    let mut floor = 0;
    for counts in seen.values() {
        let errors = counts.iter().sum::<usize>() - counts.iter().max().unwrap();
        conflicts += usize::from(errors > 0);
        floor += errors;
    }
    let mut repeated = [0usize; 4];
    let mut out = String::new();
    let mut confusion = [[0usize; 4]; 4];
    let mut metrics: [Metric; POLICIES.len()] = std::array::from_fn(|_| Metric::default());
    let mut literal = Metric::default();
    let mut supported = 0;
    let mut uncovered = 0;
    let mut families = HashSet::new();
    if show {
        writeln!(out, "policies {}", POLICIES.join(" | ")).unwrap();
    }
    for case in &cases {
        let choice = propose(case.request, model.scores(case.request)?);
        let same_features = seen.contains_key(&model.hits(case.request)?);
        let copy = super::slots::literal_proposals(case.request)[choice.intent];
        if show {
            writeln!(
                out,
                "case {} {} seen_features {same_features} {} literal {copy:?}",
                case.id,
                case.family,
                describe(&choice)
            )
            .unwrap();
        }
        let truth = label(case.call);
        repeated[truth] += usize::from(same_features);
        confusion[truth][choice.intent] += 1;
        families.insert(case.family);
        supported += usize::from(truth != 0);
        let missed = case.call.is_some() && choice.calls[0].is_none();
        uncovered += usize::from(missed);
        literal.record(copy, case, missed);
        for (m, call) in metrics.iter_mut().zip(choice.calls) {
            m.record(call, case, missed);
        }
    }
    let negatives = cases.len() - supported;
    writeln!(
        out,
        "input {} rows {} families {} supported {supported} controls {negatives}",
        sha256_hex(raw.as_bytes()),
        cases.len(),
        families.len()
    )
    .unwrap();
    writeln!(
        out,
        "intent confusion: actual rows, predicted columns none multiply convert dice"
    )
    .unwrap();
    for (i, row) in confusion.iter().enumerate() {
        writeln!(out, "{} {row:?}", NAMES[i]).unwrap();
    }
    writeln!(
        out,
        "identical training feature sets by actual class {repeated:?}"
    )
    .unwrap();
    writeln!(
        out,
        "training feature sets {} conflicting {conflicts} unavoidable training errors {floor}/{}",
        seen.len(),
        train.len()
    )
    .unwrap();
    for (name, m) in POLICIES
        .into_iter()
        .zip(metrics)
        .chain([("offline literal copy", literal)])
    {
        writeln!(out,"{name}: exact {}/{supported} wrong {}/{supported} abstain {}/{supported} false {}/{negatives} exact on rules abstentions {}/{uncovered}",m.exact,m.wrong,supported-m.exact-m.wrong,m.false_calls,m.added).unwrap();
    }
    Ok(out)
}

fn options(args: &[String]) -> Result<BTreeMap<&str, &str>, String> {
    let required: &[&str] = match args.get(1).map(String::as_str) {
        Some("fit") => &["--corpus", "--seed", "--out"],
        Some("check") => &[
            "--corpus",
            "--seed",
            "--model",
            "--model-sha256",
            "--probes",
        ],
        Some("ask") => &["--model", "--model-sha256", "--request"],
        _ => return Err("tool-intent expects fit, check or ask".into()),
    };
    let mut result = BTreeMap::new();
    let mut iter = args[2..].iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        let value = if flag == "--json"
            || (flag == "--show" && args[1] == "check")
            || (matches!(flag, "--ranged" | "--varied") && args[1] != "ask")
        {
            ""
        } else if required.contains(&flag)
            || flag == "--repo-root"
            || (flag == "--core" && args[1] == "check")
        {
            iter.next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or_else(|| format!("missing {flag} value"))?
        } else {
            return Err(format!("unexpected intent option {flag}"));
        };
        if result.insert(flag, value).is_some() {
            return Err(format!("duplicate {flag}"));
        }
    }
    for key in required {
        if !result.contains_key(key) {
            return Err(format!("missing {key}"));
        }
    }
    Ok(result)
}

const HEADER: usize = 64 + 8 + 1 + 32;
fn artifact(
    model: &Model,
    manifest: &str,
    seed: u64,
    varied: bool,
    train: &[(String, u8)],
) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut bytes = manifest.as_bytes().to_vec();
    bytes.extend_from_slice(&seed.to_le_bytes());
    bytes.push(u8::from(varied));
    let mut identity = Sha256::new();
    for (request, class) in train {
        identity.update((request.len() as u16).to_le_bytes());
        identity.update(request.as_bytes());
        identity.update([*class]);
    }
    bytes.extend_from_slice(&identity.finalize());
    bytes.extend_from_slice(&model.packed());
    bytes
}

fn load(path: &Path, digest: &str) -> Result<Model, String> {
    let bytes = read_capped(path, 32 * 1024)?;
    if !sha256_hex(&bytes).eq_ignore_ascii_case(digest) {
        return Err("intent model digest mismatch".into());
    }
    if bytes.len() < HEADER || !bytes[..64].iter().all(u8::is_ascii_hexdigit) || bytes[72] > 1 {
        return Err("invalid intent manifest digest or seed header".into());
    }
    Model::unpack(&bytes[HEADER..])
}

fn publish(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    // Link a fully synced file in the destination directory, never replace a model.
    let parent = path.parent().ok_or("missing output directory")?;
    let stage = parent.join(format!(
        ".intent-{}-{}.tmp",
        std::process::id(),
        sha256_hex(bytes)
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stage)
        .map_err(|e| format!("create intent stage: {e}"))?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let published = result.and_then(|_| std::fs::hard_link(&stage, path));
    std::fs::remove_file(stage).map_err(|e| format!("remove intent stage: {e}"))?;
    published.map_err(|e| format!("publish {}: {e}", path.display()))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    command_with_repo(repo, args, |dir| data::training(repo, dir))
}

fn verify_both(
    repo: &Path,
    model: &Model,
    requests: &[&str],
    core: &Path,
) -> Result<String, String> {
    Ok(format!(
        "{}\n{}",
        native::verify(repo, model, requests, core)?,
        native::verify_text(repo, model, requests, core)?
    ))
}

// Exercise both native paths in the existing emulator jobs without external data.
pub(crate) fn synthetic(repo: &Path, core: &Path) -> Result<String, String> {
    let train = [
        ("Do nothing.".to_owned(), 0),
        ("What is 7 times 6?".to_owned(), 1),
        ("Convert 100 m to cm.".to_owned(), 2),
        ("Roll 2d6.".to_owned(), 3),
        ("Roll 11d6.".to_owned(), 0),
    ];
    let mut state = 42u32;
    let punctuation: String = (0..256)
        .map(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            char::from(b"!@#%&*()[];:.,?"[((state >> 16) % 15) as usize])
        })
        .collect();
    let huge = "9".repeat(256);
    let spaced = "1 ".repeat(128);
    let requests = [
        "X",
        "   ",
        "ROLL 2d6.",
        "What is 7 times 6?",
        "Convert 100 m to cm.",
        "0 01 1 10 11 99 100 101 600 601 65536 0100",
        "No! A_b.C? 1d100",
        &huge,
        &spaced,
        &punctuation,
    ];
    let mut report = String::new();
    for ranged in [false, true] {
        let model = Model::train(&train, 42, ranged)?;
        writeln!(report, "{}", verify_both(repo, &model, &requests, core)?).unwrap();
    }
    let zero = Model::fit(&train[..1], 42)?;
    writeln!(report, "{}", verify_both(repo, &zero, &["tie"], core)?).unwrap();
    writeln!(report, "{}", native::bounds(repo, core)?).unwrap();
    Ok(report)
}

type Training = (String, Vec<(String, u8)>);

fn command_with_repo(
    repo: &Path,
    args: &[String],
    training: impl FnOnce(&Path) -> Result<Training, String>,
) -> Result<String, String> {
    let opts = options(args)?;
    let mut report =
        String::from("tool-intent-v1 offline proposals, host argument binding, no dispatch\n");
    if args[1] == "ask" {
        let model = load(Path::new(opts["--model"]), opts["--model-sha256"])?;
        let request = opts["--request"];
        let choice = propose(request, model.scores(request)?);
        writeln!(
            report,
            "model {} policies {}\n{}",
            opts["--model-sha256"],
            POLICIES.join(" | "),
            describe(&choice)
        )
        .unwrap();
        return Ok(report);
    }
    let seed = opts["--seed"]
        .parse::<u64>()
        .map_err(|_| "invalid intent seed")?;
    let (manifest, train) = training(Path::new(opts["--corpus"]))?;
    let original = train.len();
    let varied = opts.contains_key("--varied");
    let train = if varied {
        augment::expand(&train)?
    } else {
        train
    };
    let model = if opts.contains_key("--ranged") {
        Model::train(&train, seed, true)?
    } else {
        Model::fit(&train, seed)?
    };
    let bytes = artifact(&model, &manifest, seed, varied, &train);
    let digest = sha256_hex(&bytes);
    let mut counts = [0usize; 4];
    for (_, class) in &train {
        counts[usize::from(*class)] += 1
    }
    writeln!(
        report,
        "model {digest} bytes {} train manifest {manifest} seed {seed} classes {counts:?} ranged {} varied {varied}",
        bytes.len(),model.ranged()
    )
    .unwrap();
    if args[1] == "fit" {
        if artifact(
            &Model::unpack(&bytes[HEADER..])?,
            &manifest,
            seed,
            varied,
            &train,
        ) != bytes
        {
            return Err("model did not round trip".into());
        }
        publish(Path::new(opts["--out"]), &bytes)?;
    } else {
        // Recompute independently before opening probes, so a supplied corpus
        // cannot conceal overlap by changing the split used in the audit.
        let saved = load(Path::new(opts["--model"]), opts["--model-sha256"])?;
        if !digest.eq_ignore_ascii_case(opts["--model-sha256"]) || saved.packed() != model.packed()
        {
            return Err("refit differs from the supplied model".into());
        }
        let raw = read_capped(Path::new(opts["--probes"]), 4 << 20)?;
        let raw = std::str::from_utf8(&raw).map_err(|_| "invalid UTF-8 probes")?;
        report.push_str(&check(
            &saved,
            &train,
            original,
            raw,
            opts.contains_key("--show"),
        )?);
        if let Some(core) = opts.get("--core") {
            let requests = parse(raw)?
                .into_iter()
                .map(|case| case.request)
                .collect::<Vec<_>>();
            writeln!(
                report,
                "{}",
                verify_both(repo, &saved, &requests, Path::new(core))?
            )
            .unwrap();
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn command(
        args: &[String],
        training: impl FnOnce(&Path) -> Result<Training, String>,
    ) -> Result<String, String> {
        command_with_repo(Path::new("."), args, training)
    }

    fn train() -> Training {
        (
            sha256_hex(b"manifest"),
            vec![
                ("What is 3 times 4?".into(), 1),
                ("Convert 5 m to cm.".into(), 2),
                ("Roll 1d6.".into(), 3),
                ("Roll 11d6.".into(), 0),
                ("Do not compute this.".into(), 0),
            ],
        )
    }

    fn args(flags: &[&str]) -> Vec<String> {
        std::iter::once("tool-intent")
            .chain(flags.iter().copied())
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn flags_are_strict_and_do_not_read_files_on_error() {
        for flags in [
            &[][..],
            &["unknown"],
            &["fit", "--out", "a", "--corpus", "b"],
            &["fit", "--seed", "1", "--seed", "2"],
            &["ask", "--model", "--request"],
            &["fit", "--show"],
            &["check", "--json", "--json"],
            &["fit", "--out", "file", "--corpus", "dir", "--seed", "-1"],
        ] {
            assert!(command(&args(flags), |_| panic!()).is_err());
        }
    }

    #[test]
    fn model_abstention_and_rule_fallback_are_separate() {
        let request = "What is 3 times 5?";
        let expected = Some(Call::Multiply { a: 3, b: 5 });
        for scores in [[9, 8, 1, 0], [2, 4, 4, 0], [1, 0, 2, 4]] {
            let p = propose(request, scores);
            assert_eq!(p.calls, [expected, expected, None, expected, expected]);
        }
        assert_eq!(propose(request, [0, 2, 2, 1]).intent, 0);
        assert_eq!(propose(request, [1, 2, 0, 0]).calls, [expected; 5]);
        assert_eq!(
            propose("Do not multiply 3 by 5.", [0, 9, 0, 0]).calls,
            [None; 5]
        );
        let extended = propose("3x5", [0, 9, 0, 0]);
        assert_eq!(
            extended.calls,
            [None, expected, expected, expected, expected]
        );
    }

    #[test]
    fn operation_holdout_blocks_swaps_but_counts_feature_repeats() {
        let (_, t) = train();
        let m = Model::fit(&t, 17).unwrap();
        for bad in [
            "x\tf\tRoll 1d6!\t-\t1\t-\t1",
            "x\tf\tMultiply 4 by 3.\tmultiply(a=4, b=3)\t1\t12\t1",
            "x\tf\tFive metres in cm?\tconvert(metres=5)\t1\t500\t1",
            "x\tf\tOne die.\tdice(count=1, sides=6)\t1\t6\t46080",
            "x\tf\t3x5\tmultiply(a=3, b=5)\t1\t16\t1",
            "",
        ] {
            assert!(check(&m, &t, t.len(), bad, false).is_err(), "{bad}")
        }
        let long = format!("long\tf\t{}\t-\t1\t-\t1", "a".repeat(257));
        assert!(
            check(&m, &t, t.len(), &long, false)
                .unwrap_err()
                .contains("long")
        );
        let valid = concat!(
            "a\tf\tWhat is 7 times 8?\tmultiply(a=7, b=8)\t1\t56\t1\n",
            "b\tg\tPass.\t-\t1\t-\t1\n",
        );
        let report = check(&m, &t, t.len(), valid, true).unwrap();
        assert!(report.contains("identical training feature sets by actual class [0, 1, 0, 0]"));
        assert!(report.contains("conflicting 1 unavoidable training errors 1/5"));
        assert!(report.contains("rules: exact 1/1 wrong 0/1 abstain 0/1 false 0/1"));
        assert!(report.contains("case a f seen_features true"));
        let expanded = augment::expand(&t).unwrap();
        let overlap = format!("y\tg\t{}\t-\t1\t-\t1", expanded[t.len()].0);
        assert!(
            check(&m, &expanded, t.len(), &overlap, false)
                .unwrap_err()
                .contains("generated training")
        );
        assert!(
            !check(&m, &t, t.len(), valid, false)
                .unwrap()
                .contains("case a f")
        );
    }

    #[test]
    fn equal_product_cannot_hide_operand_swap_and_false_calls_count() {
        let raw = "a\tf\t3x5\tmultiply(a=3, b=5)\t1\t15\t1\nb\tg\tPass\t-\t1\t-\t1";
        let cases = parse(raw).unwrap();
        let mut score = Metric::default();
        let call = Some(Call::Multiply { a: 5, b: 3 });
        for case in &cases {
            score.record(call, case, true)
        }
        assert_eq!((score.wrong, score.false_calls, score.exact), (1, 1, 0));
        score.record(cases[0].call, &cases[0], true);
        assert_eq!((score.added, score.exact), (1, 1));
    }

    #[test]
    fn fit_ask_and_refit_bind_the_corpus_and_reject_replacement() {
        let root = std::env::temp_dir().join(format!(
            "t4s-intent-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let model = root.join("model.t4i");
        let path = model.to_str().unwrap();
        let fit = args(&["fit", "--corpus", "corpus", "--out", path, "--seed", "17"]);
        let report = command(&fit, |_| Ok(train())).unwrap();
        let saved = fs::read(&model).unwrap();
        let sha = sha256_hex(&saved);
        assert!(report.contains(&sha));
        assert!(command(&fit, |_| Ok(train())).is_err());
        assert_eq!(saved, fs::read(&model).unwrap());
        assert!(load(&model, "wrong").is_err());
        let ask = args(&[
            "ask",
            "--model",
            path,
            "--model-sha256",
            &sha,
            "--request",
            "3x5",
        ]);
        assert!(run(&root, &ask).unwrap().contains("proposals"));
        let probes = root.join("probes.tsv");
        fs::write(&probes, "x\tf\t3x5\tmultiply(a=3, b=5)\t1\t15\t1").unwrap();
        let check = args(&[
            "check",
            "--corpus",
            "corpus",
            "--seed",
            "17",
            "--model",
            path,
            "--model-sha256",
            &sha,
            "--probes",
            probes.to_str().unwrap(),
            "--show",
        ]);
        assert!(
            command(&check, |_| Ok(train()))
                .unwrap()
                .contains("binding alone: exact 1/1")
        );
        assert!(
            command(&check, |_| Ok((sha256_hex(b"changed"), train().1)))
                .unwrap_err()
                .contains("refit differs")
        );
        let mut alternate = check.clone();
        alternate.extend(["--ranged".to_owned(), "--varied".to_owned()]);
        assert!(
            command(&alternate, |_| Ok(train()))
                .unwrap_err()
                .contains("refit differs")
        );
        fs::remove_file(&model).unwrap();
        let mut second = fit;
        second.extend(["--ranged".to_owned(), "--varied".to_owned()]);
        let report = command(&second, |_| Ok(train())).unwrap();
        assert!(report.contains("ranged true varied true"));
        let index = alternate
            .iter()
            .position(|arg| arg == "--model-sha256")
            .unwrap()
            + 1;
        alternate[index] = sha256_hex(&fs::read(&model).unwrap());
        assert!(
            command(&alternate, |_| Ok(train()))
                .unwrap()
                .contains("binding alone: exact 1/1")
        );
        fs::write(&model, b"short").unwrap();
        assert!(load(&model, &sha256_hex(b"short")).is_err());
        fs::remove_file(model).unwrap();
        fs::remove_file(probes).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
