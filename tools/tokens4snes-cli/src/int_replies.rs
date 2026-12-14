//! Incremental int8 assistant generation for checked tok512 students.
//! Default scoring and stopping are shared with the float trainer. The
//! optional typed probe executes pure host references without game effects.

pub(crate) mod cart;
pub(crate) mod quick_study;
mod decode;
mod typed;
pub(crate) use typed::{intent, rules, slots};

use crate::assistant_cases::{self as cases, CaseProvenance, Kind};
use crate::assistant_decode::Reply;
use crate::int_eval::{Inputs, load_inputs};
use crate::ref_model::candidate::{Candidate, Rounding};
use crate::sfc::{EXPECTED_TOK_SHA256, read_capped, sha256_hex};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::path::Path;

#[derive(Debug)]
struct Options {
    heldout: bool,
    typed: bool,
    show: bool,
    tsv: bool,
    offset: usize,
    limit: usize,
    tokens: usize,
    positions: usize,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let heldout = match args.first().map(String::as_str) {
            Some("heldout-int") => true,
            Some("probe-int") => false,
            _ => return Err("expected probe-int or heldout-int".into()),
        };
        let mut seen = HashSet::new();
        let mut it = args.iter().skip(1);
        while let Some(flag) = it.next() {
            if !seen.insert(flag.as_str()) {
                return Err(format!("duplicate {flag}"));
            }
            match flag.as_str() {
                "--show" | "--json" | "--residual-guard" => continue,
                "--case-tsv" if heldout => continue,
                "--conversations" if heldout => {}
                "--probes" if !heldout => {}
                "--typed-tools" if !heldout => continue,
                "--model" | "--model-sha256" | "--tokenizer" | "--repo-root" | "--offset"
                | "--limit" | "--tokens" | "--positions" | "--rounding" | "--fraction-bits" => {}
                _ => return Err(format!("unknown {} option {flag}", args[0])),
            }
            it.next()
                .filter(|v| !v.starts_with("--") && !v.is_empty())
                .ok_or_else(|| format!("missing value for {flag}"))?;
        }
        let show = seen.contains("--show");
        let typed = seen.contains("--typed-tools");
        if typed && !seen.contains("--probes") {
            return Err("--typed-tools requires --probes FILE".into());
        }
        let tsv = seen.contains("--case-tsv");
        if tsv && (show || seen.contains("--json")) {
            return Err("--case-tsv cannot be combined with --show or --json".into());
        }
        if heldout && !seen.contains("--conversations") {
            return Err("heldout-int requires --conversations FILE".into());
        }
        let number = |key: &str, default: usize, min, max| -> Result<usize, String> {
            crate::flag_value(args, key).map_or(Ok(default), |s| {
                s.parse()
                    .ok()
                    .filter(|v| (min..=max).contains(v))
                    .ok_or_else(|| format!("{key} expects {min} through {max}"))
            })
        };
        Ok(Self {
            heldout,
            typed,
            show,
            tsv,
            offset: number("--offset", 0, 0, usize::MAX)?,
            limit: number(
                "--limit",
                if heldout { 600 } else { usize::MAX },
                1,
                usize::MAX,
            )?,
            tokens: number("--tokens", 120, 1, 256)?,
            positions: number("--positions", 256, 1, 256)?,
        })
    }
}

fn trace(out: &mut String, index: usize, kind: &str, reply: &Reply) {
    writeln!(
        out,
        "case {index} {kind} prompt IDs {:?} decisions {:?} stop {:?} stopped {} text {:?}",
        reply.prompt_ids, reply.token_ids, reply.reason, reply.stopped, reply.text
    )
    .unwrap();
}

