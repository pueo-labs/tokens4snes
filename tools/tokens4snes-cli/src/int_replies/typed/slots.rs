//! Public development comparison. Requests alone determine slot proposals;
//! typed labels are consulted only after the proposal and control are frozen.
use super::{Call, observed, parse, rules};
use crate::assistant_cases::typed::Case;
use crate::sfc::{read_capped, sha256_hex};
use std::{collections::HashSet, fmt::Write, path::Path};

const MAX_REQUEST: usize = 256;
const MAX_SLOTS: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Slot {
    offset: u8,
    len: u8,
    value: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SlotError {
    Request,
    Numeral,
    Capacity,
}

// Parse raw ASCII rather than punctuation-folded text. A digit embedded in a
// word is invalid except in an isolated dice token such as 2d6. Missing,
// signed, decimal, fractional and overflowed inputs must not turn into slots.
fn decimal_slots(request: &str) -> Result<Vec<Slot>, SlotError> {
    let raw = request.as_bytes();
    if raw.len() > MAX_REQUEST || !raw.iter().all(|b| (32..=126).contains(b)) {
        return Err(SlotError::Request);
    }
    let mut slots = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if !raw[i].is_ascii_digit() {
            if matches!(raw[i], b'+' | b'/' | b'-')
                && !(i > 0
                    && raw[i - 1].is_ascii_digit()
                    && raw[i..]
                        .get(..6)
                        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(b"-sided"))
                    && raw.get(i + 6) == Some(&b' '))
            {
                return Err(SlotError::Numeral);
            }
            i += 1;
            continue;
        }
        let start = i;
        while i < raw.len() && raw[i].is_ascii_digit() {
            i += 1;
        }
        let before = start.checked_sub(1).and_then(|p| raw.get(p));
        let after = raw.get(i);
        let digit_at = |offset: usize| raw.get(offset).is_some_and(u8::is_ascii_digit);
        let dice_before = start >= 2
            && before.is_some_and(|b| b.eq_ignore_ascii_case(&b'd'))
            && digit_at(start - 2);
        let dice_after = after.is_some_and(|b| b.eq_ignore_ascii_case(&b'd')) && digit_at(i + 1);
        let word = |b: &u8| b.is_ascii_alphabetic() || *b == b'_';
        if (before.is_some_and(word) && !dice_before)
            || (after.is_some_and(word) && !dice_after)
            || (dice_before && dice_after)
            || before.is_some_and(|b| matches!(b, b'.' | b','))
            || (after.is_some_and(|b| matches!(b, b'.' | b',')) && digit_at(i + 1))
            || raw[start] == b'0'
        {
            return Err(SlotError::Numeral);
        }
        let value = request[start..i].parse().map_err(|_| SlotError::Numeral)?;
        if slots.len() == MAX_SLOTS {
            return Err(SlotError::Capacity);
        }
        slots.push(Slot {
            offset: u8::try_from(start).expect("bounded request offset"),
            len: u8::try_from(i - start).expect("bounded u16 numeral length"),
            value,
        });
    }
    Ok(slots)
}

#[derive(Clone, Copy, Debug)]
struct Proposal {
    call: Call,
    indices: [Option<u8>; 2],
}

fn candidates(slots: &[Slot]) -> Vec<Proposal> {
    let mut choices = Vec::new();
    let mut consider = |call: Call, first, second| {
        if call.validate().is_ok() {
            choices.push(Proposal {
                call,
                indices: [Some(first), second],
            });
        }
    };
    for (i, a) in slots.iter().enumerate() {
        consider(Call::Convert { metres: a.value }, i as u8, None);
        for (j, b) in slots.iter().enumerate() {
            if i == j {
                continue;
            }
            consider(
                Call::Multiply {
                    a: a.value,
                    b: b.value,
                },
                i as u8,
                Some(j as u8),
            );
            consider(
                Call::Dice {
                    count: a.value,
                    sides: b.value,
                },
                i as u8,
                Some(j as u8),
            );
        }
    }
    choices
}

