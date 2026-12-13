//! T0 comparison of packed T3 and T4 lookup rows using host-built tables.

use std::{fmt::Write, path::Path};

use crate::cpu::{Cpu, RunOptions};

pub(crate) mod native;

const MARKER: &[u8] = b"TOKENS4SNES-TERNARY\0";
const ROWS: usize = 24;
const CASES: [(usize, usize); 4] = [(60, 3), (60, 4), (64, 3), (64, 4)];
const RESULT_BASE: usize = 0x0400;

struct Fixture {
    bias: u16,
    groups: usize,
    entries: usize,
    tables: Vec<u16>,
    codes: Vec<u8>,
    dots: [i16; ROWS],
}

fn patterns(width: usize) -> Vec<[i8; 4]> {
    let mut gray = vec![[0; 4]];
    for lane in 0..width {
        let previous = gray;
        gray = Vec::with_capacity(previous.len() * 3);
        for trit in [-1, 0, 1] {
            for i in 0..previous.len() {
                let rank = if trit == 0 { previous.len() - i - 1 } else { i };
                let mut pattern = previous[rank];
                pattern[lane] = trit;
                gray.push(pattern);
            }
        }
    }
    gray
}

fn bias_for(x: &[i8]) -> Option<u16> {
    x.iter().try_fold(0u16, |sum, &value| {
        sum.checked_add(u16::from(value.unsigned_abs()))
            .filter(|&next| next <= i16::MAX as u16)
    })
}

fn fixture(width: usize, group: usize) -> Fixture {
    let groups = width.div_ceil(group);
    let patterns = patterns(group);
    let entries = patterns.len();
    let mut x = activation(width);
    x.resize(groups * group, 0);
    let bias = bias_for(&x).expect("bounded fixture vector");

    let mut tables = Vec::with_capacity(groups * entries);
    let mut codes = Vec::with_capacity(groups * ROWS);
    let mut dots = [0_i32; ROWS];
    for (g, lanes) in x.chunks_exact(group).enumerate() {
        let group_bias = i32::from(bias_for(lanes).expect("bounded fixture group"));
        let dot = |trits: &[i8]| crate::mac::dot(trits, lanes);
        tables.extend(patterns.iter().map(|pattern| {
            u16::try_from(group_bias + dot(pattern)).expect("bounded biased table entry")
        }));
        for (row, sum) in dots.iter_mut().enumerate() {
            let mut trits = [0; 4];
            match row {
                0 => {}
                1 | 2 => {
                    for (w, &x) in trits.iter_mut().zip(lanes) {
                        *w = if row == 1 { x.signum() } else { -x.signum() };
                    }
                }
                3 => trits[..group].fill(1),
                4 => trits[..group].fill(-1),
                5 => {
                    if g == (width - 1) / group {
                        trits[(width - 1) % group] = 1;
                    }
                }
                _ => trits = patterns[((row - 6) * groups + g) % entries],
            }
            *sum += dot(&trits);
            let rank = patterns
                .iter()
                .position(|p| p == &trits)
                .expect("fixture ternary pattern");
            codes.push(u8::try_from(2 * rank).expect("ternary byte offset"));
        }
    }
    Fixture {
        bias,
        groups,
        entries,
        tables,
        codes,
        dots: dots.map(|sum| i16::try_from(sum).expect("bounded fixture dot")),
    }
}

fn activation(width: usize) -> Vec<i8> {
    let mut x: Vec<i8> = (0..width)
        .map(|lane| (lane * 197 + 47) as u8 as i8)
        .collect();
    x[..4].copy_from_slice(&[-128, 127, -1, 0]);
    x[width - 1] = 127;
    x
}

fn emit<T: std::fmt::Display>(source: &mut String, directive: &str, values: &[T]) {
    for line in values.chunks(16) {
        write!(source, "    .{directive} ").unwrap();
        for (i, value) in line.iter().enumerate() {
            if i != 0 {
                source.push(',');
            }
            write!(source, "{value}").unwrap();
        }
        source.push('\n');
    }
}

