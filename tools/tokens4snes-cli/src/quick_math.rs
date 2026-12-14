//! Host reference for the cartridge's exact word-based calculator.

pub(super) struct Calculation {
    pub(super) text: String,
    pub(super) receipt: [u8; 7],
}

const SMALL: [&str; 20] = [
    "ZERO",
    "ONE",
    "TWO",
    "THREE",
    "FOUR",
    "FIVE",
    "SIX",
    "SEVEN",
    "EIGHT",
    "NINE",
    "TEN",
    "ELEVEN",
    "TWELVE",
    "THIRTEEN",
    "FOURTEEN",
    "FIFTEEN",
    "SIXTEEN",
    "SEVENTEEN",
    "EIGHTEEN",
    "NINETEEN",
];
const TENS: [&str; 8] = [
    "TWENTY", "THIRTY", "FORTY", "FIFTY", "SIXTY", "SEVENTY", "EIGHTY", "NINETY",
];

fn number(words: &[&str]) -> Option<u8> {
    let (&first, rest) = words.split_first()?;
    if rest.is_empty()
        && let Some(n) = SMALL.iter().position(|&word| word == first)
    {
        return Some(n as u8);
    }
    let tens = (TENS.iter().position(|&word| word == first)? as u8 + 2) * 10;
    match rest {
        [] => Some(tens),
        [one] => Some(tens + SMALL[1..10].iter().position(|word| word == one)? as u8 + 1),
        _ => None,
    }
}

fn calculate(op: u8, lhs: u8, rhs: u8) -> Calculation {
    let (a, b) = (i16::from(lhs), i16::from(rhs));
    let (value, rem) = match op {
        1 => (a + b, 0),
        2 => (a - b, 0),
        3 => (a * b, 0),
        4 if b != 0 => (a / b, lhs % rhs),
        4 => {
            return Calculation {
                text: "CANNOT DIVIDE BY ZERO".into(),
                receipt: [4, lhs, 0, 0, 0, 0, 0],
            };
        }
        _ => unreachable!("parser defines the four opcodes"),
    };
    let magnitude = value.unsigned_abs();
    let [lo, hi] = magnitude.to_le_bytes();
    let mut text = if value < 0 {
        format!("MINUS {magnitude}")
    } else {
        magnitude.to_string()
    };
    if rem != 0 {
        use std::fmt::Write as _;
        write!(text, " R {rem}").unwrap();
    }
    Calculation {
        text,
        receipt: [op, lhs, rhs, lo, hi, u8::from(value < 0), rem],
    }
}