// A closed schema alone is not intent. Only the exact rules router can
// authorize a proposal in this control. Require every argument to be
// independently copied in source order and no additional unbound numeral.
fn bind(route: Call, slots: &[Slot], choices: &[Proposal]) -> Option<Proposal> {
    let indices = match (route, slots.len()) {
        (Call::Convert { .. }, 1) => [Some(0), None],
        (Call::Multiply { .. } | Call::Dice { .. }, 2) => [Some(0), Some(1)],
        _ => return None,
    };
    choices
        .iter()
        .find(|choice| choice.call == route && choice.indices == indices)
        .copied()
}

/// Offline candidates by label: no call, multiply, convert, dice.
/// Slot shape and ranges establish availability only. No intent is inferred.
pub(super) fn literal_proposals(request: &str) -> [Option<Call>; 4] {
    let mut proposals = [None; 4];
    let Ok(slots) = decimal_slots(request) else {
        return proposals;
    };
    for Proposal { call, indices } in candidates(&slots) {
        let label = match (call, slots.len(), indices) {
            (Call::Multiply { .. }, 2, [Some(0), Some(1)]) => 1,
            (Call::Convert { .. }, 1, [Some(0), None]) => 2,
            (Call::Dice { .. }, 2, [Some(0), Some(1)]) => 3,
            _ => continue,
        };
        proposals[label] = Some(call);
    }
    proposals
}

#[derive(Default)]
struct Counts {
    exact: usize,
    wrong: usize,
    abstain: usize,
    false_call: usize,
}

