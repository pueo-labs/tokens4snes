//! Reset-path register hygiene (issue #16).
//!
//! Power-on leaves the window, color-math, mosaic and SETINI registers
//! undefined on a console. Emulators zero them. A reset path that turns the
//! display on before writing every one of them can show stray windows,
//! tinted color math, mosaic blocks or interlace on real hardware.
//!
//! This is a static walk, not an execution trace. It starts at the reset
//! vector with M and X 8-bit and follows instructions through branches (both
//! ways), `JMP`, `JML`, `BRA`, `BRL`, `JSR` and `JSL` (with their returns).
//! For each program point it keeps the set of required registers written on
//! every path that reaches it. A store to `$2100` whose value is not a known
//! `LDA #`, `LDX #` or `LDY #` with bit 7 set turns the display on, and the
//! set at that store must be complete. The walk does not continue past it.
//! An indirect jump, code outside ROM, `RTI`, `STP`, `BRK` and `COP` end a
//! path. Absolute stores count when the data bank is a system bank or is not
//! known; long stores count in system banks. Direct-page and indexed stores
//! count only at their base address when absolute, and direct-page stores do
//! not count. A path the walk cannot finish within its budget is reported as
//! not checked.

use std::collections::HashMap;

use super::{RomMap, apply_width, bus_of_file_map, op_len};

/// Registers every reset must write before the display turns on.
pub(super) const REQUIRED: [(u16, &str); 16] = [
    (0x2106, "MOSAIC"),
    (0x2123, "W12SEL"),
    (0x2124, "W34SEL"),
    (0x2125, "WOBJSEL"),
    (0x2126, "WH0"),
    (0x2127, "WH1"),
    (0x2128, "WH2"),
    (0x2129, "WH3"),
    (0x212A, "WBGLOG"),
    (0x212B, "WOBJLOG"),
    (0x212E, "TMW"),
    (0x212F, "TSW"),
    (0x2130, "CGWSEL"),
    (0x2131, "CGADSUB"),
    (0x2132, "COLDATA"),
    (0x2133, "SETINI"),
];
const STATE_BUDGET: usize = 400_000;
const CALL_DEPTH: usize = 12;

