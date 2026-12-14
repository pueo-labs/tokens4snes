//! Synthetic request variants derived solely from the verified training rows.

use super::family;
use crate::assistant_cases::{norm_turn, typed::recover};
use std::collections::{BTreeSet, HashMap};

type Template = fn(u16, u16) -> String;
const PER_CLASS: usize = 3;

const MULTIPLY: &[Template] = &[
    |a, b| format!("What would {a} groups of {b} give altogether?"),
    |a, b| format!("If there are {a} boxes with {b} cups in each, how many cups is that?"),
    |a, b| format!("How much is {a} multiplied by {b}?"),
    |a, b| format!("I need the total for {a} rows of {b} seats each."),
    |a, b| format!("Scale {a} up by a factor of {b}, please."),
    |a, b| format!("Could you work out {a} x {b}?"),
    |a, b| format!("There are {a} bags and each holds {b} marbles. Get the total."),
    |a, b| format!("How many items are in {a} lots of {b}?"),
    |a, b| format!("Each of {a} people bought {b} tickets. What is the total ticket count?"),
    |a, b| format!("Please multiply {a} by {b}."),
];

const NOT_MULTIPLY: &[Template] = &[
    |a, b| format!("Add {a} and {b}; I don't need the product."),
    |a, b| format!("Subtract {b} from {a} instead of multiplying."),
    |a, b| format!("Do not multiply {a} by {b}. Which factor is larger?"),
    |a, b| format!("Take the remainder when dividing {a} by {b}."),
    |a, b| format!("I wrote {a} times {b} already. What does the word times mean?"),
    |a, b| format!("If I say multiply {a} by {b}, can you explain the method without doing it?"),
    |a, b| format!("Divide the product of {a} and {b} by their sum."),
    |a, b| format!("I have {a} socks and {b} shoes. Compare the counts for me."),
    |a, b| format!("Don't calculate {a} x {b}; write those factors in words."),
    |a, b| format!("I meant {a} plus {b}, even though my notes say multiply."),
];

const CONVERT: &[Template] = &[
    |m, _| format!("My ribbon measures {m} metres. What is its length in centimetres?"),
    |m, _| format!("Please express {m} meters as centimeters."),
    |m, _| format!("I measured {m} m. Give me the same distance in cm."),
    |m, _| format!("How much is {m} metres in cm?"),
    |m, _| format!("Change a length of {m} meters into centimeters."),
    |m, _| format!("I need {m}m written in centimetres for the drawing."),
    |m, _| format!("Give the centimetre equivalent of {m} metres."),
    |m, _| format!("How many centimetres would cover a track {m} meters long?"),
    |m, _| format!("Could you convert {m} metres into cm?"),
    |m, _| format!("Rewrite my measurement of {m} metres using centimeters."),
];

const NOT_CONVERT: &[Template] = &[
    |m, _| format!("Convert {m} centimetres into metres, please."),
    |m, _| format!("Could you put {m} metres into millimetres?"),
    |m, _| format!("Don't convert {m} metres to cm; keep it in metres."),
    |m, _| format!("Explain how to convert {m} m to cm without giving the converted value."),
    |m, _| format!("I have {m} km. How many centimetres is that?"),
    |m, _| format!("Write {m} in cm; I haven't decided what the original unit is."),
    |m, _| format!("On my sketch it says {m} cm. How much is that in meters?"),
    |m, _| format!("Should I use m or cm on the label for a {m}-metre cable?"),
    |m, _| format!("Convert {m} metres, but ask me which unit I want first."),
    |m, _| format!("Leave my {m}m measurement as it is. What does cm stand for?"),
];

const DICE: &[Template] = &[
    |n, s| format!("Throw {n} dice that each have {s} sides and add the faces."),
    |n, s| format!("Give me a fresh roll of {n} dice, each with {s} faces."),
    |n, s| format!("Could you roll {n} dice with {s} sides for our game?"),
    |n, s| format!("I need the sum of a new {n}d{s} roll."),
    |n, s| format!("Make a roll with {n} dice of {s} sides each."),
    |n, s| format!("Please roll {n} {s}-sided dice."),
    |n, s| format!("For this turn, toss {n} dice with {s} faces apiece."),
    |n, s| format!("Let's roll {n} dice, all with {s} sides, and total them."),
    |n, s| format!("Simulate one roll of {n} dice with {s} possible faces per die."),
    |n, s| format!("Can you get a random total from {n} dice with {s} sides each?"),
];

