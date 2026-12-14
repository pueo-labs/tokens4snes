//! Share the exact same development case grammar for exclusion and scoring.
use super::norm_turn;
use crate::assistant_tools::{Call, Outcome};
use std::collections::HashSet;

pub(crate) fn questions(call: Call) -> [String; 2] {
    match call {
        Call::Multiply { a, b } => [
            format!("What is {a} times {b}?"),
            format!("Find the product of {a} and {b}."),
        ],
        Call::Convert { metres } => [
            format!("Convert {metres} m to cm."),
            format!("How many centimetres are in {metres} m?"),
        ],
        Call::Dice { count, sides } => [
            format!("Roll {count}d{sides}."),
            if count == 1 {
                format!("Roll a {sides}-sided die.")
            } else {
                format!("Roll {count} dice with {sides} sides each and give the total.")
            },
        ],
    }
}

// Parse the user request independently of the call line.
pub(crate) fn recover(question: &str) -> Result<Call, String> {
    let words = norm_turn(question);
    let parts = words.split_whitespace().collect::<Vec<_>>();
    let number = |s: &str| s.parse::<u16>().map_err(|_| "bad numeric argument");
    let call = match parts.as_slice() {
        ["what", "is", a, "times", b] | ["find", "the", "product", "of", a, "and", b] => {
            Call::Multiply {
                a: number(a)?,
                b: number(b)?,
            }
        }
        ["convert", m, "m", "to", "cm"] | ["how", "many", "centimetres", "are", "in", m, "m"] => {
            Call::Convert { metres: number(m)? }
        }
        ["roll", "a", sides, "sided", "die"] => Call::Dice {
            count: 1,
            sides: number(sides)?,
        },
        ["roll", dice] => {
            let (n, s) = dice.split_once('d').ok_or("bad roll")?;
            Call::Dice {
                count: number(n)?,
                sides: number(s)?,
            }
        }
        [
            "roll",
            n,
            "dice",
            "with",
            s,
            "sides",
            "each",
            "and",
            "give",
            "the",
            "total",
        ] => Call::Dice {
            count: number(n)?,
            sides: number(s)?,
        },
        _ => return Err("unrecognized trace request".into()),
    };
    call.validate()?;
    Ok(call)
}

#[derive(Debug)]
pub(crate) struct Case<'a> {
    pub(crate) id: &'a str,
    pub(crate) family: &'a str,
    pub(crate) request: &'a str,
    pub(crate) call: Option<Call>,
    pub(crate) start: u16,
    pub(crate) expected: Option<Outcome>,
}

pub(crate) fn parse(raw: &str) -> Result<Vec<Case<'_>>, String> {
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
        if request.len() > 16384 - 7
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
            (Some(call), Some(expected))
        };
        let case = Case {
            id,
            family,
            request,
            call,
            start,
            expected,
        };
        if !label(case.id) || !label(case.family) || !ids.insert(case.id) {
            return Err(format!(
                "invalid or repeated id or prompt in typed row {row}"
            ));
        }
        if case.call.map(|c| c.execute(case.start)).transpose()? != case.expected {
            return Err(format!("reference disagrees with typed row {row}"));
        }
        // Normalization alone would drop a minus sign. Enforce the label
        // only for a known template, allowing case and final punctuation.
        if let Ok(direct) = recover(case.request)
            && questions(direct).iter().any(|q| {
                q.trim_end_matches(['.', '?'])
                    .eq_ignore_ascii_case(case.request.trim_end_matches(['.', '?']))
            })
            && Some(direct) != case.call
        {
            return Err(format!("request disagrees with typed row {row}"));
        }
        cases.push(case);
    }
    if cases.is_empty() {
        return Err("empty typed probe range".into());
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_requests_cannot_be_relabeled_as_controls_or_other_operations() {
        for prompt in [
            "Roll 2d6.",
            "ROLL 2d6",
            "What is 3 times 4?",
            "Convert 1 m to cm.",
        ] {
            let row = format!("id\tfamily\t{prompt}\t-\t1\t-\t1");
            assert!(parse(&row).unwrap_err().contains("request disagrees"));
            let wrong = format!("id\tfamily\t{prompt}\tconvert(metres=2)\t1\t200\t1");
            assert!(parse(&wrong).unwrap_err().contains("request disagrees"));
        }
        for prompt in ["Roll 11d6.", "What is -3 times 4?", "Convert 1 cm to m."] {
            parse(&format!("id\tfamily\t{prompt}\t-\t1\t-\t1")).unwrap();
        }
    }
}
