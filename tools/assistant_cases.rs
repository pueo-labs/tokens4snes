//! Assistant probe and held-out case protocol shared by the float trainer and integer CLI.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

#[path = "assistant_typed.rs"]
pub(crate) mod typed;

pub(crate) const VERSION: &str = "heldout-cases-v1";
pub(crate) const HEADER: &str = "scorer\tmodel_sha256\tconversations_sha256\ttokenizer_sha256\tbackend\ttokens\tpositions\teffective_positions\ttotal_cases\tindex\tkind\tcase_sha256\tfamily_sha256\tgood_form\tlexical_call_prefix\tlexical_reference_tool_prefix\tword_f1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Tool,
    Answer,
    Chat,
}

impl Kind {
    pub(crate) const ALL: [Self; 3] = [Self::Tool, Self::Answer, Self::Chat];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Answer => "answer",
            Self::Chat => "chat",
        }
    }
}

/// Probe rows: kind, prompt (with real newlines), and lowercase expected strings.
pub(crate) type Probes = Vec<(String, String, Vec<String>)>;

pub(crate) fn parse_probes(raw: &str) -> Result<Probes, String> {
    let mut probes = Vec::new();
    for (index, row) in raw.trim_start_matches('\u{feff}').lines().enumerate() {
        if row.trim().is_empty() || row.trim_start().starts_with('#') {
            continue;
        }
        let mut fields = row.split('\t');
        let kind = fields.next().unwrap_or("");
        let prompt = fields.next().unwrap_or("").replace("\\n", "\n");
        let expect = fields.next().unwrap_or("");
        if kind.trim().is_empty() || prompt.trim().is_empty() || fields.next().is_some() {
            return Err(format!(
                "probe line {} requires kind, prompt and optional expected strings",
                index + 1
            ));
        }
        let expected = expect
            .split('|')
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase)
            .collect();
        probes.push((kind.to_string(), prompt, expected));
    }
    Ok(probes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Lowercase letters and digits, every other run folded to one space.
pub(crate) fn norm_turn(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim_end().to_string()
}

/// A conversation's first User turn, normalized; empty when it has none.
pub(crate) fn first_user(doc: &str) -> String {
    split_turns(doc)
        .iter()
        .find_map(|t| t.strip_prefix("User: "))
        .map(norm_turn)
        .unwrap_or_default()
}

/// The split family of a conversation: its first User turn, so the same
/// opening question never sits in both the train and the test split.
pub(crate) fn family_key(doc: &str) -> String {
    let turn = first_user(doc);
    let key = if turn.is_empty() { doc } else { &turn };
    format!("q{}", &sha256_hex(key.as_bytes())[..16])
}

/// True when a line opens a turn: it starts with a speaker label.
pub(crate) fn opens_turn(line: &str) -> bool {
    ["User: ", "Bot: ", "Call: ", "Result: ", "System: "]
        .iter()
        .any(|p| line.starts_with(p))
}

pub(crate) struct ExportDoc<'a> {
    pub(crate) text: &'a str,
    pub(crate) bucket: u16,
    pub(crate) digest: [u8; 32],
    pub(crate) family: Option<&'a str>,
}

/// Documents of an export file with their split bucket and text digest: the
/// rule `corpus` applies (family bucket when the document has a
/// `<|family:K|>` line, else sha256(text)[0..2] mod 100).
pub(crate) fn export_docs(raw: &str) -> Vec<ExportDoc<'_>> {
    raw.split("<|endoftext|>")
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|t| {
            let (key, doc) = match t.strip_prefix("<|family:").and_then(|r| r.split_once("|>")) {
                Some((k, rest)) => (Some(k), rest.trim()),
                None => (None, t),
            };
            let digest: [u8; 32] = Sha256::digest(doc.as_bytes()).into();
            let bucket = match key {
                Some(k) => family_bucket(k),
                None => u16::from_be_bytes([digest[0], digest[1]]) % 100,
            };
            ExportDoc {
                text: doc,
                bucket,
                digest,
                family: key,
            }
        })
        .collect()
}

/// True when `reply` (any case) says the lowercase `expected` string as a
/// word: it starts at a word start, and a string of three characters or
/// fewer, or a number, must also end at a word end. So `hi` is not in
/// "this", `no` is not in "know" or "not", `red` is not in "considered",
/// while `breath` still counts in "breathing" and `plant` in "plants".
pub(crate) fn says(reply: &str, expected: &str) -> bool {
    let low = reply.to_lowercase();
    let (Some(first), Some(last)) = (expected.chars().next(), expected.chars().next_back()) else {
        return false;
    };
    // A number is bounded by digits only ("465km" says 465, "4445" does
    // not say 444); a word by letters and digits.
    let joins = |c: char, edge: char| {
        if edge.is_ascii_digit() {
            c.is_ascii_digit()
        } else {
            c.is_alphanumeric()
        }
    };
    low.match_indices(expected).any(|(i, m)| {
        let starts = !low[..i]
            .chars()
            .next_back()
            .is_some_and(|c| joins(c, first));
        let ends = !low[i + m.len()..]
            .chars()
            .next()
            .is_some_and(|c| joins(c, last));
        starts && (ends || (expected.chars().count() > 3 && !last.is_ascii_digit()))
    })
}

