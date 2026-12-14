//! Bind operands only after a proposed intent. Every grammar consumes the
//! request, so unrelated operands and competing instructions cause abstention.

use crate::assistant_tools::Call;
use crate::int_replies::typed::rules::number;

const METRES: &[&str] = &["m", "metre", "metres", "meter", "meters"];
const CENTIMETRES: &[&str] = &[
    "cm",
    "centimetre",
    "centimetres",
    "centimeter",
    "centimeters",
];

pub(super) fn bind(request: &str, intent: u8) -> Option<Call> {
    if request.len() > 256 || !request.bytes().all(|byte| (32..=126).contains(&byte)) {
        return None;
    }
    let lower = request.to_ascii_lowercase();
    let words = lower.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let body = words.strip_suffix(['?', '!', '.']).unwrap_or(&words);
    let body = strip_prefix(body, &["please ", "can you ", "could you ", "would you "]);
    let body = strip_prefix(body, &["please "]);
    let body = body.strip_suffix(" please").unwrap_or(body);
    let call = match intent {
        1 => multiply(body)?,
        2 => convert(body)?,
        3 => dice(body)?,
        _ => return None,
    };
    call.validate().ok()?;
    Some(call)
}

fn strip_prefix<'a>(text: &'a str, prefixes: &[&str]) -> &'a str {
    prefixes
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text)
}

fn split_at_any<'a>(text: &'a str, separators: &[&str]) -> Option<(&'a str, &'a str)> {
    separators
        .iter()
        .find_map(|separator| text.split_once(separator))
}

fn multiply(text: &str) -> Option<Call> {
    let text = strip_prefix(
        text,
        &["what is ", "what's ", "compute ", "calculate ", "find "],
    );
    let (left, right) = if let Some(operands) = text.strip_prefix("multiply ") {
        operands.split_once(" by ")?
    } else if let Some(operands) = text
        .strip_prefix("the product of ")
        .or_else(|| text.strip_prefix("product of "))
    {
        operands.split_once(" and ")?
    } else if let Some(operands) = split_at_any(text, &[" times ", " multiplied by ", " x ", " * "])
    {
        operands
    } else {
        let (left, right) = text.split_once(['x', '*'])?;
        let (left, right) = (left.trim(), right.trim());
        if !(left
            .bytes()
            .chain(right.bytes())
            .all(|byte| byte.is_ascii_digit()))
        {
            return None;
        }
        (left, right)
    };
    Some(Call::Multiply {
        a: number(left)?,
        b: number(right)?,
    })
}

fn convert(text: &str) -> Option<Call> {
    let length = if let Some(question) = text.strip_prefix("how many ") {
        let (unit, rest) = question.split_once(' ')?;
        if !CENTIMETRES.contains(&unit) {
            return None;
        }
        ["in ", "are in ", "make up "]
            .iter()
            .find_map(|prefix| rest.strip_prefix(prefix))?
    } else {
        let text = strip_prefix(text, &["convert ", "express ", "what is ", "what's "]);
        let (source, target) = split_at_any(text, &[" to ", " into ", " in ", " as "])?;
        if !CENTIMETRES.contains(&target) {
            return None;
        }
        source
    };
    let value = length
        .rsplit_once(' ')
        .filter(|(_, unit)| METRES.contains(unit))
        .map(|(value, _)| value)
        .or_else(|| {
            let value = length.strip_suffix('m')?;
            value
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then_some(value)
        })?;
    Some(Call::Convert {
        metres: number(value)?,
    })
}

fn dice(text: &str) -> Option<Call> {
    let operands = text.strip_prefix("roll ")?;
    let operands = operands
        .strip_suffix(" and give the total")
        .unwrap_or(operands);
    let (count, sides) = if let Some((count, sides)) = operands.split_once('d')
        && count
            .bytes()
            .chain(sides.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        (count, sides)
    } else if let Some(values) = strip_dice_suffix(operands, &["-sided die", " sided die"]) {
        (
            "one",
            values
                .strip_prefix("a ")
                .or_else(|| values.strip_prefix("one "))?,
        )
    } else if let Some(values) = strip_dice_suffix(operands, &["-sided dice", " sided dice"]) {
        values.split_once(' ')?
    } else {
        let (count, rest) = operands.split_once(" dice with ")?;
        (count, strip_dice_suffix(rest, &[" sides each", " sides"])?)
    };
    Some(Call::Dice {
        count: number(count)?,
        sides: number(sides)?,
    })
}

fn strip_dice_suffix<'a>(text: &'a str, suffixes: &[&str]) -> Option<&'a str> {
    suffixes.iter().find_map(|suffix| text.strip_suffix(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_only_the_proposed_intent_with_ordered_exact_operands() {
        for (intent, text, call) in [
            (
                1,
                "Could you multiply Ninety-nine by twenty one please?",
                Call::Multiply { a: 99, b: 21 },
            ),
            (1, "7x82", Call::Multiply { a: 7, b: 82 }),
            (
                1,
                "Find the product of 5 and nineteen.",
                Call::Multiply { a: 5, b: 19 },
            ),
            (
                2,
                "How many centimetres are in forty-two metres?",
                Call::Convert { metres: 42 },
            ),
            (
                2,
                "Express 600m as centimeters.",
                Call::Convert { metres: 600 },
            ),
            (
                3,
                "Roll 10D100!",
                Call::Dice {
                    count: 10,
                    sides: 100,
                },
            ),
            (
                3,
                "Roll two dice with twenty-eight sides each",
                Call::Dice {
                    count: 2,
                    sides: 28,
                },
            ),
            (
                3,
                "Roll a ninety-nine-sided die",
                Call::Dice {
                    count: 1,
                    sides: 99,
                },
            ),
        ] {
            assert_eq!(bind(text, intent), Some(call), "{text}");
            for wrong in (0..=4).filter(|&other| other != intent) {
                assert_eq!(bind(text, wrong), None, "{text}");
            }
        }
    }

    #[test]
    fn abstains_on_refusal_missing_or_malformed_operands_and_ambiguous_intent() {
        for (intent, text) in [
            (1, "Please do not multiply 4 by 7"),
            (1, "Multiply 4 by 7 but don't calculate it"),
            (1, "4 and 7"),
            (1, "4 divided by 7"),
            (1, "Multiply 4 by 7 and 2"),
            (1, "Multiply -4 by 7"),
            (1, "Multiply four by plus seven"),
            (1, "Multiply 4 by 07"),
            (1, "Multiply 4 by 7.5"),
            (1, "Multiply 4 by 7.."),
            (1, "Multiply 4 by 7/2"),
            (1, "Multiply 4 by 100"),
            (1, "Multiply four by"),
            (2, "Convert 4 cm to m"),
            (2, "Convert 4 to cm"),
            (2, "Convert 4 metres"),
            (2, "Convert 4 metres to cm or km"),
            (2, "Convert 4.5 metres to cm"),
            (2, "Convert 601m to cm"),
            (2, "How many cm in 4 metres and 5 metres?"),
            (3, "Roll -2d6"),
            (3, "Roll 2d6+1"),
            (3, "Roll d6"),
            (3, "Roll 0d6"),
            (3, "Roll 11d6"),
            (3, "Roll 2d101"),
            (3, "Roll 2d1"),
            (3, "Roll 3 six-sided dice and 2 more"),
            (3, "Roll six dice"),
            (3, "Roll two dice with six sides, then do not roll"),
        ] {
            assert_eq!(bind(text, intent), None, "{text}");
        }
    }
}
