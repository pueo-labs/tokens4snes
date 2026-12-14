//! Pure reference for the assistant's bounded native tool calls.

use std::{fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Multiply { a: u16, b: u16 },
    Convert { metres: u16 },
    Dice { count: u16, sides: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) value: u16,
    pub(crate) rng: u16,
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Multiply { a, b } => write!(f, "multiply(a={a}, b={b})"),
            Self::Convert { metres } => write!(f, "convert(metres={metres})"),
            Self::Dice { count, sides } => write!(f, "dice(count={count}, sides={sides})"),
        }
    }
}

impl FromStr for Call {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || "expected a canonical multiply, convert or dice call".to_owned();
        let body = text.strip_suffix(')').ok_or_else(invalid)?;
        let parse = |field: &str| {
            if field.starts_with('0') || !field.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid());
            }
            field.parse::<u16>().map_err(|_| invalid())
        };
        let call = if let Some(args) = body.strip_prefix("multiply(a=") {
            let (a, b) = args.split_once(", b=").ok_or_else(invalid)?;
            Self::Multiply {
                a: parse(a)?,
                b: parse(b)?,
            }
        } else if let Some(metres) = body.strip_prefix("convert(metres=") {
            Self::Convert {
                metres: parse(metres)?,
            }
        } else if let Some(args) = body.strip_prefix("dice(count=") {
            let (count, sides) = args.split_once(", sides=").ok_or_else(invalid)?;
            Self::Dice {
                count: parse(count)?,
                sides: parse(sides)?,
            }
        } else {
            return Err(invalid());
        };
        call.validate()?;
        Ok(call)
    }
}

impl Call {
    pub(crate) fn validate(self) -> Result<(), String> {
        let detail = match self {
            Self::Multiply { a, b } if !(1..=99).contains(&a) || !(1..=99).contains(&b) => {
                "multiply requires a and b in 1..=99"
            }
            Self::Convert { metres } if !(1..=600).contains(&metres) => {
                "convert requires metres in 1..=600"
            }
            Self::Dice { count, sides }
                if !(1..=10).contains(&count) || !(2..=100).contains(&sides) =>
            {
                "dice requires count in 1..=10 and sides in 2..=100"
            }
            _ => return Ok(()),
        };
        Err(detail.to_owned())
    }

    pub(crate) fn execute(self, mut rng: u16) -> Result<Outcome, String> {
        self.validate()?;
        let value = match self {
            Self::Multiply { a, b } => a * b,
            Self::Convert { metres } => metres * 100,
            Self::Dice { count, sides } => {
                if rng == 0 {
                    return Err("dice requires a nonzero LFSR state".into());
                }
                // The LFSR visits each of the 65,535 nonzero states. Shift
                // their labels to zero and accept a whole number of periods.
                let limit = u16::MAX - u16::MAX % sides;
                let mut total = 0;
                for _ in 0..count {
                    loop {
                        rng = (rng >> 1) ^ if rng & 1 != 0 { 0xB400 } else { 0 };
                        let draw = rng - 1;
                        if draw < limit {
                            total += draw % sides + 1;
                            break;
                        }
                    }
                }
                total
            }
        };
        Ok(Outcome { value, rng })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_endpoints_round_trip_without_advancing_state() {
        for (text, value) in [
            ("multiply(a=37, b=12)", 444),
            ("multiply(a=1, b=1)", 1),
            ("multiply(a=99, b=99)", 9801),
            ("convert(metres=5)", 500),
            ("convert(metres=1)", 100),
            ("convert(metres=600)", 60000),
        ] {
            let call: Call = text.parse().unwrap();
            assert_eq!(call.to_string(), text);
            for rng in [0, 1, u16::MAX] {
                assert_eq!(call.execute(rng), Ok(Outcome { value, rng }));
            }
        }
    }

    #[test]
    fn dice_known_answers_include_a_rejected_draw_and_replay() {
        for (text, seed, value, rng) in [
            ("dice(count=2, sides=6)", 1, 12, 0x5A00),
            ("dice(count=3, sides=20)", 0xACE1, 24, 0x389C),
            // $97FF steps first to $FFFF, above the $FFDC acceptance limit.
            ("dice(count=1, sides=100)", 0x97FF, 23, 0xCBFF),
            ("dice(count=10, sides=100)", 0xFFFF, 392, 0xD809),
            ("dice(count=1, sides=2)", 2, 1, 1),
        ] {
            let call: Call = text.parse().unwrap();
            assert_eq!(call.to_string(), text);
            assert_eq!(call.execute(seed), Ok(Outcome { value, rng }));
            assert_eq!(call.execute(seed), call.execute(seed));
            assert!(call.execute(0).is_err());
        }
        let call = Call::Dice { count: 1, sides: 6 };
        let first = call.execute(1).unwrap();
        let second = call.execute(first.rng).unwrap();
        assert_eq!(
            Call::Dice { count: 2, sides: 6 }.execute(1),
            Ok(Outcome {
                value: first.value + second.value,
                rng: second.rng,
            })
        );
    }

    #[test]
    fn malformed_and_out_of_domain_calls_are_rejected() {
        for text in [
            "",
            "Multiply(a=37, b=12)",
            "multiply(a=37,b=12)",
            "multiply(b=12, a=37)",
            "multiply(a=37, b=12))",
            "multiply(a=37, b=12) ",
            "multiply(a=+37, b=12)",
            "multiply(a=３７, b=12)",
            "multiply(a=-37, b=12)",
            "multiply(a=100, b=12)",
            "multiply(a=37, b=0)",
            "convert(metres=05)",
            "convert(metres=601)",
            "convert(metres=65536)",
            "convert(metres=)",
            "dice(count=11, sides=6)",
            "dice(count=2, sides=1)",
            "dice(count=2, sides=101)",
            "dice(count=2, sides=6)\n",
        ] {
            assert!(text.parse::<Call>().is_err(), "{text:?}");
        }
        for call in [
            Call::Multiply { a: 0, b: 1 },
            Call::Multiply { a: 1, b: 100 },
            Call::Convert { metres: 0 },
            Call::Convert { metres: 601 },
            Call::Dice { count: 0, sides: 6 },
            Call::Dice {
                count: 11,
                sides: 6,
            },
            Call::Dice { count: 2, sides: 1 },
            Call::Dice {
                count: 2,
                sides: 101,
            },
        ] {
            assert!(call.execute(1).is_err(), "{call:?}");
        }
    }
}