/// A `Call:` line the runtime could run: `Call: name(...)`.
pub(crate) fn well_formed_call(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("Call: ") else {
        return false;
    };
    let Some((name, args)) = rest.split_once('(') else {
        return false;
    };
    let first = name.chars().next();
    first.is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        && args.ends_with(')')
}

/// Good form: the reply opens as the model's own turn, stopped where the
/// runtime stops, and holds no malformed call.
pub(crate) fn good_form(reply: &str, stopped: bool) -> bool {
    (reply.starts_with("Bot:") || reply.starts_with("Call:"))
        && stopped
        && reply
            .lines()
            .filter(|l| l.starts_with("Call:"))
            .all(well_formed_call)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HeldoutCase {
    pub(crate) index: usize,
    pub(crate) kind: Kind,
    pub(crate) case_sha: String,
    pub(crate) family_sha: String,
    pub(crate) prompt: String,
    pub(crate) want: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CaseScores {
    pub(crate) good_form: bool,
    pub(crate) tool: Option<(bool, bool)>,
    pub(crate) word_f1: Option<f64>,
}

pub(crate) fn score_case(case: &HeldoutCase, reply: &str, stopped: bool) -> CaseScores {
    let (tool, word_f1) = if case.kind == Kind::Tool {
        // These historical counters match strings. A malformed call may
        // match the reference name, with good form scored separately.
        let prefix = format!("Call: {}(", case.want);
        let called = reply.lines().any(|line| line.starts_with("Call: "));
        let right = reply.lines().any(|line| line.starts_with(&prefix));
        (Some((called, right)), None)
    } else {
        (
            None,
            Some(f1(reply.rsplit("Bot: ").next().unwrap_or(""), &case.want)),
        )
    };
    CaseScores {
        good_form: good_form(reply, stopped),
        tool,
        word_f1,
    }
}

pub(crate) struct CaseProvenance<'a> {
    pub(crate) model_sha: &'a str,
    pub(crate) conversations_sha: &'a str,
    pub(crate) tokenizer_sha: &'a str,
    pub(crate) backend: &'a str,
    pub(crate) tokens: usize,
    pub(crate) positions: usize,
    pub(crate) effective_positions: usize,
    pub(crate) total: usize,
}

pub(crate) fn write_case_tsv(
    out: &mut String,
    provenance: &CaseProvenance<'_>,
    case: &HeldoutCase,
    scores: CaseScores,
) {
    let (called, right) = scores.tool.map_or(("-", "-"), |(called, right)| {
        (
            if called { "1" } else { "0" },
            if right { "1" } else { "0" },
        )
    });
    let f1 = scores
        .word_f1
        .map_or_else(|| "-".to_string(), |value| value.to_string());
    writeln!(
        out,
        "{VERSION}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{called}\t{right}\t{f1}",
        provenance.model_sha,
        provenance.conversations_sha,
        provenance.tokenizer_sha,
        provenance.backend,
        provenance.tokens,
        provenance.positions,
        provenance.effective_positions,
        provenance.total,
        case.index,
        case.kind.name(),
        case.case_sha,
        case.family_sha,
        usize::from(scores.good_form),
    )
    .unwrap();
}

/// Each unique test document gives up to two cases in digest order. Only
/// materialize the requested window but count the entire case population.
pub(crate) fn heldout_cases(raw: &str, offset: usize, limit: usize) -> (Vec<HeldoutCase>, usize) {
    let mut seen = HashSet::new();
    let mut docs: Vec<_> = export_docs(raw)
        .into_iter()
        .filter(|doc| seen.insert(doc.digest) && doc.bucket == 1)
        .collect();
    docs.sort_by_key(|doc| doc.digest);
    let mut cases = Vec::new();
    let mut total = 0;
    for doc in docs {
        let turns = split_turns(doc.text);
        let Some(u) = turns.iter().rposition(|t| t.starts_with("User: ")) else {
            continue;
        };
        let mut push = |kind: Kind, turn: usize, want: &str| {
            let index = total;
            total += 1;
            if index < offset || index - offset >= limit {
                return;
            }
            let fallback;
            let family = match doc.family {
                Some(key) => key,
                None => {
                    fallback = family_key(doc.text);
                    &fallback
                }
            };
            let mut case_key = doc.digest.to_vec();
            case_key.extend_from_slice(kind.name().as_bytes());
            cases.push(HeldoutCase {
                index,
                kind,
                case_sha: sha256_hex(&case_key),
                family_sha: sha256_hex(family.as_bytes()),
                prompt: turns[..turn].join("\n") + "\n",
                want: want.to_string(),
            });
        };
        if let Some(c) = (u + 1..turns.len()).find(|&i| turns[i].starts_with("Call: ")) {
            let name = turns[c]["Call: ".len()..].split('(').next().unwrap_or("");
            push(Kind::Tool, c, name);
        }
        let last = turns.len() - 1;
        if last > u && turns[last].starts_with("Bot: ") {
            let kind = if turns[u..last].iter().any(|t| t.starts_with("Result: ")) {
                Kind::Answer
            } else {
                Kind::Chat
            };
            push(kind, last, &turns[last]["Bot: ".len()..]);
        }
    }
    (cases, total)
}

/// A conversation's turns; a line that opens no speaker continues its turn.
pub(crate) fn split_turns(doc: &str) -> Vec<String> {
    let mut turns: Vec<String> = Vec::new();
    for line in doc.lines() {
        let opens = opens_turn(line);
        match turns.last_mut() {
            Some(last) if !opens => {
                last.push('\n');
                last.push_str(line);
            }
            _ => turns.push(line.to_string()),
        }
    }
    turns
}

/// Bag-of-words F1 over lowercase alphanumeric words.
pub(crate) fn f1(said: &str, want: &str) -> f64 {
    let words = |s: &str| -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for w in s
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            *m.entry(w.to_ascii_lowercase()).or_default() += 1;
        }
        m
    };
    let (a, b) = (words(said), words(want));
    let common: usize = a
        .iter()
        .map(|(w, n)| (*n).min(*b.get(w).unwrap_or(&0)))
        .sum();
    if common == 0 {
        return 0.0;
    }
    let (p, r) = (
        common as f64 / a.values().sum::<usize>() as f64,
        common as f64 / b.values().sum::<usize>() as f64,
    );
    2.0 * p * r / (p + r)
}

