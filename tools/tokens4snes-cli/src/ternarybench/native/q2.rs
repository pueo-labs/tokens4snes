//! T0. Select precomputed tables by quantized activation instead of
//! constructing signed-dot tables at run time. No model or quality claim.
use super::{Cpu, Layout, ROWS, RunOptions, activation, emit, emu, matrix, patterns, timing};
use crate::cpu::RomDataRead;
use std::{fmt::Write, path::Path};

const TABLE_BYTES: usize = 2 * 81;
const MARKER: &[u8] = b"TOKENS4SNES-Q2-TERNARY\0";

pub(super) fn control(width: usize) -> Layout {
    Layout {
        name: "Q2-rebuild",
        width,
        fours: width / 4,
        page_safe: width == 64,
        rebuild: false,
    }
}

// Independent scalar reference. Ties go to the higher signed level.
pub(super) fn quantize(x: i8) -> i8 {
    match x {
        ..=-65 => -96,
        -64..=-1 => -32,
        0..=63 => 32,
        _ => 96,
    }
}

fn key(group: &[i8]) -> usize {
    group
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let level = (i16::from(quantize(x)) / 32 + 3) / 2;
            (level as usize) << (2 * i)
        })
        .sum()
}

fn pointer(key: usize, fast: bool) -> [u8; 3] {
    let offset = 0x8000 + (key % 128) * TABLE_BYTES;
    [
        offset as u8,
        (offset >> 8) as u8,
        1 + (key / 128) as u8 + 128 * u8::from(fast),
    ]
}

fn tables(keys: std::ops::Range<usize>) -> Vec<u16> {
    let gray = patterns(4);
    let mut words = Vec::new();
    for k in keys {
        for weights in &gray {
            let mut word = 12i16;
            for (i, &w) in weights.iter().enumerate() {
                let digit = ((k >> (2 * i)) & 3) as i16;
                word += i16::from(w) * (2 * digit - 3);
            }
            words.push(u16::try_from(word).unwrap());
        }
    }
    words
}

fn codes(weights: &[Vec<i8>]) -> Vec<u8> {
    let gray = patterns(4);
    let mut bytes = Vec::new();
    for base in (0..weights[0].len()).step_by(4) {
        for row in weights {
            let rank = gray.iter().position(|w| *w == row[base..base + 4]).unwrap();
            bytes.push((2 * rank) as u8);
        }
    }
    bytes
}

fn source(input: &[i8], packed: &[u8], fast: bool) -> String {
    let layout = control(input.len());
    let mut src = format!("GROUPS = {}\n.macro vector_data\n", layout.groups());
    let bytes = input.iter().map(|&x| x as u8).collect::<Vec<_>>();
    emit(&mut src, "byte", &bytes);
    src.push_str(".endmacro\n.macro digit_data\n");
    for i in 0..4 {
        let digits = (0..=255u8)
            .map(|raw| ((raw ^ 128) >> 6) << (2 * i))
            .collect::<Vec<_>>();
        emit(&mut src, "byte", &digits);
    }
    src.push_str(".endmacro\n.macro address_data\n");
    for byte in 0..3 {
        let addresses = (0..256).map(|k| pointer(k, fast)[byte]).collect::<Vec<_>>();
        emit(&mut src, "byte", &addresses);
    }
    src.push_str(".endmacro\n.macro packed_data\n");
    emit(&mut src, "byte", packed);
    src.push_str(".endmacro\n.macro project_tiles\n");
    let mut stamp = 1 + layout.builds();
    for &end in layout.ends() {
        stamp += 1;
        writeln!(
            src,
            "    project {}, {}\n    stamp {stamp}",
            end % 256,
            (end - 1) / 128
        )
        .unwrap();
    }
    assert_eq!(layout.stamp_count(), stamp + 1);
    src.push_str(".endmacro\n.macro low_tables\n");
    emit(&mut src, "word", &tables(0..128));
    src.push_str(".endmacro\n.macro high_tables\n");
    emit(&mut src, "word", &tables(128..256));
    src.push_str(".endmacro\n");
    src
}

fn prove(ram: &[u8], fast: bool, input: &[i8], expected: &[i16]) -> Result<(), String> {
    if ram.get(0x10..0x12) != Some(&[1, 0])
        || ram.get(0x14) != Some(&(128 * u8::from(fast)))
        || ram.get(0x1ef..0x1f1) != Some(&[0x35, 0xac])
    {
        return Err("Q2 completion, program bank or stack guard mismatch".into());
    }
    for (g, group) in input.as_chunks::<4>().0.iter().enumerate() {
        if ram.get(0x100 + g * 3..0x103 + g * 3) != Some(&pointer(key(group), fast)) {
            return Err(format!("Q2 activation pointer {g} mismatch"));
        }
    }
    for (i, word) in expected.iter().enumerate() {
        if ram.get(0x400 + 2 * i..0x402 + 2 * i) != Some(&word.to_le_bytes()) {
            return Err(format!("Q2 row {i} mismatch, expected {word}"));
        }
    }
    Ok(())
}