pub(crate) fn linked_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let fixtures = CASES.map(|(width, group)| fixture(width, group));
    let mut source = format!(
        "ROWS = {ROWS}\nCASE_COUNT = {}\n.macro run_fixtures\n",
        CASES.len()
    );
    for (i, fixture) in fixtures.iter().enumerate() {
        writeln!(
            source,
            "    run_case {}, {}, {}, fixture_codes_{i}, fixture_tables_{i}",
            fixture.groups, fixture.entries, fixture.bias,
        )
        .unwrap();
    }
    source.push_str(".endmacro\n.macro fixture_data\n");
    for (i, fixture) in fixtures.iter().enumerate() {
        writeln!(source, "fixture_codes_{i}:").unwrap();
        emit(&mut source, "byte", &fixture.codes);
        writeln!(source, "fixture_tables_{i}:").unwrap();
        emit(&mut source, "word", &fixture.tables);
    }
    source.push_str(".endmacro\n");
    crate::rombuild::diagnostic_with_include(
        repo,
        "bench_ternary.s",
        &[],
        MARKER,
        Some(("ternary_fixture.inc", &source)),
    )
}

pub(crate) fn prove(_rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    let count = CASES.len() * ROWS;
    if wram.get(0x10..0x12) != Some(&[1, 0]) {
        return Err("ternary row bench did not finish without faults".into());
    }
    if wram.get(0x18).map(|&n| usize::from(n)) != Some(count * 2) {
        return Err("ternary row result cursor differs from the fixture".into());
    }
    let results = wram
        .get(RESULT_BASE..RESULT_BASE + count * 2)
        .ok_or("ternary results outside WRAM")?;
    for ((width, group), bytes) in CASES.into_iter().zip(results.as_chunks::<{ ROWS * 2 }>().0) {
        let expected = fixture(width, group);
        for (row, (got, want)) in bytes
            .as_chunks::<2>()
            .0
            .iter()
            .zip(expected.dots)
            .enumerate()
        {
            let got = i16::from_le_bytes(*got);
            if got != want {
                return Err(format!(
                    "T{group} width {width} row {row}: native {got}, Rust {want}"
                ));
            }
        }
    }
    Ok(count)
}

pub(crate) fn check(repo: &Path) -> Result<String, String> {
    let rom = linked_rom(repo)?;
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let rows = prove(&rom, &cpu.wram)?;
    native::verify(repo, &[])?;
    Ok(format!(
        "ternary-check: {rows} prebuilt T3/T4 rows of width 60 and 64 plus 40 native ROMs and 10240 width-64/192 rows including Q2 match Rust on the 65816 core"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ternary_bounds_and_fixture_coverage() {
        let mut boundary = vec![127; 257];
        boundary.push(-128);
        assert_eq!(bias_for(&boundary), Some(32767));
        assert_eq!(bias_for(&[-128; 256]), None);
        for group in [3, 4] {
            let patterns = patterns(group);
            assert!(patterns.windows(2).all(|pair| {
                pair[0]
                    .iter()
                    .zip(pair[1])
                    .map(|(&a, b)| a.abs_diff(b))
                    .sum::<u8>()
                    == 1
            }));
        }
        for (width, group) in CASES {
            let fixture = fixture(width, group);
            assert_eq!(
                fixture.dots[..3],
                [0, fixture.bias as i16, -(fixture.bias as i16)]
            );
            assert_eq!(fixture.dots[5], 127);
            for rank in 0..fixture.entries {
                assert!(
                    fixture.codes.contains(&((rank * 2) as u8)),
                    "missing T{group} rank {rank}"
                );
            }
        }
    }

    #[test]
    fn native_ternary_rows_match_the_integer_reference() {
        check(&crate::rombuild::repo_root_from_manifest()).unwrap();
    }
}
