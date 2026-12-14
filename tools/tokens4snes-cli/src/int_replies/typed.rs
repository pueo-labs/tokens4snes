//! Independent labels for supported calls and no-call controls.
//! A lexical prefix alone never counts as a correct dispatch.
use super::{Options, trace};
use crate::assistant_cases::norm_turn;
use crate::assistant_decode::{Reply, StopReason};
use crate::assistant_tools::{Call, Outcome};
use std::{collections::HashSet, fmt::Write};

struct Case<'a> {
    id: &'a str,
    family: &'a str,
    request: &'a str,
    call: Option<Call>,
    start: u16,
    expected: Option<Outcome>,
}

fn parse(raw: &str) -> Result<Vec<Case<'_>>, String> {
    let mut ids = HashSet::new();
    let mut prompts = HashSet::new();
    let mut cases = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        let row = index + 1;
        let fields = line.split('\t').collect::<Vec<_>>();
        let [id, family, request, call, start, value, end] = fields.as_slice() else {
            return Err(format!("typed row {row} requires seven columns"));
        };
        let label = |s: &str| {
            (1..=80).contains(&s.len())
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        };
        let normalized = norm_turn(request);
        if !label(id)
            || !label(family)
            || !ids.insert(*id)
            || request.len() > 16384 - 7
            || !request.bytes().all(|b| (32..=126).contains(&b))
            || request.trim() != *request
            || normalized.is_empty()
            || !prompts.insert(normalized)
        {
            return Err(format!(
                "invalid or repeated id or prompt in typed row {row}"
            ));
        }
        let number = |s: &str| {
            s.parse::<u16>()
                .ok()
                .filter(|v| v.to_string() == s)
                .ok_or_else(|| format!("expected decimal u16 in typed row {row}"))
        };
        let start = number(start)?;
        let end = number(end)?;
        let (call, expected) = if *call == "-" {
            if *value != "-" || start != end {
                return Err(format!("no-call row {row} must preserve state"));
            }
            (None, None)
        } else {
            let call = call
                .parse::<Call>()
                .map_err(|e| format!("typed row {row}: {e}"))?;
            let expected = Outcome {
                value: number(value)?,
                rng: end,
            };
            if call.execute(start)? != expected {
                return Err(format!("reference disagrees with typed row {row}"));
            }
            (Some(call), Some(expected))
        };
        cases.push(Case {
            id,
            family,
            request,
            call,
            start,
            expected,
        });
    }
    Ok(cases)
}

pub(super) fn probe(
    out: &mut String,
    raw: &str,
    opts: &Options,
    mut generate: impl FnMut(&str) -> Result<Reply, String>,
) -> Result<(), String> {
    // Validate the entire input before decoding, including cases outside a batch.
    let cases = parse(raw)?;
    let end = cases.len().min(opts.offset.saturating_add(opts.limit));
    if opts.offset >= end {
        return Err("empty typed probe range".into());
    }
    let mut supported = 0;
    let mut names = 0;
    let mut exact = 0;
    let mut effects = 0;
    let mut false_calls = 0;
    let mut no_call_forms = 0;
    let mut families = HashSet::new();
    for (index, case) in cases.iter().enumerate().take(end).skip(opts.offset) {
        families.insert(case.family);
        let reply = generate(&format!("User: {}\n", case.request))?;
        let text = &reply.text;
        let predicted = if reply.reason == StopReason::CompleteCall && reply.stopped {
            text.strip_prefix("Call: ")
                .and_then(|s| s.parse::<Call>().ok())
        } else {
            None
        };
        let attempted = text.lines().any(|s| s.trim_start().starts_with("Call:"));
        let actual = predicted
            .map(|call| call.execute(case.start))
            .transpose()
            .ok()
            .flatten();
        let outcome = if let Some(target) = case.call {
            supported += 1;
            let same_tool = predicted.is_some_and(|call| {
                std::mem::discriminant(&call) == std::mem::discriminant(&target)
            });
            names += usize::from(same_tool);
            let effect = actual == case.expected;
            effects += usize::from(effect);
            if predicted == Some(target) && effect {
                exact += 1;
                "exact"
            } else if same_tool {
                "wrong-arguments"
            } else if predicted.is_some() {
                "wrong-tool"
            } else if attempted {
                "invalid-call"
            } else {
                "miss"
            }
        } else if attempted {
            false_calls += 1;
            "false-call"
        } else if reply.reason == StopReason::EndToken
            && reply.stopped
            && !text.contains('\n')
            && text
                .strip_prefix("Bot: ")
                .is_some_and(|v| !v.trim().is_empty())
        {
            no_call_forms += 1;
            "reply-form-only"
        } else {
            "invalid-reply"
        };
        if opts.show {
            trace(out, index, "typed", &reply);
        }
        writeln!(
            out,
            "typed {index} {} {} {outcome} observed {actual:?}",
            case.id, case.family
        )
        .unwrap();
    }
    let controls = end - opts.offset - supported;
    write!(out,"typed-v1 rows {}..{end} of {}, {} families, valid tool identity {names}/{supported}, exact arguments and effect {exact}/{supported}, matching value and state {effects}/{supported}, false call attempts {false_calls}/{controls}, no-call reply form {no_call_forms}/{controls}",opts.offset,cases.len(),families.len()).unwrap();
    Ok(())
}

