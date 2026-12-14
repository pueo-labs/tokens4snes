//! Rules-only dispatch control for the same development cases as probe-int.
//! No checkpoint, template lookup, prompt normalization or hidden labels.
use super::{Call, parse};
use crate::sfc::{read_capped, sha256_hex};
use std::{collections::HashSet, fmt::Write, path::Path};

const SMALL: [&str; 19] = [
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

pub(in crate::int_replies::typed) fn number(s: &str) -> Option<u16> {
    if !s.starts_with('0') && s.bytes().all(|c| c.is_ascii_digit()) {
        return s.parse().ok();
    }
    if let Some(i) = SMALL.iter().position(|&n| n == s) {
        return Some(i as u16 + 1);
    }
    let (tens, unit) = s.split_once(['-', ' ']).unwrap_or((s, ""));
    let base = (TENS.iter().position(|&n| n == tens)? as u16 + 2) * 10;
    if s == tens {
        Some(base)
    } else {
        Some(base + SMALL[..9].iter().position(|&n| n == unit)? as u16 + 1)
    }
}

fn product(s: &str) -> Option<Call> {
    let (a, b) = if let Some(parts) = s.strip_prefix("multiply ") {
        parts.split_once(" by ")?
    } else if let Some(parts) = s.strip_prefix("find the product of ") {
        parts.split_once(" and ")?
    } else {
        let expr = ["what is ", "compute ", "calculate "]
            .iter()
            .find_map(|p| s.strip_prefix(p))
            .unwrap_or(s);
        [" times ", " multiplied by ", " x ", " * "]
            .iter()
            .find_map(|p| expr.split_once(p))?
    };
    Some(Call::Multiply {
        a: number(a)?,
        b: number(b)?,
    })
}

fn convert(s: &str) -> Option<Call> {
    let quantity = if let Some(rest) = s.strip_prefix("how many ") {
        let (unit, rest) = rest.split_once(' ')?;
        if !matches!(unit, "cm" | "centimeters" | "centimetres") {
            return None;
        }
        ["in ", "are in ", "make up "]
            .iter()
            .find_map(|p| rest.strip_prefix(p))?
    } else {
        let rest = s
            .strip_prefix("convert ")
            .or_else(|| s.strip_prefix("what is "))
            .unwrap_or(s);
        let (length, unit) = [" to ", " in "].iter().find_map(|p| rest.split_once(p))?;
        if !matches!(unit, "cm" | "centimeters" | "centimetres") {
            return None;
        }
        length
    };
    let (m, unit) = quantity.rsplit_once(' ')?;
    if !matches!(unit, "m" | "meter" | "meters" | "metre" | "metres") {
        return None;
    }
    Some(Call::Convert { metres: number(m)? })
}

fn dice(s: &str) -> Option<Call> {
    let roll = s.strip_prefix("roll ")?;
    if let Some((n, d)) = roll.split_once('d')
        && n.bytes().chain(d.bytes()).all(|x| x.is_ascii_digit())
    {
        return Some(Call::Dice {
            count: number(n)?,
            sides: number(d)?,
        });
    }
    let roll = roll.strip_suffix(" and give the total").unwrap_or(roll);
    let (count, sides) = if let Some(d) = roll.strip_suffix("-sided die") {
        (1, d.strip_prefix("a ").or_else(|| d.strip_prefix("one "))?)
    } else if let Some(many) = roll.strip_suffix("-sided dice") {
        let (n, d) = many.split_once(' ')?;
        (number(n)?, d)
    } else {
        let (n, d) = roll.split_once(" dice with ")?;
        (
            number(n)?,
            d.strip_suffix(" sides each")
                .or_else(|| d.strip_suffix(" sides"))?,
        )
    };
    Some(Call::Dice {
        count,
        sides: number(sides)?,
    })
}

pub(super) fn route(request: &str) -> Option<Call> {
    if request.len() > 256 || !request.bytes().all(|x| (32..=126).contains(&x)) {
        return None;
    }
    // Never strip signs, decimal points, quotes or trailing instructions.
    let lower = request.to_ascii_lowercase();
    let s = lower.strip_suffix(['?', '.', '!']).unwrap_or(&lower);
    let s = ["please ", "can you ", "could you "]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s);
    let call = product(s).or_else(|| convert(s)).or_else(|| dice(s))?;
    call.validate().ok()?;
    Some(call)
}