fn probe(
    out: &mut String,
    raw: &str,
    opts: &Options,
    mut generate: impl FnMut(&str) -> Result<Reply, String>,
) -> Result<(), String> {
    let rows = cases::parse_probes(raw)?;
    let end = rows.len().min(opts.offset.saturating_add(opts.limit));
    if opts.offset >= end {
        return Err("empty probe range".into());
    }
    let mut tally = BTreeMap::new();
    let mut forms = 0;
    let mut passes = 0;
    for (idx, (kind, prompt, want)) in rows.iter().enumerate().take(end).skip(opts.offset) {
        let reply = generate(prompt)?;
        let form = cases::good_form(&reply.text, reply.stopped);
        let hit = want.is_empty() || want.iter().any(|w| cases::says(&reply.text, w));
        let row = tally.entry(kind).or_insert((0usize, 0usize));
        row.0 += usize::from(form && hit);
        row.1 += 1;
        passes += usize::from(form && hit);
        forms += usize::from(form);
        if opts.show {
            trace(out, idx, kind, &reply);
            writeln!(out, "form {form} lexical_hit {hit}").unwrap();
        }
    }
    let n = end - opts.offset;
    write!(
        out,
        "probe rows {}..{end} of {}, form {forms}/{n}, pass {passes}/{n}",
        opts.offset,
        rows.len()
    )
    .unwrap();
    for (kind, (ok, total)) in tally {
        write!(out, ", {kind} {ok}/{total}").unwrap();
    }
    Ok(())
}

#[derive(Default)]
struct Totals {
    n: usize,
    forms: usize,
    calls: usize,
    right: usize,
    f1: f64,
}

fn heldout(
    out: &mut String,
    raw: &str,
    opts: &Options,
    mut meta: CaseProvenance<'_>,
    mut generate: impl FnMut(&str) -> Result<Reply, String>,
) -> Result<(), String> {
    let (cases, total) = cases::heldout_cases(raw, opts.offset, opts.limit);
    if cases.is_empty() {
        return Err("empty held-out case range".into());
    }
    meta.total = total;
    let mut tally = BTreeMap::new();
    if opts.tsv {
        writeln!(out, "{}", cases::HEADER).unwrap();
    } else {
        writeln!(
            out,
            "held-out cases {}..{} of {total}. Tool metrics count lexical prefixes only.",
            opts.offset,
            opts.offset + cases.len()
        )
        .unwrap();
    }
    for case in cases {
        let reply = generate(&case.prompt)?;
        let scores = cases::score_case(&case, &reply.text, reply.stopped);
        if opts.tsv {
            cases::write_case_tsv(out, &meta, &case, scores);
            continue;
        }
        let name = case.kind.name();
        if opts.show {
            trace(out, case.index, name, &reply)
        }
        let row = tally.entry(name).or_insert_with(Totals::default);
        row.n += 1;
        row.forms += usize::from(scores.good_form);
        if let Some((called, right)) = scores.tool {
            row.calls += usize::from(called);
            row.right += usize::from(right);
        }
        row.f1 += scores.word_f1.unwrap_or(0.);
    }
    if !opts.tsv {
        for kind in Kind::ALL {
            let name = kind.name();
            let Some(t) = tally.get(name) else {
                writeln!(out, "{name} n=0").unwrap();
                continue;
            };
            write!(out, "{name} n={} form {}/{}", t.n, t.forms, t.n).unwrap();
            if kind == Kind::Tool {
                writeln!(out, " called {}/{} right {}/{}", t.calls, t.n, t.right, t.n).unwrap();
            } else {
                writeln!(out, " word F1 {:.6}", t.f1 / t.n as f64).unwrap();
            }
        }
    }
    Ok(())
}