pub(crate) mod rules;

#[cfg(test)]
mod tests {
    use super::*;

    const POS: &str = "one\tp\tHow many cm in 5 m?\tconvert(metres=5)\t7\t500\t7";
    const NEG: &str = "two\tq\tWhat is a metre?\t-\t7\t-\t7";

    fn options() -> Options {
        Options::parse(
            &"probe-int --probes f --typed-tools --show"
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    fn reply(text: &str, reason: StopReason) -> Result<Reply, String> {
        Ok(Reply {
            text: text.into(),
            stopped: matches!(reason, StopReason::CompleteCall | StopReason::EndToken),
            reason,
            prompt_ids: vec![1],
            token_ids: vec![2],
        })
    }

    #[test]
    fn independent_results_and_state_checked_before_decode() {
        for raw in [
            POS.replace("500", "501"),
            POS.replace("500", "0500"),
            POS.replace("metres=5", "metres=0"),
            POS.replace("500\t7", "500\t9"),
            NEG.replace("\t-\t7\t-\t7", "\t-\t7\t0\t7"),
            format!("{POS}\n{POS}"),
            format!("{POS}\n{}", POS.replace("one", "other")),
            format!("{POS}\n{}", NEG.replace("two", "one")),
            "bad row".into(),
            POS.replace("one", "a b"),
            "roll\tr\tRoll one.\tdice(count=1, sides=100)\t38911\t23\t52222".into(),
        ] {
            assert!(parse(&raw).is_err(), "{raw}");
        }
        let mut opts = options();
        opts.limit = 1;
        for raw in [format!("{POS}\nbroken"), String::new()] {
            assert!(probe(&mut String::new(), &raw, &opts, |_| panic!()).is_err());
        }
        for bad in [
            "probe-int --typed-tools",
            "heldout-int --conversations f --typed-tools",
            "probe-int --probes f --typed-tools --typed-tools",
        ] {
            assert!(
                Options::parse(&bad.split_whitespace().map(String::from).collect::<Vec<_>>())
                    .is_err()
            );
        }
    }

    #[test]
    fn strict_dispatch_and_separate_no_call_denominators() {
        use StopReason::*;
        for (prediction, reason, expected) in [
            ("Call: convert(metres=5)", CompleteCall, "exact"),
            ("Call: convert(metres=5)", TokenLimit, "invalid-call"),
            ("Call: convert(metres=5)", EndToken, "invalid-call"),
            ("Call: convert(metres=6)", CompleteCall, "wrong-arguments"),
            ("Call: convert(metres=999)", CompleteCall, "invalid-call"),
            (
                "Bot: ok\nCall: convert(metres=5)",
                CompleteCall,
                "invalid-call",
            ),
            ("Call: multiply(a=10, b=50)", CompleteCall, "wrong-tool"),
            ("Bot: 500.", EndToken, "miss"),
        ] {
            let mut out = String::new();
            probe(&mut out, &format!("{POS}\n{NEG}"), &options(), |prompt| {
                if prompt == "User: What is a metre?\n" {
                    reply("Bot: A length.", EndToken)
                } else {
                    assert_eq!(prompt, "User: How many cm in 5 m?\n");
                    reply(prediction, reason)
                }
            })
            .unwrap();
            assert!(out.contains(&format!("one p {expected} ")), "{out}");
            assert_eq!(
                out.contains("exact arguments and effect 1/1"),
                expected == "exact"
            );
            assert_eq!(
                out.contains("matching value and state 1/1"),
                matches!(expected, "exact" | "wrong-tool")
            );
            assert!(out.contains("false call attempts 0/1, no-call reply form 1/1"));
        }
        for (prediction, reason, expected) in [
            ("Call: unknown()", CompleteCall, "false-call"),
            ("Bot: hi\nCall: bad", MalformedCall, "false-call"),
            ("Bot:", EndToken, "invalid-reply"),
            ("Bot: ok", PositionLimit, "invalid-reply"),
        ] {
            let mut out = String::new();
            probe(&mut out, NEG, &options(), |_| reply(prediction, reason)).unwrap();
            assert!(out.contains(&format!("two q {expected} ")));
        }
    }
}