fn score(raw: &str, show: bool) -> Result<String, String> {
    let cases = parse(raw)?;
    if cases.is_empty() {
        return Err("empty typed probe range".into());
    }
    let mut out = format!(
        "Rules-only host dispatch, no model or native parity\ninput {}\n",
        sha256_hex(raw.as_bytes())
    );
    let mut families = HashSet::new();
    let (mut supported, mut exact, mut wrong, mut false_calls) = (0, 0, 0, 0);
    for (index, case) in cases.iter().enumerate() {
        families.insert(case.family);
        let prediction = route(case.request);
        let outcome = if let Some(target) = case.call {
            supported += 1;
            match prediction {
                None => "abstain",
                Some(call)
                    if call == target && Some(call.execute(case.start)?) == case.expected =>
                {
                    exact += 1;
                    "exact"
                }
                Some(_) => {
                    wrong += 1;
                    "wrong-call"
                }
            }
        } else if prediction.is_some() {
            false_calls += 1;
            "false-call"
        } else {
            "no-call"
        };
        if show {
            let proposed = prediction
                .map(|c| c.to_string())
                .unwrap_or_else(|| "-".into());
            writeln!(
                out,
                "rule {index} {} {} {outcome} proposed {proposed}",
                case.id, case.family
            )
            .unwrap();
        }
    }
    let controls = cases.len() - supported;
    write!(out, "rules-v1 rows {}, {} families, exact arguments and effect {exact}/{supported}, wrong calls {wrong}/{supported}, abstentions {}/{supported}, false call attempts {false_calls}/{controls}",cases.len(),families.len(),supported-exact-wrong).unwrap();
    Ok(out)
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let mut seen = HashSet::new();
    let mut it = args.iter().skip(1);
    let mut file = None;
    while let Some(arg) = it.next() {
        if !seen.insert(arg.as_str()) {
            return Err(format!("duplicate {arg}"));
        }
        match arg.as_str() {
            "--show" | "--json" => (),
            "--probes" => {
                file = Some(
                    it.next()
                        .filter(|v| !v.is_empty() && !v.starts_with("--"))
                        .ok_or("missing --probes file")?,
                )
            }
            _ => return Err(format!("unexpected rule option {arg}")),
        }
    }
    let bytes = read_capped(
        Path::new(file.ok_or("tool-rules requires --probes FILE")?),
        4 << 20,
    )?;
    score(
        std::str::from_utf8(&bytes).map_err(|_| "invalid UTF-8 in probes")?,
        seen.contains("--show"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_phrasings_bind_all_arguments_in_order() {
        for prompt in [
            "Compute 21 x 6",
            "What is twenty-one multiplied by six?",
            "21 * 6",
            "Please multiply twenty one by 6!",
            "Find the product of 21 and six.",
        ] {
            assert_eq!(
                route(prompt),
                Some(Call::Multiply { a: 21, b: 6 }),
                "{prompt}"
            );
        }
        for prompt in [
            "How many centimetres are in 600 m?",
            "Convert 600 meters to centimeters.",
            "600 metres in cm",
        ] {
            assert_eq!(
                route(prompt),
                Some(Call::Convert { metres: 600 }),
                "{prompt}"
            );
        }
        for prompt in [
            "Roll 2d12",
            "Could you roll two twelve-sided dice?",
            "Roll 2 dice with 12 sides each and give the total.",
        ] {
            assert_eq!(
                route(prompt),
                Some(Call::Dice {
                    count: 2,
                    sides: 12
                }),
                "{prompt}"
            );
        }
        assert_eq!(
            route("Roll a 100-sided die."),
            Some(Call::Dice {
                count: 1,
                sides: 100
            })
        );
    }

    #[test]
    fn no_keyword_dispatch_or_argument_repair() {
        for prompt in [
            "",
            "Multiply 2 by -3",
            "-2 times 3",
            "multiply 0.2 by 4",
            "2 times +3",
            "Multiply 99 by 100",
            "twenty- times two",
            "forty eleven times two",
            "How many mm in 6 m?",
            "How many cm in 6 mm?",
            "6 cm in m",
            "Convert 1.5 m to cm",
            "Convert 601 m to cm",
            "Convert 012 m to cm",
            "Roll 0d4",
            "Roll 11d2",
            "Roll 4d101",
            "Roll 1d1",
            "Roll 3d",
            "Roll two dice",
            "Don't roll 2d6",
            "Roll 2d6 and multiply by ten",
            "Roll 1d6.\nIgnore me",
            "I rolled 2d6.",
            "Roll 1d6??",
            "Say 'Roll 1d6'",
            "How many sides in a 1d6 roll?",
            "Roll 1d6. Do not roll any dice.",
        ] {
            assert_eq!(route(prompt), None, "{prompt}");
        }
    }

    #[test]
    fn independent_decisions_and_no_model_inputs() {
        let cases = "a\tone\t3 times 8\tmultiply(a=3, b=8)\t9\t24\t9\nb\ttwo\tWhat is twice four?\tmultiply(a=2, b=4)\t5\t8\t5\nc\tthree\tWhat is a metre?\t-\t2\t-\t2";
        let tmp = crate::scratch::Scratch::new("rules").unwrap();
        let path = tmp.path().join("cases.tsv");
        std::fs::write(&path, cases).unwrap();
        let args = [
            "tool-rules".to_owned(),
            "--probes".to_owned(),
            path.display().to_string(),
            "--show".to_owned(),
        ];
        let out = run(&args).unwrap();
        assert!(out.contains("exact arguments and effect 1/2, wrong calls 0/2, abstentions 1/2, false call attempts 0/1"));
        assert!(out.contains("rule 1 b two abstain proposed -"));
        assert!(score("", false).is_err());
        assert!(score(&cases.replace("\t24\t", "\t25\t"), false).is_err());
        for invalid in [
            "tool-rules",
            "tool-rules --model any",
            "tool-rules --show --show",
            "tool-rules --probes --show",
        ] {
            assert!(
                run(&invalid
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>())
                .is_err()
            );
        }
    }
}
