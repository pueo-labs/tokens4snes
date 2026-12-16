//! Compare T3 and T4 on the same matrix, including the native table build.
//! The code generator emits Gray *steps*. Only the independent oracle knows
//! the table contents and evaluates the uncompressed signed matrix.

use super::{Cpu, RunOptions, activation, bias_for, emit, patterns};
use crate::emu;
use std::{fmt::Write, path::Path};

mod q2;

const ROWS: usize = 256;

const MARKER: &[u8] = b"TOKENS4SNES-NATIVE-TERNARY\0";

fn matrix(input: &[i8]) -> Vec<Vec<i8>> {
    let mut state = 0x9c87_20ae_u32;
    (0..ROWS)
        .map(|row| {
            input
                .iter()
                .enumerate()
                .map(|(i, &x)| match row {
                    0 => 0,
                    1 => x.signum(),
                    2 => -x.signum(),
                    3 => i8::from(i == input.len() - 1),
                    4..=84 => (((row - 4) / 3usize.pow((i % 4) as u32)) % 3) as i8 - 1,
                    _ => {
                        state ^= state << 13;
                        state ^= state >> 17;
                        state ^= state << 5;
                        (state % 3) as i8 - 1
                    }
                })
                .collect()
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Layout {
    name: &'static str,
    width: usize,
    fours: usize,
    page_safe: bool,
    rebuild: bool,
}

const LAYOUTS: [Layout; 10] = [
    Layout {
        name: "T3",
        width: 64,
        fours: 0,
        rebuild: false,
        page_safe: false,
    },
    Layout {
        name: "T4",
        width: 64,
        fours: 16,
        rebuild: false,
        page_safe: false,
    },
    Layout {
        name: "T3-strided",
        width: 64,
        fours: 0,
        rebuild: false,
        page_safe: true,
    },
    Layout {
        name: "T4-strided",
        width: 64,
        fours: 16,
        rebuild: false,
        page_safe: true,
    },
    Layout {
        name: "T3",
        width: 192,
        fours: 0,
        rebuild: false,
        page_safe: false,
    },
    Layout {
        name: "T3-strided",
        width: 192,
        fours: 0,
        rebuild: false,
        page_safe: true,
    },
    Layout {
        name: "mixed",
        width: 192,
        fours: 27,
        rebuild: false,
        page_safe: false,
    },
    Layout {
        name: "T4-tight",
        width: 192,
        fours: 48,
        rebuild: false,
        page_safe: false,
    },
    Layout {
        name: "T3-strided-rebuild",
        width: 192,
        fours: 0,
        page_safe: true,
        rebuild: true,
    },
    Layout {
        name: "mixed-rebuild",
        width: 192,
        fours: 27,
        page_safe: false,
        rebuild: true,
    },
];

impl Layout {
    // (lanes per group, group count, table stride in bytes)
    fn blocks(self) -> impl Iterator<Item = (usize, usize, usize)> {
        let threes = (self.width - 4 * self.fours).div_ceil(3);
        [
            (4, self.fours, if self.page_safe { 256 } else { 162 }),
            (3, threes, if self.page_safe { 64 } else { 54 }),
        ]
        .into_iter()
        .filter(|&(_, count, _)| count != 0)
    }

    fn needs_build(self, start: usize) -> bool {
        start == 0 || (self.rebuild && start.is_multiple_of(64))
    }

    fn stamp_count(self) -> usize {
        2 + self.builds() * (if self.rebuild { 4 } else { 1 }) + self.ends().len()
    }

    fn groups(self) -> usize {
        self.blocks().map(|(_, n, _)| n).sum()
    }

    fn bytes(self) -> usize {
        self.blocks().map(|(_, n, stride)| n * stride).sum()
    }

    fn ends(self) -> &'static [usize] {
        if self.width == 64 {
            &[16, 64, 128, 192, ROWS]
        } else {
            &[16, 32, 64, 96, 128, 160, 192, 224, ROWS]
        }
    }

    fn builds(self) -> usize {
        self.blocks()
            .map(|(k, n, _)| n.div_ceil(if k == 4 { 16 } else { 22 }))
            .sum()
    }
}

fn build_source(layout: Layout, input: &[i8], weights: &[Vec<i8>]) -> String {
    let mut src = format!(
        "GROUPS = {}\nTABLE_BYTES = {}\n",
        layout.groups(),
        layout.bytes()
    );
    writeln!(src, "REBUILD = {}", usize::from(layout.rebuild)).unwrap();
    let mut builders = String::from(".macro builders\n");
    let mut lookup = String::from(".macro lookup_row\n");
    let mut tiles = String::from(".macro build_tiles stamp_base\n");
    let mut packed = String::from(".macro packed_data\n");
    let (mut offset, mut g, mut base, mut stamp) = (0usize, 0, 0, 1);
    for (group, count, stride) in layout.blocks() {
        let gray = patterns(group);
        writeln!(src, ".macro walk{group}").unwrap();
        for (i, edge) in gray.windows(2).enumerate() {
            let lane = (0..group).find(|&j| edge[0][j] != edge[1][j]).unwrap();
            let op = if edge[0][lane] < edge[1][lane] {
                "clc\n    adc"
            } else {
                "sec\n    sbc"
            };
            writeln!(
                src,
                "    {op} z:LANES+{}\n    sta a:TABLES+{},x",
                2 * lane,
                2 * (i + 1)
            )
            .unwrap();
        }
        src.push_str(".endmacro\n");
        writeln!(
            builders,
            "make{group}:\n    build {group}, {stride}, walk{group}"
        )
        .unwrap();
        let limit = if group == 4 { 16 } else { 22 };
        for j in (0..count).step_by(limit) {
            stamp += 1;
            let stop = offset + (j + limit).min(count) * group;
            writeln!(
                tiles,
                "    build_tile make{group}, {stop}, (stamp_base+{stamp})"
            )
            .unwrap();
        }
        for _ in 0..count {
            let codes: Vec<_> = weights
                .iter()
                .map(|row| {
                    let mut key = [0; 4];
                    let slice = &row[offset..(offset + group).min(layout.width)];
                    key[..slice.len()].copy_from_slice(slice);
                    2 * gray.iter().position(|p| *p == key).unwrap()
                })
                .collect();
            emit(&mut packed, "byte", &codes);
            writeln!(
                lookup,
                "    ldx a:codes+{},y\n    adc a:TABLES+{base},x",
                g * 256
            )
            .unwrap();
            offset += group;
            base += stride;
            g += 1;
        }
    }
    for block in [builders, lookup, tiles, packed] {
        src.push_str(&block);
        src.push_str(".endmacro\n");
    }
    writeln!(src, "PADDED = {offset}\n.macro vector_data").unwrap();
    let mut vector: Vec<u8> = input.iter().map(|&x| x as u8).collect();
    vector.resize(offset, 0);
    emit(&mut src, "byte", &vector);
    src.push_str(".endmacro\n.macro project_tiles\n");
    let mut first = 0;
    stamp = 1;
    for &end in layout.ends() {
        if layout.needs_build(first) {
            writeln!(src, "    start_projection {first}, {}", stamp - 1).unwrap();
            stamp += layout.builds();
        }
        first = end;
        stamp += 1;
        writeln!(
            src,
            "    project {}, {}\n    stamp {stamp}",
            end % 256,
            (end - 1) / 128
        )
        .unwrap();
    }
    assert_eq!(stamp + 1, layout.stamp_count());
    src.push_str(".endmacro\n");
    src
}

fn prove(
    ram: &[u8],
    layout: Layout,
    fast: bool,
    input: &[i8],
    expected: &[i16],
) -> Result<(), String> {
    if ram.get(0x10..0x12) != Some(&[1, 0]) || ram.get(0x14) != Some(&(u8::from(fast) * 128)) {
        return Err("native ternary build fault, unfinished or wrong program bank".into());
    }
    let name_layout = layout.name;
    let compare = |name: &str, base: usize, i: usize, word: u16| {
        let start = base + i * 2;
        if ram.get(start..start + 2) != Some(&word.to_le_bytes()) {
            return Err(format!(
                "{name_layout} {name} {i} mismatch at ${start:04x}, expected {word:04x}"
            ));
        }
        Ok(())
    };
    compare(
        "bias",
        0x1a,
        0,
        bias_for(input).ok_or("unsafe reference bias")?,
    )?;
    let tight = layout.bytes() > 6144;
    compare(
        "stack sentinel",
        if tight { 0x18f } else { 0x1ef },
        0,
        0xac35,
    )?;
    let mut base = if tight { 0x1a0 } else { 0x800 };
    let mut offset = 0;
    for (k, n, stride) in layout.blocks() {
        let gray = patterns(k);
        for _ in 0..n {
            let lanes = &input[offset..(offset + k).min(input.len())];
            let bias = i32::from(bias_for(lanes).unwrap());
            for (rank, pattern) in gray.iter().enumerate() {
                let word = u16::try_from(bias + crate::mac::dot(pattern, lanes)).unwrap();
                compare("table", base, rank, word)?;
            }
            base += stride;
            offset += k;
        }
    }
    for (i, &word) in expected.iter().enumerate() {
        compare("row", if tight { 0x2000 } else { 0x400 }, i, word as u16)?;
    }
    Ok(())
}

// Each timed region is shorter than one NTSC field, including refresh.
// Preserve the latch pair cost and the scanline-240 flag instead of applying
// phase-dependent corrections. Never use the host's unread PPU registers.
fn timing(ram: &[u8], layout: Layout) -> Result<String, String> {
    let count = layout.stamp_count();
    let (s, b, a) = if layout.rebuild {
        (0x200, 0x2a0, 0x280)
    } else {
        (0x40, 0x90, 0x80)
    };
    let stamps = ram
        .get(s..s + count * 4)
        .ok_or("missing ternary H/V stamps")?;
    let before = ram.get(b..b + count).ok_or("missing initial field flags")?;
    let after = ram.get(a..a + count).ok_or("missing final field flags")?;
    // The two STAT78 reads are less than one scanline apart. If the field
    // changes between them, the latched V identifies which side it was on.
    let mut fields = after.to_vec();
    let mut boundaries = Vec::new();
    for (i, stamp) in stamps.as_chunks::<4>().0.iter().enumerate() {
        if (before[i] ^ after[i]) & 128 != 0 {
            match emu::hv_counters(stamp) {
                Some((_, 261)) => fields[i] = before[i],
                Some((_, 0)) => {}
                _ => return Err(format!("ambiguous field at H/V latch {i}")),
            }
            boundaries.push(i);
        }
    }
    let mut spans = Vec::new();
    let mut short = Vec::new();
    for (i, pair) in stamps.as_chunks::<4>().0.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        let ticks = emu::hv_measure(a, b).ok_or_else(|| format!("invalid H/V span {i}"))?;
        let wrapped = emu::hv_clocks(b) < emu::hv_clocks(a);
        if wrapped != ((fields[i] ^ fields[i + 1]) & 128 != 0) {
            return Err(format!("field parity differs from H/V wrap in span {i}"));
        }
        if ticks > 315000 {
            return Err(format!("H/V span {i} exceeds projection bound"));
        }
        if emu::hv_counts_short_scanline(a, b) == Some(true) {
            short.push((i, fields[i] >> 7));
        }
        spans.push(ticks);
    }
    let mut setup = Vec::new();
    let mut row_spans = Vec::new();
    let mut costs = String::new();
    let (mut total, mut start, mut next) = (0u64, 0, 1);
    for &rows in layout.ends() {
        if layout.needs_build(start) {
            let end = next + layout.builds();
            total += spans[next..end].iter().sum::<u64>();
            setup.extend_from_slice(&spans[next..end]);
            next = end;
        }
        start = rows;
        row_spans.push(spans[next]);
        total += spans[next];
        next += 1;
        write!(
            costs,
            ", {rows} rows {total} ({:.3} clocks/weight)",
            total as f64 / (rows * layout.width) as f64
        )
        .unwrap();
    }
    Ok(format!(
        "T0 matched, nominal emulator H/V master clocks, empty {}, setup {} {setup:?}, row tiles {row_spans:?}, field boundaries within latches {boundaries:?}, full line 240 (span, field) {short:?} (0-based){costs}",
        spans[0],
        setup.iter().sum::<u64>()
    ))
}

pub(crate) fn both(repo: &Path) -> Result<String, String> {
    let cores: Vec<_> = emu::installed_cores()
        .into_iter()
        .filter(|(n, _)| matches!(*n, "snes9x" | "mesen-s"))
        .collect();
    if cores.len() != 2 {
        return Err("ternary-bench requires Snes9x and Mesen-S".into());
    }
    Ok(verify(repo, &cores)?.join("\n"))
}

pub(crate) fn verify(repo: &Path, cores: &[(&str, std::path::PathBuf)]) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    // These controls use identical weight matrices and receive prequantized
    // signed bytes for free. The ROM experiment pays for its quantizer.
    let controls = [64, 192].map(q2::control);
    for (layout, quantized) in LAYOUTS
        .into_iter()
        .map(|l| (l, false))
        .chain(controls.map(|l| (l, true)))
    {
        let Layout {
            name: format,
            width,
            ..
        } = layout;
        let input = activation(width);
        let weights = matrix(&input);
        let input = if quantized {
            input.into_iter().map(q2::quantize).collect()
        } else {
            input
        };
        let expected: Vec<_> = weights
            .iter()
            .map(|w| i16::try_from(crate::mac::dot(w, &input)).unwrap())
            .collect();
        let src = build_source(layout, &input, &weights);
        for fast in [false, true] {
            let rom = crate::rombuild::diagnostic_with_include(
                repo,
                "bench_ternary_build.s",
                if fast { &["FASTPATH"] } else { &[] },
                MARKER,
                Some(("ternary_build.inc", &src)),
            )?;
            let cpu = Cpu::run_traced(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )?;
            prove(&cpu.wram, layout, fast, &input, &expected)?;
            let reads = cpu
                .rom_reads
                .iter()
                .filter(|r| r.op == 0xbe)
                .collect::<Vec<_>>();
            if reads.len() != ROWS * layout.groups()
                || reads.iter().enumerate().any(|(i, r)| {
                    let offset = (i % layout.groups()) * ROWS + i / layout.groups();
                    r.memsel != fast
                        || r.bank != u8::from(fast) * 128
                        || r.op_bank != r.bank
                        || reads[0].addr & 255 != 0
                        || usize::from(r.addr) != usize::from(reads[0].addr) + offset
                })
            {
                return Err("wrong ternary code read count, MEMSEL or bank".into());
            }
            let mapping = if fast { "FastROM" } else { "SlowROM" };
            for (name, path) in cores {
                let run = emu::run_core(path, &rom, 0x10, 1, 8, *name == "snes9x")?;
                prove(&run.wram, layout, fast, &input, &expected)
                    .map_err(|e| format!("{name} {mapping}: {e}"))?;
                let receipt = timing(&run.wram, layout)
                    .map_err(|e| format!("{name} {mapping} {format}: {e}"))?;
                lines.push(format!(
                    "{name} {mapping} {format} width {width}, {ROWS} rows, {} code bytes, {} table bytes, ROM {}. {receipt}.",
                    ROWS*layout.groups(),layout.bytes(), crate::sfc::sha256_hex(&rom)
                ));
            }
        }
    }
    lines.extend(q2::verify(repo, cores)?);
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_layout_minimizes_code_bytes_inside_six_kib() {
        let mixed = LAYOUTS.iter().find(|l| l.name == "mixed").unwrap();
        assert_eq!((mixed.bytes(), mixed.groups()), (5886, 55));
        for fours in 0..=48 {
            let candidate = Layout { fours, ..*mixed };
            assert!(candidate.bytes() > 6144 || candidate.groups() >= mixed.groups());
        }
        for l in LAYOUTS {
            assert!(l.bytes() <= 6144 || (l.name == "T4-tight" && l.bytes() == 7776));
            let mut prev = 0;
            for &end in l.ends() {
                assert!(end > prev && end - prev <= if l.width == 64 { 64 } else { 32 });
                prev = end;
            }
            assert_eq!(prev, ROWS);
            assert!(l.stamp_count() <= if l.rebuild { 32 } else { 16 });
        }
    }

    #[test]
    fn full_groups_see_every_pattern_and_match_signed_extrema() {
        for layout in LAYOUTS {
            let input = activation(layout.width);
            let w = matrix(&input);
            let bias = i32::from(bias_for(&input).unwrap());
            assert_eq!(crate::mac::dot(&w[1], &input), bias);
            assert_eq!(crate::mac::dot(&w[2], &input), -bias);
            assert_eq!(crate::mac::dot(&w[3], &input), 127);
            let mut offset = 0;
            for (k, n, _) in layout.blocks() {
                for _ in 0..n {
                    let end = (offset + k).min(layout.width);
                    let unique: std::collections::HashSet<_> =
                        w[4..=84].iter().map(|row| &row[offset..end]).collect();
                    assert_eq!(unique.len(), 3usize.pow((end - offset) as u32));
                    offset = end;
                }
            }
        }
    }

    #[test]
    fn proof_rejects_wrong_bank_fault_stack_table_bias_and_last_row() {
        let layout = LAYOUTS[7];
        let input = activation(layout.width);
        let w = matrix(&input);
        let src = build_source(layout, &input, &w);
        let rom = crate::rombuild::diagnostic_with_include(
            &crate::rombuild::repo_root_from_manifest(),
            "bench_ternary_build.s",
            &["FASTPATH"],
            MARKER,
            Some(("ternary_build.inc", &src)),
        )
        .unwrap();
        let mut ram = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap()
        .wram;
        let expected: Vec<_> = w
            .iter()
            .map(|row| crate::mac::dot(row, &input) as i16)
            .collect();
        prove(&ram, layout, true, &input, &expected).unwrap();
        assert!(prove(&ram[..0x2000], layout, true, &input, &expected).is_err());
        for i in [0x10, 0x11, 0x14, 0x18f, 0x1a, 0x1a0, 0x1fff, 0x21ff] {
            ram[i] ^= 1;
            assert!(prove(&ram, layout, true, &input, &expected).is_err());
            ram[i] ^= 1;
        }
    }

    #[test]
    fn nominal_hv_includes_setup_once_and_rejects_ambiguous_fields() {
        let mut ram = [0; 0x100];
        let layout = LAYOUTS[0];
        assert!(timing(&ram, layout).is_err());
        for i in 0..8 {
            ram[0x42 + i * 4] = ((260 + i) % 262) as u8;
            ram[0x43 + i * 4] = (((260 + i) % 262) >> 8) as u8;
            if i >= 2 {
                ram[0x80 + i] = 128;
                ram[0x90 + i] = 128;
            }
        }
        let receipt = timing(&ram, layout).unwrap();
        assert!(receipt.contains("16 rows 2728") && receipt.contains("256 rows 8184"));
        ram[0x92] = 0;
        ram[0x81] = 128;
        assert!(
            timing(&ram, layout)
                .unwrap()
                .contains("within latches [1, 2]")
        );
        ram[0x93] = 0;
        assert!(timing(&ram, layout).unwrap_err().contains("ambiguous"));
        ram[0x93] = 128;
        ram[0x82] = 0;
        assert!(timing(&ram, layout).unwrap_err().contains("parity"));
        assert!(timing(&ram[..0x80], layout).is_err());
    }
}
