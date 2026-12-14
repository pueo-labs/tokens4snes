//! Development only. Decode using exactly the text, budget and stop rules
//! that chat-check compares against a real controller replay.
use super::{Turn, compare, reference, script};
use crate::{flag_path, ref_model::Tokenizer, scratch::Scratch, sfc};
use std::{collections::HashSet, fmt::Write, path::Path};

struct Example<'a> {
    id: &'a str,
    request: &'a str,
    words: &'a str,
}

fn parse(raw: &str, capacity: u16) -> Result<Vec<Example<'_>>, String> {
    let mut seen = HashSet::new();
    let mut prompts = HashSet::new();
    let mut cases = Vec::new();
    for (i, line) in raw.lines().enumerate() {
        let mut columns = line.split('\t');
        let (Some(id), Some(request), Some(words), None) = (
            columns.next(),
            columns.next(),
            columns.next(),
            columns.next(),
        ) else {
            return Err(format!(
                "line {} needs id, request and required words",
                i + 1
            ));
        };
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || !seen.insert(id)
        {
            return Err(format!("line {} has a duplicate or invalid ID", i + 1));
        }
        if request.trim() != request || request.contains("  ") || !prompts.insert(request) {
            return Err(format!("duplicate request or invalid spaces for {id}"));
        }
        script(request, capacity).map_err(|e| format!("{id}: {e}"))?;
        if words.split('|').any(|word| {
            word.is_empty()
                || !word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        }) {
            return Err(format!("invalid keyword for {id}"));
        }
        cases.push(Example { id, request, words });
    }
    if !(1..=256).contains(&cases.len()) {
        return Err("expected 1 to 256 chat requests".into());
    }
    Ok(cases)
}

fn grade(text: &str, reason: u16, words: &str) -> (bool, bool) {
    let Some(reply) = text.strip_prefix("Bot: ") else {
        return (false, false);
    };
    let complete = matches!(reason, 2 | 3)
        && !reply.trim().is_empty()
        && reply.bytes().all(|b| (32..=126).contains(&b));
    let hit = complete
        && reply
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| {
                words
                    .split('|')
                    .any(|expected| word.eq_ignore_ascii_case(expected))
            });
    (complete, hit)
}

fn report(
    raw: &str,
    capacity: u16,
    show: bool,
    mut decode: impl FnMut(&str) -> Result<Turn, String>,
) -> Result<String, String> {
    let cases = parse(raw, capacity)?;
    let n = cases.len();
    let mut unique = HashSet::new();
    let mut form = 0;
    let mut hits = 0;
    let mut capped = 0;
    let mut out = format!(
        "Host integer chat panel, input {}, {capacity} positions. Keyword hits do not establish correctness.\n",
        sfc::sha256_hex(raw.as_bytes())
    );
    for example in cases {
        let turn = decode(example.request)?;
        let (complete, hit) = grade(&turn.text, turn.reason, example.words);
        form += usize::from(complete);
        hits += usize::from(hit);
        capped += usize::from(turn.reason == 4);
        if show {
            writeln!(
                out,
                "{} {:?} positions {} stop {} form {complete} hit {hit} reply {:?}",
                example.id,
                example.request,
                turn.ids.len(),
                turn.reason,
                turn.text
            )
            .unwrap();
        }
        unique.insert(turn.text);
    }
    writeln!(out,"complete replies {form}/{n}, lexical hits {hits}/{n}, capped {capped}/{n}, distinct raw outputs {}/{n}",unique.len()).unwrap();
    Ok(out)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let probes =
        flag_path(args, "--probes").unwrap_or_else(|| repo.join("test/assist/chat-pad.tsv"));
    let raw = sfc::read_capped(&probes, 64 * 1024)?;
    let raw = std::str::from_utf8(&raw).map_err(|_| "invalid UTF-8 chat probes")?;
    let scratch = Scratch::new("chat-panel")?;
    let (rom, _, sha, capacity) = crate::chat_v1::verify_image(repo, args, scratch.path())?;
    let tok = Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let core = flag_path(args, "--core");
    let mut receipts = String::new();
    let output = report(
        raw,
        capacity,
        args.iter().any(|s| s == "--show"),
        |request| {
            let turn = reference(scratch.path(), &tok, usize::from(capacity), request)?;
            if let Some(path) = &core {
                let cached = args
                    .iter()
                    .any(|a| a == "--quick")
                    .then(|| super::prefix::matched(&tok, &turn.prompt));
                let proof = compare(path, &rom, usize::from(capacity), &turn, None, cached)
                    .map_err(|e| format!("chat replay {request:?} failed: {e}"))?;
                writeln!(receipts, "{request:?} {proof}").unwrap();
            }
            Ok(turn)
        },
    )?;
    Ok(format!(
        "Chat model {sha} ROM {}\n{receipts}{output}",
        sfc::sha256_hex(&rom)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_or_overlong_panel_fails_before_decoding() {
        for raw in [
            "",
            "x\tHEY",
            "x\tWHY\tword\tx",
            "X\tA\ta",
            "x\tABC\tx|",
            "x\tA\ta\nx\tB\tb",
            "x\tA\ta\ny\tA\tb",
            "x\tQ  Q\ta",
            "x\tABC1\ta",
            "x\tLONG WORD\ta",
        ] {
            assert!(report(raw, 18, false, |_| panic!()).is_err(), "{raw:?}");
        }
    }
    #[test]
    fn exact_words_exclude_role_names_fragments_and_incomplete_outputs() {
        for (line, reason, hit) in [
            ("Bot: The Sun.", 2, true),
            ("Bot: SOL!", 3, true),
            ("Bot: sundry", 3, false),
            ("Bot: sol2", 2, false),
            ("Bot: SOL!", 4, false),
            ("Bot: SOL!", 1, false),
            ("Call: sol", 2, false),
        ] {
            assert_eq!(grade(line, reason, "bot|sun|sol").1, hit);
        }
        assert_eq!(grade("Bot:  ", 2, "bot"), (false, false));
    }
    #[test]
    fn failed_replay_does_not_yield_partial_results() {
        let err = report("a\tHI\thi\nb\tBYE\tbye", 64, true, |_| {
            Err("bad cache".into())
        });
        assert_eq!(err.unwrap_err(), "bad cache");
    }

    #[test]
    fn controller_panel_fits_the_default_cartridge() {
        let cases = parse(include_str!("../../../test/assist/chat-pad.tsv"), 64).unwrap();
        assert_eq!(cases.len(), 20);
        for example in cases {
            let script = script(example.request, 64).unwrap();
            assert_eq!(script.last(), Some(&(1 << 3)));
        }
    }

    #[test]
    fn report_counts_every_request_and_does_not_feed_expected_words_to_the_model() {
        let raw = "x\tHEY\thi\ny\tHI\tok\nz\tBYE\tbye";
        let mut got = Vec::new();
        let output = report(raw, 64, true, |prompt| {
            got.push(prompt.to_string());
            Ok(Turn {
                request: prompt.into(),
                prompt: vec![1],
                ids: vec![2],
                logits: vec![],
                residuals: vec![],
                kv: vec![],
                text: "Bot: OK".into(),
                reason: if prompt == "BYE" { 4 } else { 2 },
            })
        })
        .unwrap();
        assert_eq!(got, ["HEY", "HI", "BYE"]);
        assert!(output.contains(
            "complete replies 2/3, lexical hits 1/3, capped 1/3, distinct raw outputs 1/3"
        ));
    }
}