fn evaluate(opts: &Options, inputs: Inputs, raw: &str) -> Result<String, String> {
    let Inputs {
        net,
        tokenizer,
        digest,
        format,
    } = inputs;
    let mut model = Candidate::build(&net, format)?;
    let positions = opts.positions.min(net.context());
    drop(net);
    let rule = match format.rounding {
        Rounding::Legacy => "legacy",
        Rounding::Single => "single",
    };
    let [r, g, a] = format.fractions;
    let suffix = if format.residual_guard { "-rg5" } else { "" };
    let backend = format!("int8-{rule}-{r}-{g}-{a}{suffix}");
    let dataset = sha256_hex(raw.as_bytes());
    let mut out = String::new();
    if !opts.tsv {
        writeln!(out,"Host greedy {backend}, no native parity. Model {digest} input {dataset} tokenizer {EXPECTED_TOK_SHA256} tokens {} positions {} effective {positions}",opts.tokens,opts.positions).unwrap();
    }
    let generate =
        |prompt: &str| decode::greedy(&mut model, &tokenizer, prompt, opts.tokens, positions);
    if opts.heldout {
        let meta = CaseProvenance {
            model_sha: &digest,
            conversations_sha: &dataset,
            tokenizer_sha: EXPECTED_TOK_SHA256,
            backend: &backend,
            tokens: opts.tokens,
            positions: opts.positions,
            effective_positions: positions,
            total: 0,
        };
        heldout(&mut out, raw, opts, meta, generate)?;
    } else if opts.typed {
        typed::probe(&mut out, raw, opts, generate)?;
    } else {
        probe(&mut out, raw, opts, generate)?;
    }
    if !opts.tsv {
        let [residual, norm, other] = model.clamps();
        write!(
            out,
            "\ni16 clamps, residual {residual}, norm {norm}, other {other}"
        )
        .unwrap();
        if format.residual_guard {
            write!(out, "\n{}", model.residual_stats()).unwrap();
        }
    }
    Ok(out.trim_end().to_owned())
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let opts = Options::parse(args)?;
    let inputs = load_inputs(repo, args)?;
    let (path, cap) = if opts.heldout {
        (
            crate::flag_path(args, "--conversations").ok_or("missing export")?,
            256 * 1024 * 1024,
        )
    } else {
        (
            crate::flag_path(args, "--probes")
                .unwrap_or_else(|| repo.join("test/assist/probes.tsv")),
            4 * 1024 * 1024,
        )
    };
    let bytes = read_capped(&path, cap)?;
    let raw = std::str::from_utf8(&bytes).map_err(|_| "assistant input needs UTF-8")?;
    evaluate(&opts, inputs, raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ref_model::{FloatTransformer, Tokenizer, candidate::Format};

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    fn options(line: &str) -> Options {
        Options::parse(&args(line)).unwrap()
    }

    #[test]
    fn typed_controls_use_the_normal_decoder_and_count_truncations() {
        let opts = options("probe-int --probes data --typed-tools --tokens 1");
        let data = "one\tgroup\tHello\t-\t1\t-\t1";
        let report = evaluate(&opts, tiny(), data).unwrap();
        assert!(report.contains(&sha256_hex(data.as_bytes())));
        assert!(report.contains("typed 0 one group invalid-reply"));
        assert!(report.contains("no-call reply form 0/1"));
        assert!(report.contains("i16 clamps"));
    }

    fn tiny() -> Inputs {
        let tmp = crate::scratch::Scratch::new("reply").unwrap();
        let path = tmp.path().join("tiny.bin");
        let mut raw: Vec<_> = [4i32, 2, 1, 2, 1, 512, 32]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        raw.resize(
            28 + 4 * (512 * 4 + 4 + 16 + 8 + 8 + 16 + 4 + 8 + 8 + 8 + 4 + 64),
            0,
        );
        let digest = sha256_hex(&raw);
        std::fs::write(&path, raw).unwrap();
        let mut vocab = vec![vec![b'x']; 512];
        vocab[0] = b"Bot:".to_vec();
        Inputs {
            net: FloatTransformer::load_trainer_candidate(&path, &digest).unwrap(),
            tokenizer: Tokenizer {
                vocab,
                scores: vec![0.; 512],
            },
            digest,
            format: Format {
                rounding: Rounding::Single,
                fractions: [8, 8, 9],
                residual_guard: false,
            },
        }
    }

    #[test]
    fn bad_or_ambiguous_study_commands_are_refused() {
        for command in [
            "probe-int --probes",
            "probe-int --tokens 0",
            "probe-int --offset -1",
            "probe-int --positions 257",
            "probe-int --show --show",
            "probe-int --case-tsv",
            "probe-int --conversations export",
            "probe-int --limit 0",
            "probe-int --token 1",
            "probe-int --residual-guard --residual-guard",
            "probe-int --residual-guard=true",
            "heldout-int --conversations test --residual-guard 1",
            "heldout-int",
            "heldout-int --conversations test --case-tsv --json",
            "heldout-int --conversations test --case-tsv --show",
            "heldout-int --probes file",
        ] {
            assert!(Options::parse(&args(command)).is_err(), "{command}");
        }
        let err = run(Path::new("."), &args("probe-int --model missing")).unwrap_err();
        assert!(err.contains("--model-sha256"));
    }

    #[test]
    fn probe_trace_keeps_exhausted_cases_in_denominator() {
        let raw = "chat\tx\tbot\nchat\ty\t\n";
        let opts = options("probe-int --tokens 2 --show");
        let result = evaluate(&opts, tiny(), raw).unwrap();
        assert!(result.contains("effective 32"));
        assert!(result.contains("decisions [0, 0] stop TokenLimit"));
        assert!(result.contains("pass 0/2, chat 0/2"));
        assert!(result.starts_with("Host greedy int8-single-8-8-9,"));
        assert!(result.lines().last().unwrap().starts_with("i16 clamps,"));
        let opts = options("probe-int --offset 1 --limit 1 --positions 1 --show");
        let result = evaluate(&opts, tiny(), raw).unwrap();
        assert!(result.contains("decisions [] stop PositionLimit"));
        assert!(result.contains("form 0/1"));
        assert!(evaluate(&opts, tiny(), "chat\tx\tbot\n").is_err());
    }

    #[test]
    fn guarded_probe_reports_statistics_after_the_original_summary() {
        let mut input = tiny();
        input.format.residual_guard = true;
        let opts = options("probe-int --residual-guard --tokens 2 --show");
        let result = evaluate(&opts, input, "chat\tx\tbot\n").unwrap();
        assert!(result.starts_with("Host greedy int8-single-8-8-9-rg5,"));
        let mut lines = result.lines();
        assert!(lines.any(|line| line.starts_with("probe rows ")));
        assert!(lines.next().unwrap().starts_with("i16 clamps,"));
        assert!(lines.any(|line| !line.is_empty()));
    }

    #[test]
    fn heldout_case_rows_bind_input_decoder_and_context() {
        let key = (0..2000)
            .map(|n| n.to_string())
            .find(|s| cases::family_bucket(s) == 1)
            .unwrap();
        let raw = format!("<|family:{key}|>\nUser: a\nCall: f()\nResult: b\nBot: c");
        let command = "heldout-int --conversations test --tokens 2";
        let opts = options(&format!("{command} --case-tsv"));
        let result = evaluate(&opts, tiny(), &raw).unwrap();
        let rows: Vec<_> = result.lines().collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], cases::HEADER);
        assert!(rows[1].contains(&sha256_hex(raw.as_bytes())));
        assert!(rows[1].contains("\tint8-single-8-8-9\t2\t256\t32\t2\t0\ttool\t"));
        assert!(rows[2].contains("\t1\tanswer\t"));
        let mut input = tiny();
        input.format = Format {
            rounding: Rounding::Legacy,
            fractions: [11; 3],
            residual_guard: false,
        };
        let second = evaluate(
            &options(&format!("{command} --case-tsv --offset 1")),
            input,
            &raw,
        )
        .unwrap();
        assert_eq!(second.lines().count(), 2);
        assert!(second.contains("int8-legacy-11-11-11"));
        let mut guarded = tiny();
        guarded.format.residual_guard = true;
        let guard_tsv = evaluate(
            &options(&format!("{command} --case-tsv --residual-guard")),
            guarded,
            &raw,
        )
        .unwrap();
        assert_eq!(
            guard_tsv,
            result.replace("\tint8-single-8-8-9\t", "\tint8-single-8-8-9-rg5\t")
        );
        let result = evaluate(&options(&format!("{command} --show")), tiny(), &raw).unwrap();
        assert!(result.contains("called 0/1 right 0/1") && result.contains("chat n=0"));
        assert!(result.contains("word F1 0.000000") && result.contains("lexical prefixes"));
        assert!(evaluate(&opts, tiny(), "").is_err());
    }
}