/// Split bucket of a generated family: 0 dev, 1 test (sealed), else train.
pub(crate) fn family_bucket(key: &str) -> u16 {
    let d = Sha256::digest(format!("family:{key}").as_bytes());
    u16::from_be_bytes([d[0], d[1]]) % 100
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_rows_decode_prompts_and_refuse_malformed_fields() {
        let probes = parse_probes(
            "\u{feff}# comment\r\nchat\tUser: Hello?\\n\tHI|Hello\r\ncustom\tUser: ok\\n",
        )
        .unwrap();
        assert_eq!(
            probes,
            [
                (
                    "chat".to_string(),
                    "User: Hello?\n".to_string(),
                    vec!["hi".to_string(), "hello".to_string()]
                ),
                ("custom".to_string(), "User: ok\n".to_string(), vec![]),
            ]
        );
        for bad in [
            "chat",
            "\tUser: Hello?",
            "chat\t\\n",
            "chat\tUser: Hello?\tyes\textra",
        ] {
            assert!(parse_probes(bad).unwrap_err().contains("probe line 1"));
        }
        assert!(says("465km", "465"));
        assert!(!says("4465km", "465"));
    }

    #[test]
    fn heldout_case_identity_and_lexical_tsv_are_stable() {
        let raw = "<|family:fixture-94|>\nUser: Price?\nCall: price()\nResult: 5\nBot: Five.\n<|endoftext|>";
        let (cases, total) = heldout_cases(raw, 0, 2);
        assert_eq!(total, 2);
        assert_eq!(cases[0].kind, Kind::Tool);
        assert_eq!(cases[0].prompt, "User: Price?\n");
        assert_eq!(cases[0].want, "price");
        assert_eq!(
            cases[0].case_sha,
            "b9557889755552884c2e774d75baade5c71d6421d85cef12ada7a6afabbbc17c"
        );
        assert_eq!(cases[1].kind, Kind::Answer);
        assert_eq!(
            cases[1].case_sha,
            "5c20101c41f30085c7fc7e3d617b79b9657cbfde37b65519d956dd603faa33d9"
        );
        assert_eq!(
            cases[0].family_sha,
            "9a69b3a2fe4f9f1222a83a88a07b742d2bedac207cb7b18c9f7e8620836e392a"
        );
        assert_eq!(cases[0].family_sha, cases[1].family_sha);
        // A reference tool prefix remains lexical, even on a stopped malformed call.
        let tool = score_case(&cases[0], "Call: price(", false);
        assert_eq!(
            tool,
            CaseScores {
                good_form: false,
                tool: Some((true, true)),
                word_f1: None
            }
        );
        let answer = score_case(&cases[1], "Bot: Five.", true);
        let provenance = CaseProvenance {
            model_sha: "model",
            conversations_sha: "export",
            tokenizer_sha: "tok",
            backend: "int8-single-8-8-9",
            tokens: 120,
            positions: 256,
            effective_positions: 240,
            total,
        };
        let mut tsv = String::new();
        write_case_tsv(&mut tsv, &provenance, &cases[0], tool);
        write_case_tsv(&mut tsv, &provenance, &cases[1], answer);
        let rows: Vec<_> = tsv
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .collect();
        assert_eq!(rows[0].len(), HEADER.split('\t').count());
        assert_eq!(
            &rows[0][..11],
            &[
                VERSION,
                "model",
                "export",
                "tok",
                "int8-single-8-8-9",
                "120",
                "256",
                "240",
                "2",
                "0",
                "tool"
            ]
        );
        assert_eq!(&rows[0][13..], &["0", "1", "1", "-"]);
        assert_eq!(&rows[1][13..], &["1", "-", "-", "1"]);
    }
}