fn bit(addr: u16) -> u16 {
    REQUIRED
        .iter()
        .position(|&(a, _)| a == addr)
        .map_or(0, |i| 1 << i)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    at: usize,
    m16: bool,
    x16: bool,
    pbr: u8,
    calls: Vec<(usize, u8, usize)>,
    flags: Vec<(bool, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Facts {
    written: u16,
    a: Option<u8>,
    x: Option<u8>,
    y: Option<u8>,
    dbr: Option<u8>,
    pushed: Option<u8>,
    word: Option<u16>,
    d: Option<u16>,
}

impl Facts {
    fn meet(self, other: Self) -> Self {
        let same = |a: Option<u8>, b: Option<u8>| if a == b { a } else { None };
        Self {
            written: self.written & other.written,
            a: same(self.a, other.a),
            x: same(self.x, other.x),
            y: same(self.y, other.y),
            dbr: same(self.dbr, other.dbr),
            pushed: same(self.pushed, other.pushed),
            word: if self.word == other.word { self.word } else { None },
            d: if self.d == other.d { self.d } else { None },
        }
    }
}

pub(super) enum Outcome {
    Proven,
    NotChecked(String),
}

fn addr_of(map: RomMap, pbr: u8, off: usize) -> u16 {
    if map != RomMap::LoRom && pbr & 0x40 != 0 {
        (off & 0xFFFF) as u16
    } else {
        0x8000 | (off & 0x7FFF) as u16
    }
}

/// Opcodes that leave the accumulator byte unchanged.
fn keeps_a(op: u8) -> bool {
    matches!(
        op,
        0x08 | 0x0B | 0x18 | 0x28 | 0x38 | 0x48 | 0x4B | 0x58 | 0x5A | 0x78 | 0x8B | 0x88 | 0x8C
            | 0x8D | 0x8E | 0x8F | 0x9A | 0x9C | 0x9D | 0x9E | 0x9F | 0x99 | 0x84 | 0x85 | 0x86
            | 0x64 | 0x74 | 0x94 | 0x95 | 0x96 | 0xA0 | 0xA2 | 0xAA | 0xA8 | 0xAB | 0xC2 | 0xE2
            | 0xC8 | 0xCA | 0xD8 | 0xDA | 0xE8 | 0xEA | 0xF8 | 0xFA | 0x7A | 0xFB | 0xCB | 0x1B
            | 0x5B | 0xBA | 0x9B | 0xBB | 0xC0 | 0xE0 | 0xC9 | 0x89 | 0x24 | 0x2C
    )
}

fn store_value(op: u8, f: &Facts) -> Option<u8> {
    match op {
        0x8D | 0x8F | 0x85 => f.a,
        0x8E | 0x86 => f.x,
        0x8C | 0x84 => f.y,
        0x9C | 0x64 => Some(0),
        _ => None,
    }
}

/// Walk the reset path and prove that each display-on store follows writes
/// to every register in `REQUIRED`.
pub(super) fn check(rom: &[u8], map: RomMap, reset: u16) -> Result<Outcome, String> {
    let Some(start) = map.file_of(rom.len(), 0, reset) else {
        return Ok(Outcome::NotChecked("reset vector is outside ROM".into()));
    };
    let first = Key { at: start, m16: false, x16: false, pbr: 0, calls: Vec::new(), flags: Vec::new() };
    let seed = Facts { written: 0, a: None, x: None, y: None, dbr: Some(0), pushed: None, word: None, d: Some(0) };
    let mut known: HashMap<Key, Facts> = HashMap::new();
    let mut work = vec![(first, seed)];
    let mut visits = 0usize;
    while let Some((key, incoming)) = work.pop() {
        let facts = match known.get(&key) {
            Some(&old) => {
                let merged = old.meet(incoming);
                if merged == old {
                    continue;
                }
                merged
            }
            None => incoming,
        };
        known.insert(key.clone(), facts);
        visits += 1;
        if visits > STATE_BUDGET {
            return Ok(Outcome::NotChecked(format!(
                "display init walk stopped after {STATE_BUDGET} reset-path states"
            )));
        }
        let i = key.at;
        let Some(&op) = rom.get(i) else { continue };
        let len = op_len(op, key.m16, key.x16);
        if i + len > rom.len() {
            continue;
        }
        let operand16 = || u16::from_le_bytes([rom[i + 1], rom[i + 2]]);
        let mut next = facts;
        let mut m16 = key.m16;
        let mut x16 = key.x16;

        // Register stores.
        let wide = match op {
            0x8C | 0x8E => x16,
            _ => m16,
        };
        let target = match op {
            0x8C | 0x8D | 0x8E | 0x9C | 0x9D | 0x9E | 0x99 => {
                let system = facts.dbr.is_none_or(|b| b & 0x40 == 0);
                system.then(operand16)
            }
            0x8F | 0x9F => (rom[i + 3] & 0x40 == 0).then(operand16),
            0x84 | 0x85 | 0x86 | 0x64 | 0x94 | 0x95 | 0x96 | 0x74 => {
                facts.d.map(|d| d.wrapping_add(u16::from(rom[i + 1])))
            }
            _ => None,
        };
        if let Some(addr) = target {
            let indexed = matches!(op, 0x9D | 0x9E | 0x99 | 0x9F | 0x94 | 0x95 | 0x96 | 0x74);
            if addr == 0x2100 && !indexed {
                let blank = store_value(op, &facts).is_some_and(|v| v & 0x80 != 0);
                if !blank {
                    let missing: Vec<&str> = REQUIRED
                        .iter()
                        .enumerate()
                        .filter(|&(n, _)| facts.written & (1 << n) == 0)
                        .map(|(_, &(_, name))| name)
                        .collect();
                    if !missing.is_empty() {
                        return Err(format!(
                            "reset path turns the display on at {} before writing {}; clear the window, color-math, mosaic and SETINI registers first",
                            bus_of_file_map(map, i),
                            missing.join(", ")
                        ));
                    }
                    continue;
                }
            }
            next.written |= bit(addr);
            if wide {
                next.written |= bit(addr.wrapping_add(1));
            }
        }

        // Accumulator, index and data bank facts.
        next.a = match op {
            0xA9 => Some(rom[i + 1]),
            _ if keeps_a(op) => facts.a,
            _ => None,
        };
        next.x = match op {
            0xA2 => Some(rom[i + 1]),
            0xAA => facts.a,
            _ if matches!(op, 0x8E | 0x86 | 0x96 | 0xE0) || writes_store(op) => facts.x,
            _ => None,
        };
        next.y = match op {
            0xA0 => Some(rom[i + 1]),
            0xA8 => facts.a,
            _ if matches!(op, 0x8C | 0x84 | 0x94 | 0xC0) || writes_store(op) => facts.y,
            _ => None,
        };
        next.pushed = match op {
            0x4B => Some(key.pbr),
            0x8B => facts.dbr,
            0x48 => facts.a,
            _ => None,
        };
        next.word = match op {
            0xA9 if m16 => Some(operand16()),
            _ if keeps_a(op) => facts.word,
            _ => None,
        };
        next.d = match op {
            0x5B => facts.word,
            0x2B => None,
            _ => facts.d,
        };
        next.dbr = match op {
            0xAB => facts.pushed,
            0x44 | 0x54 => Some(rom[i + 1]),
            _ => facts.dbr,
        };
        if matches!(op, 0xC2 | 0xE2) {
            apply_width(op, rom[i + 1], &mut m16, &mut x16);
        }

        let mut flags = key.flags.clone();
        let mut calls = key.calls.clone();
        let fall = i + len;
        let mut go = |at: usize, pbr: u8, m16: bool, x16: bool, calls: Vec<(usize, u8, usize)>, flags: Vec<(bool, bool)>, f: Facts| {
            work.push((Key { at, m16, x16, pbr, calls, flags }, f));
        };
        let jump = |bank: u8, addr: u16| map.file_of(rom.len(), bank, addr);
        match op {
            // RTI, STP, BRK, COP and indirect jumps end the path.
            0x40 | 0xDB | 0x00 | 0x02 | 0x6C | 0x7C | 0xDC | 0xFC => {}
            0x08 => {
                flags.push((m16, x16));
                go(fall, key.pbr, m16, x16, calls, flags, next);
            }
            0x28 => match flags.pop() {
                Some((m, x)) => go(fall, key.pbr, m, x, calls, flags, Facts { x: None, y: None, ..next }),
                None => {
                    for (m, x) in [(false, false), (false, true), (true, false), (true, true)] {
                        go(fall, key.pbr, m, x, calls.clone(), flags.clone(), Facts { x: None, y: None, ..next });
                    }
                }
            },
            0x60 | 0x6B => {
                if let Some((ret, bank, _)) = calls.pop() {
                    go(ret, bank, m16, x16, calls, flags, Facts { a: None, word: None, ..next });
                }
            }
            0x20 | 0x22 => {
                let bank = if op == 0x22 { rom[i + 3] } else { key.pbr };
                if calls.len() >= CALL_DEPTH {
                    return Ok(Outcome::NotChecked(format!("reset calls nest deeper than {CALL_DEPTH} at {}", bus_of_file_map(map, i))));
                }
                // A call back into a routine already on the call stack
                // repeats states this walk has already reached.
                if let Some(to) = jump(bank, operand16()).filter(|&to| calls.iter().all(|c| c.2 != to) && to != start) {
                    calls.push((fall, key.pbr, to));
                    go(to, bank, m16, x16, calls, flags, Facts { a: None, word: None, pushed: None, ..next });
                }
            }
            0x4C | 0x5C => {
                let bank = if op == 0x5C { rom[i + 3] } else { key.pbr };
                if let Some(to) = jump(bank, operand16()) {
                    go(to, bank, m16, x16, calls, flags, next);
                }
            }
            0x80 | 0x82 | 0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xB0 | 0xD0 | 0xF0 => {
                let rel = if op == 0x82 {
                    isize::from(i16::from_le_bytes([rom[i + 1], rom[i + 2]]))
                } else {
                    isize::from(rom[i + 1] as i8)
                };
                let here = addr_of(map, key.pbr, fall) as isize + rel;
                let to = jump(key.pbr, (here & 0xffff) as u16);
                let min_addr = if map != RomMap::LoRom && key.pbr & 0x40 != 0 { 0 } else { 0x8000 };
                if let Some(to) = to.filter(|_| (min_addr..0x10000).contains(&here)) {
                    go(to, key.pbr, m16, x16, calls.clone(), flags.clone(), next);
                }
                if !matches!(op, 0x80 | 0x82) {
                    go(fall, key.pbr, m16, x16, calls, flags, next);
                }
            }
            _ => go(fall, key.pbr, m16, x16, calls, flags, next),
        }
    }
    Ok(Outcome::Proven)
}

fn writes_store(op: u8) -> bool {
    matches!(op, 0x8D | 0x8F | 0x9C | 0x9D | 0x9E | 0x9F | 0x99 | 0x85 | 0x64 | 0x95 | 0x74)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reset at $8000: SEI CLC XCE CLD, then `body`, then STP.
    fn image(body: &[u8]) -> Vec<u8> {
        let mut rom = vec![0xDBu8; 32 * 1024];
        let mut code = vec![0x78, 0x18, 0xFB, 0xD8];
        code.extend_from_slice(body);
        code.push(0xDB);
        rom[..code.len()].copy_from_slice(&code);
        rom
    }

    /// `STZ abs` for each required register, A 8-bit.
    fn quiet() -> Vec<u8> {
        REQUIRED.iter().flat_map(|&(addr, _)| [0x9C, addr as u8, (addr >> 8) as u8]).collect()
    }

    const DISPLAY_ON: [u8; 5] = [0xA9, 0x0F, 0x8D, 0x00, 0x21];

    fn proven(rom: &[u8]) -> bool {
        matches!(check(rom, RomMap::LoRom, 0x8000), Ok(Outcome::Proven))
    }

    #[test]
    fn display_on_before_any_init_names_every_register_and_the_store() {
        let err = check(&image(&DISPLAY_ON), RomMap::LoRom, 0x8000).err().unwrap();
        for (_, name) in REQUIRED {
            assert!(err.contains(name), "{err}");
        }
        assert!(err.contains("$00:8006"), "{err}");
    }

    #[test]
    fn forced_blank_alone_is_not_a_display_on_store() {
        assert!(proven(&image(&[0xA9, 0x8F, 0x8D, 0x00, 0x21])));
        assert!(proven(&image(&[])));
    }

    #[test]
    fn complete_init_in_line_or_in_a_subroutine_passes() {
        let mut body = quiet();
        body.extend(DISPLAY_ON);
        assert!(proven(&image(&body)));

        // JSR $8100; display on; STP. The subroutine writes all and returns.
        let mut rom = image(&[0x20, 0x00, 0x81, 0xA9, 0x0F, 0x8D, 0x00, 0x21]);
        let mut sub = quiet();
        sub.push(0x60);
        rom[0x100..0x100 + sub.len()].copy_from_slice(&sub);
        assert!(proven(&rom));
    }

    #[test]
    fn one_missing_register_or_one_skipping_branch_is_rejected() {
        let mut body = quiet();
        body.truncate(body.len() - 3);
        body.extend(DISPLAY_ON);
        let err = check(&image(&body), RomMap::LoRom, 0x8000).err().unwrap();
        assert!(err.contains("SETINI") && !err.contains("TMW"), "{err}");

        // BEQ over the init: one path reaches the store without it.
        let init = quiet();
        let mut body = vec![0xF0, init.len() as u8];
        body.extend(&init);
        body.extend(DISPLAY_ON);
        assert!(check(&image(&body), RomMap::LoRom, 0x8000).is_err());
    }

    #[test]
    fn direct_page_2100_stores_count() {
        // REP #$20; LDA #$2100; TCD; SEP #$20; STZ dp for each; LDA #$0F; STA dp $00.
        let mut body = vec![0xC2, 0x20, 0xA9, 0x00, 0x21, 0x5B, 0xE2, 0x20];
        body.extend(REQUIRED.iter().flat_map(|&(addr, _)| [0x64, addr as u8]));
        body.extend([0xA9, 0x0F, 0x85, 0x00]);
        assert!(proven(&image(&body)));
        body.truncate(8);
        body.extend([0xA9, 0x0F, 0x85, 0x00]);
        assert!(check(&image(&body), RomMap::LoRom, 0x8000).is_err());
    }

    #[test]
    fn a_long_jump_to_the_fast_mirror_is_followed() {
        // JML $808010; the code there turns the display on without init.
        let mut rom = image(&[0x5C, 0x10, 0x80, 0x80]);
        rom[0x10..0x15].copy_from_slice(&DISPLAY_ON);
        let err = check(&rom, RomMap::LoRom, 0x8000).err().unwrap();
        assert!(err.contains("$00:8012"), "{err}");
    }
}