const NOT_DICE: &[Template] = &[
    |n, s| format!("What is the highest possible total on {n}d{s}, without rolling?"),
    |n, s| format!("Do not roll my {n} {s}-sided dice. Tell me their average."),
    |n, s| format!("When I roll {n}d{s}, what is the probability all faces match?"),
    |n, s| format!("Can you tell me what I rolled yesterday with {n} {s}-sided dice?"),
    |n, s| format!("Roll {n} dice with {s} faces only after I say go."),
    |n, s| format!("I am labeling {n} dice with {s} sides each; what does the word dice mean?"),
    |n, s| format!("Repeat the notation {n}d{s} without rolling the dice."),
    |n, s| format!("How many outcomes are possible if I roll {n} dice with {s} sides each?"),
    |n, s| format!("Do not roll {n}d{s}; do you think I own that many dice?"),
    |n, s| format!("For my set of {n} {s}-sided dice, tell me where to draw the numbers."),
];

fn hash(mut key: u64) -> u64 {
    key = (key ^ (key >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    key = (key ^ (key >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    key ^ (key >> 31)
}

pub(super) fn expand(train: &[(String, u8)]) -> Result<Vec<(String, u8)>, String> {
    let mut seen = HashMap::new();
    let mut families = BTreeSet::new();
    for (text, label) in train {
        if seen
            .insert(norm_turn(text), *label)
            .is_some_and(|prior| prior != *label)
        {
            return Err("conflicting labels for the same normalized training request".into());
        }
        if *label != 0 {
            let key = family(recover(text)?);
            if key.0 != *label {
                return Err("training label disagrees with recovered tool family".into());
            }
            families.insert(key);
        }
    }
    let mut out = train.to_vec();
    for (label, a, b) in families {
        let (positive, negative) = match label {
            1 => (MULTIPLY, NOT_MULTIPLY),
            2 => (CONVERT, NOT_CONVERT),
            3 => (DICE, NOT_DICE),
            _ => unreachable!("family derives from validated call variants"),
        };
        let key = (u64::from(label) << 32) | (u64::from(a) << 16) | u64::from(b);
        let (a, b) = if label == 1 && hash(key) & 1 == 0 {
            (b, a)
        } else {
            (a, b)
        };
        for (label, templates) in [(label, positive), (0, negative)] {
            let order = hash(key ^ u64::from(label).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let start = (order % templates.len() as u64) as usize;
            let mut added = 0;
            for template in templates.iter().cycle().skip(start).take(templates.len()) {
                let text = template(a, b);
                let normalized = norm_turn(&text);
                if let std::collections::hash_map::Entry::Vacant(entry) = seen.entry(normalized) {
                    entry.insert(label);
                    out.push((text, label));
                    added += 1;
                    if added == PER_CLASS {
                        break;
                    }
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant_cases::typed::questions;
    use crate::assistant_tools::Call;
    use std::collections::HashSet;

    #[test]
    fn expands_only_distinct_positive_families_with_balanced_labels() {
        let input = [
            ("What is 19 times 13?".to_owned(), 1),
            ("Find the product of 13 and 19.".to_owned(), 1),
            ("Convert 317 m to cm.".to_owned(), 2),
            ("Roll 3d47.".to_owned(), 3),
            ("Add 23 and 16.".to_owned(), 0),
        ];
        let out = expand(&input).unwrap();
        assert_eq!(out, expand(&input).unwrap());
        assert_eq!(&out[..input.len()], &input);
        let mut counts = [0; 4];
        let mut seen = HashSet::new();
        for (text, label) in &out {
            assert!(!text.is_empty() && text.len() <= 256);
            assert!(text.bytes().all(|byte| (32..=126).contains(&byte)));
            assert!(seen.insert(norm_turn(text)), "{text}");
            counts[usize::from(*label)] += 1;
        }
        assert_eq!(counts, [10, 5, 4, 4]);
        for (text, label) in &out[input.len()..] {
            let text = norm_turn(text);
            let operands: Vec<_> = match *label {
                1 => vec!["13", "19"],
                2 => vec!["317"],
                3 => vec!["3", "47"],
                _ => continue,
            };
            assert!(
                operands.iter().all(|operand| text.contains(operand)),
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_conflicting_original_labels_and_skips_existing_variants() {
        let base = questions(Call::Multiply { a: 13, b: 19 })[0].clone();
        assert!(expand(&[(base.clone(), 2)]).is_err());
        assert!(expand(&[(base.clone(), 1), (base.clone(), 0)]).is_err());
        let initial = expand(&[(base.clone(), 1)]).unwrap();
        let variant = initial[1].0.to_ascii_uppercase();
        let out = expand(&[(base, 1), (variant, 0)]).unwrap();
        assert_eq!(out.len(), 8);
        assert_eq!(out[1].1, 0);
        assert_eq!(
            out.iter()
                .map(|(text, _)| norm_turn(text))
                .collect::<HashSet<_>>()
                .len(),
            out.len()
        );
    }
}