fn trace(reads: &[RomDataRead], fast: bool, input: &[i8], packed: &[u8]) -> Result<(), String> {
    let bank = 128 * u8::from(fast);
    let mut reads = reads
        .iter()
        .filter(|r| matches!(r.op, 0xbc | 0x77))
        .peekable();
    let start = usize::from(reads.peek().ok_or("missing Q2 code read")?.addr);
    if start & 255 != 0 {
        return Err("Q2 code pages are unaligned".into());
    }
    let mut check = |op, b, a| match reads.next() {
        Some(r)
            if r.op == op
                && r.op_bank == bank
                && r.bank == b
                && r.memsel == fast
                && usize::from(r.addr) == a =>
        {
            Ok(())
        }
        _ => Err(format!(
            "expected Q2 opcode {op:02x} to read {b:02x}:{a:04x}"
        )),
    };
    for row in 0..ROWS {
        for (g, group) in input.as_chunks::<4>().0.iter().enumerate() {
            let offset = g * ROWS + row;
            check(0xbc, bank, start + offset)?;
            let [lo, hi, b] = pointer(key(group), fast);
            let addr = usize::from(u16::from_le_bytes([lo, hi])) + usize::from(packed[offset]);
            check(0x77, b, addr)?;
            check(0x77, b, addr + 1)?;
        }
    }
    if reads.next().is_some() {
        return Err("extra Q2 trace reads".into());
    }
    Ok(())
}

fn inputs() -> impl Iterator<Item = (String, Vec<i8>)> {
    // The six extra matrices exercise all 256 keys in both mappings.
    [64, 192]
        .map(|w| ("Q2-ROM".to_owned(), activation(w)))
        .into_iter()
        .chain((0..256usize).step_by(48).map(|base| {
            let input = (base..base + 48)
                .flat_map(|k| (0..4).map(move |i| [-128, -64, 0, 64][(k >> (2 * i)) & 3]))
                .collect();
            (format!("Q2-keys-{base}"), input)
        }))
}