impl Counts {
    fn score(&mut self, call: Option<Call>, case: &Case<'_>) -> &'static str {
        match (call, case.call) {
            (Some(call), Some(expected))
                if call == expected && observed(Some(call), case.start) == case.expected =>
            {
                self.exact += 1;
                "exact"
            }
            (Some(_), Some(_)) => {
                self.wrong += 1;
                "wrong"
            }
            (None, Some(_)) => {
                self.abstain += 1;
                "abstain"
            }
            (Some(_), None) => {
                self.false_call += 1;
                "false-call"
            }
            (None, None) => "no-call",
        }
    }

    fn report(&self, label: &str, supported: usize, controls: usize) -> String {
        format!(
            "{label}: exact ordered arguments and effect {}/{supported}, wrong {}/{supported}, abstain {}/{supported}, false calls {}/{controls}",
            self.exact, self.wrong, self.abstain, self.false_call
        )
    }
}

fn report(raw: &str, show: bool) -> Result<String, String> {
    let cases = parse(raw)?;
    let mut rules_only = Counts::default();
    let mut rules_and_slots = Counts::default();
    let mut families = HashSet::new();
    let (
        mut supported,
        mut copyable_input,
        mut request_errors,
        mut numeral_errors,
        mut capacity_errors,
    ) = (0, 0, 0, 0, 0);
    let (mut omitted_by_slots, mut oracle_exact, mut oracle_ambiguous, mut oracle_kind) =
        (0, 0, 0, 0);
    let mut notes = String::new();
    for case in &cases {
        families.insert(case.family);
        let rule = rules::route(case.request);
        let parsed = decimal_slots(case.request);
        let slots = match &parsed {
            Ok(slots) => {
                copyable_input += usize::from(!slots.is_empty());
                slots.as_slice()
            }
            Err(SlotError::Request) => {
                request_errors += 1;
                &[]
            }
            Err(SlotError::Numeral) => {
                numeral_errors += 1;
                &[]
            }
            Err(SlotError::Capacity) => {
                capacity_errors += 1;
                &[]
            }
        };
        let choices = candidates(slots);
        let selected = rule.and_then(|call| bind(call, slots, &choices));
        omitted_by_slots += usize::from(rule.is_some() && selected.is_none());
        let rules_result = rules_only.score(rule, case);
        let bound_result = rules_and_slots.score(selected.map(|p| p.call), case);

        // The independent reference call is unavailable to the deployed
        // router. Use it here only to report an upper bound on copy coverage.
        let oracle = case.call.map(|target| {
            let kind = std::mem::discriminant(&target);
            let bindings = choices
                .iter()
                .filter(|p| std::mem::discriminant(&p.call) == kind)
                .count();
            let exact = choices.iter().any(|p| p.call == target);
            supported += 1;
            oracle_kind += usize::from(bindings != 0);
            oracle_exact += usize::from(exact);
            oracle_ambiguous += usize::from(bindings > 1);
            (exact, bindings)
        });
        if show {
            let selection = match selected {
                Some(p) => format!("{} via {:?}", p.call, p.indices),
                None => "-".to_owned(),
            };
            let rule = rule.map_or_else(|| "-".to_owned(), |c| c.to_string());
            writeln!(notes, "{} {} rules {rules_result} {rule}; bound {bound_result} {selection}; raw slots {parsed:?}; oracle (exact, given-tool bindings) {oracle:?}", case.id, case.family).unwrap();
        }
    }
    let controls = cases.len() - supported;
    Ok(format!(
        "tool-slots-v1 host development only, no model inference or native parity\n\
         input {}\nrows {}, families {}, supported {supported}, controls {controls}\n\
         explicit decimal spans in {copyable_input}/{} requests; rejected ASCII/length {request_errors}, numeral {numeral_errors}, slot capacity {capacity_errors}\n\
         {}\n{}\nRule proposals withheld by exact slot binding {omitted_by_slots}\n\
         Oracle only, given the labeled tool: any legal binding {oracle_kind}/{supported}, exact ordered arguments available {oracle_exact}/{supported}, multiple source bindings {oracle_ambiguous}/{supported}{}",
        sha256_hex(raw.as_bytes()),
        cases.len(),
        families.len(),
        cases.len(),
        rules_only.report("Rules-only", supported, controls),
        rules_and_slots.report("Rules plus exact slot binding", supported, controls),
        if notes.is_empty() {
            String::new()
        } else {
            format!("\n{}", notes.trim_end())
        },
    ))
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let mut seen = HashSet::new();
    let mut args = args.iter().skip(1);
    let mut file = None;
    while let Some(arg) = args.next() {
        if !seen.insert(arg.as_str()) {
            return Err(format!("duplicate {arg}"));
        }
        match arg.as_str() {
            "--show" | "--json" => {}
            "--probes" => {
                file = Some(
                    args.next()
                        .filter(|v| !v.is_empty() && !v.starts_with("--"))
                        .ok_or("missing --probes file")?,
                );
            }
            _ => return Err(format!("unexpected tool-slots option {arg}")),
        }
    }
    let bytes = read_capped(
        Path::new(file.ok_or("tool-slots requires --probes FILE")?),
        4 << 20,
    )?;
    report(
        std::str::from_utf8(&bytes).map_err(|_| "invalid UTF-8 in probes")?,
        seen.contains("--show"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_proposals_only_copy_ordered_explicit_slots_within_range() {
        assert_eq!(
            literal_proposals("Divide 3 by 8."),
            [
                None,
                Some(Call::Multiply { a: 3, b: 8 }),
                None,
                Some(Call::Dice { count: 3, sides: 8 }),
            ]
        );
        assert_eq!(
            literal_proposals("37 x 2"),
            [None, Some(Call::Multiply { a: 37, b: 2 }), None, None]
        );
        assert_eq!(
            literal_proposals("Roll 2d100."),
            [
                None,
                None,
                None,
                Some(Call::Dice {
                    count: 2,
                    sides: 100
                })
            ]
        );
        assert_eq!(
            literal_proposals("Roll a 20-sided die."),
            [None, None, Some(Call::Convert { metres: 20 }), None]
        );
        for request in ["No numbers", "601", "2 3 4", "02 3", "2.5 3"] {
            assert_eq!(literal_proposals(request), [None; 4], "{request}");
        }
    }

    #[test]
    fn slots_preserve_order_offsets_values_and_repeated_arguments() {
        let request = "Please roll 2D20.";
        let slots = decimal_slots(request).unwrap();
        assert_eq!(
            slots,
            [
                Slot {
                    offset: 12,
                    len: 1,
                    value: 2
                },
                Slot {
                    offset: 14,
                    len: 2,
                    value: 20
                },
            ]
        );
        let choices = candidates(&slots);
        let call = rules::route(request).unwrap();
        assert_eq!(
            bind(call, &slots, &choices).unwrap().call,
            Call::Dice {
                count: 2,
                sides: 20
            }
        );

        let request = "Multiply 7 by 7.";
        let slots = decimal_slots(request).unwrap();
        let choices = candidates(&slots);
        let selected = bind(rules::route(request).unwrap(), &slots, &choices).unwrap();
        assert_eq!(selected.indices, [Some(0), Some(1)]);
        assert_eq!(
            choices.iter().filter(|p| p.call == selected.call).count(),
            2
        );
    }

    #[test]
    fn malformed_literals_and_oversize_inputs_cannot_supply_bindings() {
        for request in [
            "roll 2d6d8",
            "roll x2d6",
            "x31",
            "part_31",
            "multiply -2 by 3",
            "multiply - 2 by 3",
            "multiply +2 by 3",
            "multiply 2.5 by 3",
            "convert .5 m to cm",
            "convert 2,000 m to cm",
            "multiply 1/2 by 3",
            "multiply 01 by 3",
            "multiply 65536 by 3",
        ] {
            assert_eq!(decimal_slots(request), Err(SlotError::Numeral), "{request}");
        }
        assert_eq!(decimal_slots("roll １d６"), Err(SlotError::Request));
        assert_eq!(decimal_slots(&" ".repeat(257)), Err(SlotError::Request));
        assert_eq!(decimal_slots("1 2 3 4 5"), Err(SlotError::Capacity));
        assert_eq!(candidates(&decimal_slots("2 3 4 5").unwrap()).len(), 28);
        let boundary = format!("{}9", " ".repeat(255));
        assert_eq!(decimal_slots(&boundary).unwrap()[0].offset, 255);
    }

    #[test]
    fn oracle_membership_cannot_authorize_a_guess() {
        let input = concat!(
            "a\tproduct\t37 times 12?\tmultiply(a=37, b=12)\t9\t444\t9\n",
            "b\tconversion\tHow many cm in five m?\tconvert(metres=5)\t9\t500\t9\n",
            "c\tunsupported\tDivide 3 by 8.\t-\t0\t-\t0\n",
            "d\tdice\tRoll 2d6.\tdice(count=2, sides=6)\t1\t12\t23040\n",
            "e\timplicit\tThree groups of 5?\tmultiply(a=3, b=5)\t9\t15\t9\n",
            "f\tunknown\tWhat is the sum of 2 3 4?\t-\t9\t-\t9\n",
        );
        let got = report(input, true).unwrap();
        assert!(got.contains("Rules-only: exact ordered arguments and effect 3/4, wrong 0/4, abstain 1/4, false calls 0/2"), "{got}");
        assert!(got.contains("Rules plus exact slot binding: exact ordered arguments and effect 2/4, wrong 0/4, abstain 2/4, false calls 0/2"), "{got}");
        assert!(
            got.contains("exact ordered arguments available 2/4, multiple source bindings 2/4"),
            "{got}"
        );
        assert!(
            got.contains("c unsupported rules no-call -; bound no-call -"),
            "{got}"
        );
        assert!(report(&input.replace("\t444\t", "\t445\t"), false).is_err());
    }
}