pub(super) fn parse(raw: &str) -> Option<Calculation> {
    if !(1..=30).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_uppercase() || b == b' ') {
        return None;
    }
    let words: Vec<_> = raw.split_ascii_whitespace().collect();
    let words = [
        ["WHAT", "IS"].as_slice(),
        &["HOW", "MUCH", "IS"],
        &["CALCULATE"],
    ]
    .into_iter()
    .find_map(|prefix| words.strip_prefix(prefix))
    .unwrap_or(&words);
    if let Some(words) = words.strip_prefix(&["DOUBLE"]) {
        return Some(calculate(3, number(words)?, 2));
    }
    if let Some(words) = words.strip_prefix(&["HALF", "OF"]) {
        return Some(calculate(4, number(words)?, 2));
    }
    let index = words
        .iter()
        .position(|w| matches!(*w, "PLUS" | "MINUS" | "TIMES" | "DIVIDED"))?;
    let (lhs, suffix) = words.split_at(index);
    let (op, rhs) = match suffix {
        ["PLUS", rhs @ ..] => (1, rhs),
        ["MINUS", rhs @ ..] => (2, rhs),
        ["TIMES", rhs @ ..] => (3, rhs),
        ["DIVIDED", "BY", rhs @ ..] => (4, rhs),
        _ => return None,
    };
    Some(calculate(op, number(lhs)?, number(rhs)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: u8) -> String {
        match n {
            0..=19 => SMALL[usize::from(n)].into(),
            n if n.is_multiple_of(10) => TENS[usize::from(n / 10 - 2)].into(),
            _ => format!(
                "{} {}",
                TENS[usize::from(n / 10 - 2)],
                SMALL[usize::from(n % 10)]
            ),
        }
    }

    #[test]
    fn all_ordered_pairs_and_operators_have_exact_receipts() {
        for a in 0u8..100 {
            for b in 0u8..100 {
                for (operator, op) in [("PLUS", 1), ("MINUS", 2), ("TIMES", 3), ("DIVIDED BY", 4)] {
                    let expression = format!("{} {operator} {}", words(a), words(b));
                    let actual = calculate(op, a, b);
                    if expression.len() <= 30 {
                        let parsed = parse(&expression).unwrap();
                        assert_eq!(parsed.receipt, actual.receipt, "{expression}");
                        assert_eq!(parsed.text, actual.text, "{expression}");
                    } else {
                        assert!(parse(&expression).is_none(), "{expression}");
                    }
                    let (x, y) = (u32::from(a), u32::from(b));
                    let (mag, neg, rem) = match op {
                        1 => (x + y, false, 0),
                        2 => (x.abs_diff(y), a < b, 0),
                        3 => (x * y, false, 0),
                        4 if y > 0 => {
                            let q = (1..=x).take_while(|q| q * y <= x).count() as u32;
                            (q, false, x - q * y)
                        }
                        _ => (0, false, 0),
                    };
                    assert_eq!(
                        actual.receipt,
                        [
                            op,
                            a,
                            b,
                            (mag % 256) as u8,
                            (mag / 256) as u8,
                            u8::from(neg),
                            rem as u8
                        ],
                        "{expression}"
                    );
                    if op == 4 && b == 0 {
                        assert_eq!(actual.text, "CANNOT DIVIDE BY ZERO");
                    } else {
                        let sign = if neg { "MINUS " } else { "" };
                        let suffix = if rem == 0 {
                            String::new()
                        } else {
                            format!(" R {rem}")
                        };
                        assert_eq!(actual.text, format!("{sign}{mag}{suffix}"), "{expression}");
                    }
                }
            }
        }
    }

    #[test]
    fn wrappers_unary_and_language_boundaries_are_exact() {
        for n in 0..100 {
            assert_eq!(
                parse(&format!("DOUBLE {}", words(n))).unwrap().receipt,
                calculate(3, n, 2).receipt
            );
            assert_eq!(
                parse(&format!("HALF OF {}", words(n))).unwrap().receipt,
                calculate(4, n, 2).receipt
            );
        }
        for (text, expected) in [
            (" WHAT  IS  ONE  PLUS  TWO ", "3"),
            ("HOW MUCH IS DOUBLE NINE", "18"),
            ("CALCULATE HALF OF SEVEN", "3 R 1"),
            ("WHAT IS HALF OF SIX", "3"),
        ] {
            assert_eq!(parse(text).unwrap().text, expected);
        }
        for text in [
            "",
            "   ",
            "one PLUS TWO",
            "ONE\tPLUS TWO",
            "ONE PLUS TWO?",
            "É",
            "WHAT IS CALCULATE ONE PLUS TWO",
            "HOW IS TWO TIMES TWO",
            "EIGHT BY TWO",
            "TWENTY ZERO PLUS ONE",
            "TWENTY TEN PLUS ONE",
            "ONE HUNDRED PLUS ONE",
            "ONE AND TWO PLUS THREE",
            "ONE PLUS TWO TIMES THREE",
            "HALF THREE",
            "DOUBLE",
        ] {
            assert!(parse(text).is_none(), "{text:?}");
        }
        let at_cap = format!("ONE PLUS TWO{}", " ".repeat(18));
        assert_eq!(at_cap.len(), 30);
        assert!(parse(&at_cap).is_some());
        assert!(parse(&(at_cap + " ")).is_none());
    }

    #[test]
    fn controller_examples_agree_with_the_host_contract() {
        let cases = include_str!("../../../test/assist/quick-math.tsv");
        assert!(cases.lines().count() >= 25);
        for line in cases.lines() {
            let (input, expected) = line.split_once('\t').unwrap();
            let result = parse(input);
            assert_eq!(
                result.as_ref().map_or("?", |c| c.text.as_str()),
                expected,
                "{input}"
            );
        }
    }
}