pub(super) fn verify(repo: &Path, cores: &[(&str, std::path::PathBuf)]) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for (name, input) in inputs() {
        let layout = control(input.len());
        let weights = matrix(&input);
        let packed = codes(&weights);
        let rounded = input.iter().copied().map(quantize).collect::<Vec<_>>();
        let expected = weights
            .iter()
            .map(|w| i16::try_from(crate::mac::dot(w, &rounded)).unwrap())
            .collect::<Vec<_>>();
        let errors = weights
            .iter()
            .zip(&expected)
            .map(|(w, &dot)| (crate::mac::dot(w, &input) - i32::from(dot)).unsigned_abs())
            .collect::<Vec<_>>();
        let mae = f64::from(errors.iter().sum::<u32>()) / ROWS as f64;
        let peak = errors.iter().max().unwrap();
        for fast in [false, true] {
            let src = source(&input, &packed, fast);
            let rom = crate::rombuild::diagnostic_layout(
                repo,
                "bench_ternary_q2.s",
                if fast { &["FASTPATH"] } else { &[] },
                MARKER,
                Some(("ternary_q2.inc", &src)),
                "cfg/ternary128.cfg",
            )?;
            let cpu = Cpu::run_traced(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )?;
            prove(&cpu.wram, fast, &input, &expected)?;
            trace(&cpu.rom_reads, fast, &input, &packed)?;
            let mapping = if fast { "FastROM" } else { "SlowROM" };
            for (core, path) in cores {
                let run = emu::run_core(path, &rom, 0x10, 1, 8, *core == "snes9x")?;
                prove(&run.wram, fast, &input, &expected)
                    .map_err(|e| format!("{core} {mapping} {name}: {e}"))?;
                let receipt = timing(&run.wram, layout)
                    .map_err(|e| format!("{core} {mapping} {name}: {e}"))?;
                lines.push(format!("{core} {mapping} {name} width {}, {ROWS} rows, {} code bytes, 41472 ROM table bytes, {} pointer bytes, dot MAE {mae:.3} peak {peak} against int8, ROM {}. {receipt}.",layout.width,packed.len(),layout.groups()*3,crate::sfc::sha256_hex(&rom)));
            }
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_raw_byte_uses_the_nearest_level_with_positive_ties() {
        for x in i8::MIN..=i8::MAX {
            let q = quantize(x);
            assert_eq!(q, [-96, -32, 32, 96][usize::from(((x as u8) ^ 128) >> 6)]);
            assert!(x.abs_diff(q) <= 32);
        }
        assert_eq!(
            [-65, -64, -1, 0, 63, 64].map(quantize),
            [-96, -32, -32, 32, 32, 96]
        );
    }

    #[test]
    fn every_rom_product_has_an_independent_signed_oracle_and_a_native_address() {
        let words = tables(0..256);
        let gray = patterns(4);
        let mut seen = [false; 256];
        for (_, input) in inputs().skip(2) {
            for group in input.as_chunks::<4>().0 {
                let k = key(group);
                seen[k] = true;
                let rounded = group.iter().copied().map(quantize).collect::<Vec<_>>();
                for (rank, w) in gray.iter().enumerate() {
                    let product = i32::from(words[k * 81 + rank]);
                    assert!((0..=24).contains(&product));
                    assert_eq!((product - 12) * 32, crate::mac::dot(w, &rounded));
                }
                for fast in [false, true] {
                    let [lo, hi, b] = pointer(k, fast);
                    let addr = usize::from(u16::from_le_bytes([lo, hi]));
                    assert_eq!(b, 1 + u8::from(k >= 128) + 128 * u8::from(fast));
                    assert_eq!(addr, 0x8000 + 162 * (k % 128));
                    assert!(addr + 161 <= 0xffff);
                }
            }
        }
        assert!(seen.into_iter().all(|v| v));
    }

    #[test]
    fn linked_read_proofs_reject_bank_code_and_pointer_corruption() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let input = activation(64);
        let weights = matrix(&input);
        let packed = codes(&weights);
        let rounded = input.iter().copied().map(quantize).collect::<Vec<_>>();
        let expected = weights
            .iter()
            .map(|w| crate::mac::dot(w, &rounded) as i16)
            .collect::<Vec<_>>();
        let src = source(&input, &packed, true);
        let rom = crate::rombuild::diagnostic_layout(
            &repo,
            "bench_ternary_q2.s",
            &["FASTPATH"],
            MARKER,
            Some(("ternary_q2.inc", &src)),
            "cfg/ternary128.cfg",
        )
        .unwrap();
        let mut cpu = Cpu::run_traced(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        prove(&cpu.wram, true, &input, &expected).unwrap();
        trace(&cpu.rom_reads, true, &input, &packed).unwrap();
        for i in [0x10, 0x11, 0x14, 0x1ef, 0x101, 0x12f, 0x400, 0x5ff] {
            cpu.wram[i] ^= 1;
            assert!(prove(&cpu.wram, true, &input, &expected).is_err());
            cpu.wram[i] ^= 1;
        }
        for opcode in [0xbc, 0x77] {
            let i = cpu.rom_reads.iter().position(|r| r.op == opcode).unwrap();
            cpu.rom_reads[i].bank ^= 0x80;
            assert!(trace(&cpu.rom_reads, true, &input, &packed).is_err());
            cpu.rom_reads[i].bank ^= 0x80;
            cpu.rom_reads[i].addr ^= 1;
            assert!(trace(&cpu.rom_reads, true, &input, &packed).is_err());
            cpu.rom_reads[i].addr ^= 1;
        }
        assert!(trace(&[], true, &input, &packed).is_err());
        assert!(trace(&cpu.rom_reads, true, &input[..60], &packed).is_err());
    }

    #[test]
    fn controls_and_rom_lookups_cover_identical_rows_at_both_widths() {
        for (name, input) in inputs().take(2) {
            let l = control(input.len());
            assert_eq!(name, "Q2-ROM");
            assert_eq!(l.groups() * 4, l.width);
            assert_eq!(l.groups() / 16, l.builds());
            let rows = matrix(&input);
            let bytes = codes(&rows);
            for chunk in bytes.as_chunks::<256>().0 {
                let mut offsets = chunk[4..=84].to_vec();
                offsets.sort_unstable();
                assert_eq!(offsets, (0..=160u8).step_by(2).collect::<Vec<_>>());
            }
            let signed = input.iter().copied().map(quantize).collect::<Vec<_>>();
            for row in rows {
                let delta = crate::mac::dot(&row, &input) - crate::mac::dot(&row, &signed);
                assert!(
                    delta.unsigned_abs() <= 32 * row.iter().filter(|&&w| w != 0).count() as u32
                );
            }
        }
    }
}
