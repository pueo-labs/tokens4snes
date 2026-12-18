//! 4 MiB HiROM ($31), 6 MiB ExHiROM ($35, D24) board verification, kit runtime,
//! stock terminal/sequence board hosting, and LoROM vs HiROM FastROM packed-weight
//! fetch comparison (#105).

use std::fs;
use std::path::Path;

use crate::audit::find_tool;
use crate::convert;
use crate::emu;
use crate::flag_path;
use crate::layout;
use crate::lifecycle;
use crate::macbench::run_tool;
use crate::projection;
use crate::ref_model::{IntTransformer, Tokenizer};
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};

const MARKER: &[u8] = b"TOKENS4SNES-BOARDS\0";
const HIROM_4M_BYTES: usize = 4 * 1024 * 1024;
const SRAM_32K_BYTES: usize = 32 * 1024;
const FETCH_ROWS: usize = 256;
const FETCH_COLS: usize = 192;
const FETCH_BYTES: usize = FETCH_ROWS * FETCH_COLS; // 49,152 bytes (48 KiB)
const LOROM_BANK1_COLS: usize = 128; // 32768 / 256 = 128 transposed columns fit in one 32 KiB bank

/// Host a 512 KiB FastROM LoROM ($30) cartridge onto a 4 MiB FastROM HiROM ($31) board
/// with 32 KiB battery SRAM ($02 / $05).
///
/// Each 32 KiB FastROM bank `b` in `$80..$8F:8000-$FFFF` maps to file offset
/// `b * 0x10000 + 0x8000..0xFFFF` on HiROM, leaving the lower 32 KiB of banks `$C0..$CF`
/// and all 48 banks `$D0..$FF` (3.5 MiB total) free for larger custom models.
pub(crate) fn wrap_fastrom_lorom_to_hirom4m(lorom: &[u8]) -> Result<Vec<u8>, String> {
    let report = sfc::inspect(lorom)?;
    if report.map != RomMap::Lo || !report.fastrom || lorom.len() != 512 * 1024 {
        return Err(format!(
            "HiROM 4M board wrapper requires a 512 KiB FastROM LoROM ($30), got {} (${:02X}, {} bytes)",
            report.map.name(),
            report.map_mode,
            lorom.len()
        ));
    }
    let mut hi = vec![0xFFu8; HIROM_4M_BYTES];
    for bank in 0..16usize {
        let src = bank * 0x8000;
        let dst = bank * 0x10000 + 0x8000;
        hi[dst..dst + 0x8000].copy_from_slice(&lorom[src..src + 0x8000]);
    }
    let hdr = sfc::HIROM_HEADER;
    hi[hdr + 0x15] = 0x31; // FastROM HiROM
    hi[hdr + 0x16] = 0x02; // ROM + RAM + battery
    hi[hdr + 0x17] = 12; // 4 MiB
    hi[hdr + 0x18] = 5; // 32 KiB battery SRAM
    sfc::fix_checksum(&mut hi, RomMap::Hi)?;
    sfc::preflight(&hi)?;
    BoardProfile::HiRom4M.verify(&hi)?;
    Ok(hi)
}

fn assemble_board(
    repo: &Path,
    src_rel: &str,
    cfg_rel: &str,
    defines: &[&str],
    marker: &[u8],
) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("boards")?;
    let obj = temp.path().join("board.o");
    let linked = temp.path().join("board.sfc");
    let src = repo.join(src_rel);
    let inc = repo.join("src");
    let cfg = repo.join(cfg_rel);
    let mut ca_args = vec![
        "--cpu",
        "65816",
        "-I",
        inc.to_str().ok_or("src path is not UTF-8")?,
    ];
    for def in defines {
        ca_args.push("-D");
        ca_args.push(def);
    }
    ca_args.extend([
        "-o",
        obj.to_str().ok_or("obj path is not UTF-8")?,
        src.to_str().ok_or("src path is not UTF-8")?,
    ]);
    run_tool(&ca65, &ca_args)?;
    run_tool(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path is not UTF-8")?,
            "-o",
            linked.to_str().ok_or("out path is not UTF-8")?,
            obj.to_str().ok_or("obj path is not UTF-8")?,
        ],
    )?;
    let rom = fs::read(&linked).map_err(|e| format!("read linked board ROM: {e}"))?;
    if !rom.windows(marker.len()).any(|w| w == marker) {
        return Err(format!("linked board ROM {src_rel} is missing expected marker"));
    }
    Ok(rom)
}

fn stamp_u16(rom: &mut [u8], off: usize, val: u16) {
    rom[off..off + 2].copy_from_slice(&val.to_le_bytes());
}

fn read_u16(buf: &[u8], off: usize) -> Result<u16, String> {
    let bytes = buf
        .get(off..off + 2)
        .ok_or_else(|| format!("missing word at offset 0x{off:X}"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn build_hirom_4m(repo: &Path) -> Result<Vec<u8>, String> {
    let mut rom = assemble_board(
        repo,
        "src/bench_boards.s",
        "cfg/hirom4m.cfg",
        &["BOARD_HIROM4M"],
        MARKER,
    )?;
    // Distinct sentinels across low/high halves, 2 MiB boundary, SlowROM mirror and 4 MiB ceiling.
    stamp_u16(&mut rom, 0x00_0000, 0x11C0);
    stamp_u16(&mut rom, 0x01_9000, 0x2281);
    stamp_u16(&mut rom, 0x1F_0000, 0x33DF);
    stamp_u16(&mut rom, 0x1F_8000, 0x449F);
    stamp_u16(&mut rom, 0x3D_0000, 0x557D);
    stamp_u16(&mut rom, 0x3F_0000, 0x66FF);
    stamp_u16(&mut rom, 0x3F_F000, 0x77FF);
    sfc::fix_checksum(&mut rom, RomMap::Hi)?;
    sfc::preflight(&rom)?;
    BoardProfile::HiRom4M.verify(&rom)?;
    Ok(rom)
}

fn check_hirom_4m(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = build_hirom_4m(repo)?;

    let mut sram = vec![0u8; SRAM_32K_BYTES];
    let run = emu::drive_battery_until(core, &rom, (0x10, 1), 30, |_| 0, &mut sram)?;
    if run.wram.get(0x10) != Some(&1) || run.wram.get(0x12) != Some(&0x80) || run.wram.get(0x14) != Some(&1) {
        return Err(format!(
            "HiROM 4M board probe status mismatch: done={:?} pbr={:?} mode={:?}",
            run.wram.get(0x10),
            run.wram.get(0x12),
            run.wram.get(0x14)
        ));
    }
    let expected_rom: [(&str, usize, u16); 10] = [
        ("$C0:0000", 0x0400, 0x11C0),
        ("$40:0000 SlowROM mirror", 0x0402, 0x11C0),
        ("$C1:9000", 0x0404, 0x2281),
        ("$81:9000 FastROM mirror", 0x0406, 0x2281),
        ("$01:9000 SlowROM mirror", 0x0408, 0x2281),
        ("$DF:0000 2 MiB", 0x040A, 0x33DF),
        ("$9F:8000 2 MiB mirror", 0x040C, 0x449F),
        ("$7D:0000 SlowROM top mirror", 0x040E, 0x557D),
        ("$FF:0000 last bank", 0x0410, 0x66FF),
        ("$FF:F000 4 MiB ceiling", 0x0412, 0x77FF),
    ];
    for (label, off, want) in expected_rom {
        let got = read_u16(&run.wram, off)?;
        if got != want {
            return Err(format!("HiROM 4M ROM probe {label}: expected ${want:04X}, got ${got:04X}"));
        }
    }
    let expected_sram: [(&str, usize, u16); 13] = [
        ("$B0:6000", 0x0420, 0xA001),
        ("$B0:7FFE", 0x0422, 0xA002),
        ("$B1:6000", 0x0424, 0xA101),
        ("$B1:7FFE", 0x0426, 0xA102),
        ("$B2:6000", 0x0428, 0xA201),
        ("$B2:7FFE", 0x042A, 0xA202),
        ("$B3:6000", 0x042C, 0xA301),
        ("$B3:7FFE", 0x042E, 0xA302),
        ("$30:6000 mirror", 0x0430, 0xA001),
        ("$31:6000 mirror", 0x0432, 0xA101),
        ("$32:6000 mirror", 0x0434, 0xA201),
        ("$33:6000 mirror", 0x0436, 0xA301),
        ("$B4:6000 32 KiB wrap", 0x0438, 0xA001),
    ];
    for (label, off, want) in expected_sram {
        let got = read_u16(&run.wram, off)?;
        if got != want {
            return Err(format!("HiROM 4M SRAM probe {label}: expected ${want:04X}, got ${got:04X}"));
        }
    }
    for (bank, base_tag) in [(0usize, 0xA000u16), (1, 0xA100), (2, 0xA200), (3, 0xA300)] {
        let lo = read_u16(&sram, bank * 0x2000)?;
        let hi = read_u16(&sram, bank * 0x2000 + 0x1FFE)?;
        if lo != base_tag + 1 || hi != base_tag + 2 {
            return Err(format!(
                "HiROM 4M battery SRAM bank {bank} persistence mismatch: got ${lo:04X}/${hi:04X}"
            ));
        }
    }
    Ok(format!(
        "HiROM 4 MiB ($31): 10 ROM bank/mirror probes, 4x8 KiB non-aliasing battery SRAM + mirror/wrap pass, SHA-256 {}",
        sfc::sha256_hex(&rom)
    ))
}

fn build_exhirom_6m(repo: &Path) -> Result<Vec<u8>, String> {
    let mut rom = assemble_board(
        repo,
        "src/bench_boards.s",
        "cfg/exhirom6m.cfg",
        &["BOARD_EXHIROM6M"],
        MARKER,
    )?;
    // Lower 4 MiB FastROM ($C0-$FF / $80-$BF:8000) vs upper 2 MiB SlowROM ($40-$5F / $00-$1F:8000).
    stamp_u16(&mut rom, 0x00_0000, 0xE001);
    stamp_u16(&mut rom, 0x01_9000, 0xE002);
    stamp_u16(&mut rom, 0x1F_0000, 0xE003);
    stamp_u16(&mut rom, 0x3F_0000, 0xE004);
    stamp_u16(&mut rom, 0x3F_F000, 0xE005);
    stamp_u16(&mut rom, 0x40_0000, 0xE101);
    stamp_u16(&mut rom, 0x41_9000, 0xE102);
    stamp_u16(&mut rom, 0x4F_0000, 0xE103);
    stamp_u16(&mut rom, 0x5F_0000, 0xE104);
    stamp_u16(&mut rom, 0x5F_F000, 0xE105);
    sfc::fix_checksum(&mut rom, RomMap::ExHi)?;
    sfc::preflight(&rom)?;
    BoardProfile::ExHiRom6M.verify(&rom)?;
    Ok(rom)
}

fn check_exhirom_6m(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = build_exhirom_6m(repo)?;

    let mut sram = vec![0u8; SRAM_32K_BYTES];
    let run = emu::drive_battery_until(core, &rom, (0x10, 1), 30, |_| 0, &mut sram)?;
    if run.wram.get(0x10) != Some(&1) || run.wram.get(0x12) != Some(&0x80) || run.wram.get(0x14) != Some(&2) {
        return Err(format!(
            "ExHiROM 6M board probe status mismatch: done={:?} pbr={:?} mode={:?}",
            run.wram.get(0x10),
            run.wram.get(0x12),
            run.wram.get(0x14)
        ));
    }
    let expected_rom: [(&str, usize, u16); 15] = [
        ("$C0:0000 lower 4M", 0x0400, 0xE001),
        ("$C1:9000 lower 4M high", 0x0402, 0xE002),
        ("$81:9000 FastROM mirror (A23=1)", 0x0404, 0xE002),
        ("$DF:0000 2 MiB", 0x0406, 0xE003),
        ("$FF:0000 lower 4M top low", 0x0408, 0xE004),
        ("$FF:F000 lower 4M top high", 0x040A, 0xE005),
        ("$BF:F000 FastROM top mirror", 0x040C, 0xE005),
        ("$40:0000 upper 2M start (A23=0)", 0x040E, 0xE101),
        ("$60:0000 upper 2M mirror", 0x0410, 0xE101),
        ("$41:9000 upper 2M bank 1", 0x0412, 0xE102),
        ("$01:9000 SlowROM mirror (A23=0)", 0x0414, 0xE102),
        ("$4F:0000 5 MiB", 0x0416, 0xE103),
        ("$5F:0000 6 MiB last bank", 0x0418, 0xE104),
        ("$5F:F000 6 MiB ceiling", 0x041A, 0xE105),
        ("$1F:F000 SlowROM top mirror", 0x041C, 0xE105),
    ];
    for (label, off, want) in expected_rom {
        let got = read_u16(&run.wram, off)?;
        if got != want {
            return Err(format!("ExHiROM 6M ROM probe {label}: expected ${want:04X}, got ${got:04X}"));
        }
    }
    let expected_sram: [(&str, usize, u16); 9] = [
        ("$B0:6000", 0x0420, 0xB001),
        ("$B0:7FFE", 0x0422, 0xB002),
        ("$B1:6000", 0x0424, 0xB101),
        ("$B1:7FFE", 0x0426, 0xB102),
        ("$B2:6000", 0x0428, 0xB201),
        ("$B2:7FFE", 0x042A, 0xB202),
        ("$B3:6000", 0x042C, 0xB301),
        ("$B3:7FFE", 0x042E, 0xB302),
        ("$B4:6000 32 KiB wrap", 0x0430, 0xB001),
    ];
    for (label, off, want) in expected_sram {
        let got = read_u16(&run.wram, off)?;
        if got != want {
            return Err(format!("ExHiROM 6M SRAM probe {label}: expected ${want:04X}, got ${got:04X}"));
        }
    }
    for (bank, base_tag) in [(0usize, 0xB000u16), (1, 0xB100), (2, 0xB200), (3, 0xB300)] {
        let lo = read_u16(&sram, bank * 0x2000)?;
        let hi = read_u16(&sram, bank * 0x2000 + 0x1FFE)?;
        if lo != base_tag + 1 || hi != base_tag + 2 {
            return Err(format!(
                "ExHiROM 6M battery SRAM bank {bank} persistence mismatch: got ${lo:04X}/${hi:04X}"
            ));
        }
    }
    Ok(format!(
        "ExHiROM 6 MiB ($35, D24): 15 ROM probes across lower 4M FastROM + upper 2M SlowROM, 4x8 KiB non-aliasing battery SRAM pass, SHA-256 {}",
        sfc::sha256_hex(&rom)
    ))
}

fn build_kit_runtime_hirom(repo: &Path) -> Result<Vec<u8>, String> {
    let mut rom = assemble_board(
        repo,
        "src/bench_lifecycle.s",
        "cfg/hirom4m.cfg",
        &["ALT_PAGE", "BANKED_KIT", "HIROM4M"],
        b"TOKENS4SNES-LIFECYCLE\0",
    )?;
    sfc::fix_checksum(&mut rom, RomMap::Hi)?;
    sfc::preflight(&rom)?;
    BoardProfile::HiRom4M.verify(&rom)?;
    Ok(rom)
}

fn check_kit_runtime_hirom(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = build_kit_runtime_hirom(repo)?;
    let run = emu::drive(core, &rom, Some((0x10, 1)), 12, false, None)?;
    lifecycle::compare(&run.wram)?;
    if run.wram.get(0x22) != Some(&0xC1) {
        return Err(format!(
            "HiROM 4M kit runtime expected backend PBR=$C1, got {:?}",
            run.wram.get(0x22)
        ));
    }
    Ok(format!(
        "Kit runtime on 4 MiB HiROM ($31): 8 ABI lifecycle cases match via JSL into PBR=$C1, SHA-256 {}",
        sfc::sha256_hex(&rom)
    ))
}

const SYNTH_SEQ_PROMPT: [usize; 1] = [1];
const SYNTH_SEQ_COUNT: u16 = 4;

/// The synthetic 5-layer sequence cartridge hosted on 4 MiB HiROM. `dir` holds
/// the tables `projection::synthetic_pack` wrote for `pack`.
fn build_synthetic_hirom_sequence(
    repo: &Path,
    dir: &Path,
    pack: &layout::Packed,
) -> Result<Vec<u8>, String> {
    let dispatch = [0, 7, 511, 200, 4];
    let lorom = projection::build_sequence_rom(
        repo,
        dir,
        pack,
        true,
        &dispatch,
        SYNTH_SEQ_COUNT,
        &SYNTH_SEQ_PROMPT,
    )?;
    wrap_fastrom_lorom_to_hirom4m(&lorom)
}

fn check_synthetic_hirom_sequence(repo: &Path, core: &Path) -> Result<String, String> {
    let scratch = Scratch::new("hirom-synth-seq")?;
    let pack = projection::synthetic_pack(scratch.path())?;
    let prompt = SYNTH_SEQ_PROMPT;
    let count = SYNTH_SEQ_COUNT;
    let mut model = IntTransformer::load(scratch.path())?;
    let mut residuals = Vec::new();
    let mut ids = Vec::new();
    let mut logits = Vec::new();
    let mut next = 1usize;
    for pos in 0..usize::from(count) {
        let tok = prompt.get(pos).copied().unwrap_or(next);
        logits = model.forward_layers(tok, pos, &mut residuals);
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
    }
    let cache = model.pack_prefix_kv(usize::from(count))?;
    let hirom = build_synthetic_hirom_sequence(repo, scratch.path(), &pack)?;
    let run = emu::drive_sequence(core, &hirom, count, false, None)?;
    projection::verify_sequence(&run.wram, &ids, &cache, &logits, 0, 0)?;
    let crc = projection::verify_layer_trace(&run.wram, &residuals, &ids, prompt.len(), 0)?;
    Ok(format!(
        "Synthetic 5-layer sequence on 4 MiB HiROM ($31): {count} positions, {} KV bytes, 512 logits, CRC {crc:04X} matched after {} frames, SHA-256 {}",
        cache.len(),
        run.frames,
        sfc::sha256_hex(&hirom)
    ))
}

fn fetch_payload() -> (Vec<u8>, [u8; FETCH_ROWS], u16) {
    // Column-major layout (col * 256 + row) matching bench_ternary.s transposed packed columns.
    let mut data = vec![0u8; FETCH_BYTES];
    for c in 0..FETCH_COLS {
        for r in 0..FETCH_ROWS {
            data[c * FETCH_ROWS + r] =
                (r.wrapping_mul(131).wrapping_add(c.wrapping_mul(17)) ^ (r ^ c)) as u8;
        }
    }
    let mut expected_rows = [0u8; FETCH_ROWS];
    let mut total = 0u16;
    for r in 0..FETCH_ROWS {
        let mut acc = 0u8;
        let mut carry = 0u16;
        for k in 0..(FETCH_COLS / 2) {
            let sum = u16::from(acc) + u16::from(data[(2 * k) * FETCH_ROWS + r]) + carry;
            acc = sum as u8;
            carry = sum >> 8;
            acc ^= data[(2 * k + 1) * FETCH_ROWS + r];
        }
        expected_rows[r] = acc;
        total = total.wrapping_add(u16::from(acc));
    }
    (data, expected_rows, total)
}

#[derive(Debug)]
struct Stamp {
    nmi: u16,
    h: u16,
    v: u16,
    field: u8,
}

impl Stamp {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let (h, v) = emu::hv_counters(&bytes[2..6]).ok_or("invalid NTSC board bench H/V counters")?;
        if bytes[6] & 0x10 != 0 {
            return Err("board bench timing requires NTSC".into());
        }
        Ok(Self {
            nmi: u16::from_le_bytes([bytes[0], bytes[1]]),
            h,
            v,
            field: bytes[6] >> 7,
        })
    }

    fn master_clocks(&self, end: &Self, max_frames: u32) -> Result<(u32, u64), String> {
        let serial = |s: &Self| i32::from(s.nmi) + i32::from(s.v < 225);
        let frames = u32::try_from(serial(end) - serial(self))
            .map_err(|_| "board bench frame counter went backwards")?;
        if frames > max_frames || u32::from(self.field ^ end.field) != frames % 2 {
            return Err(format!("board bench frame/field mismatch: {self:?} -> {end:?}"));
        }
        let start_dots = i64::from(self.v) * 341 + i64::from(self.h);
        let end_dots = i64::from(frames) * 262 * 341 + i64::from(end.v) * 341 + i64::from(end.h);
        let dots = end_dots
            .checked_sub(start_dots)
            .filter(|&d| d > 0)
            .ok_or("board bench elapsed dots not positive")?;
        let lines = (frames * 262 + u32::from(end.v)).saturating_sub(u32::from(self.v));
        Ok((lines, (dots as u64) * 4))
    }
}

struct FetchResult {
    label: &'static str,
    clocks: u64,
    lines: u32,
    pad_bytes: usize,
    bank_switches: usize,
    sha256: String,
}

const FETCH_MODES: [(&str, &str, &str, RomMap, usize, usize); 4] = [
    ("HiROM FastROM linear ($C1:4000)", "FETCH_MODE=1", "cfg/hirom4m.cfg", RomMap::Hi, 0, 0),
    ("LoROM FastROM bank-switched ($81/$82)", "FETCH_MODE=2", "cfg/lorom256.cfg", RomMap::Lo, 0, 512),
    ("LoROM FastROM long-indexed ($81/$82)", "FETCH_MODE=3", "cfg/lorom256.cfg", RomMap::Lo, 0, 0),
    ("ExHiROM SlowROM upper-2M ($41:4000)", "FETCH_MODE=4", "cfg/exhirom6m.cfg", RomMap::ExHi, 0, 0),
];

/// One packed-weight fetch cartridge, `idx` indexing `FETCH_MODES`.
fn build_fetch_rom(repo: &Path, idx: usize, payload: &[u8]) -> Result<Vec<u8>, String> {
    let (_, def, cfg, map, _, _) = FETCH_MODES[idx];
    let mut rom = assemble_board(repo, "src/bench_boards.s", cfg, &[def], MARKER)?;
    match idx {
        0 => rom[0x01_4000..0x01_4000 + FETCH_BYTES].copy_from_slice(payload),
        1 | 2 => {
            let b1_bytes = LOROM_BANK1_COLS * FETCH_ROWS;
            rom[0x00_8000..0x00_8000 + b1_bytes].copy_from_slice(&payload[..b1_bytes]);
            rom[0x01_0000..0x01_0000 + (FETCH_BYTES - b1_bytes)]
                .copy_from_slice(&payload[b1_bytes..]);
        }
        3 => rom[0x41_4000..0x41_4000 + FETCH_BYTES].copy_from_slice(payload),
        _ => unreachable!(),
    }
    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Labelled SHA-256 digests of the cartridges `board-check` replays without a
/// weight file. The two `--stock-replay` cartridges need the local checkpoint
/// and are not built here.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = vec![
        ("HiROM 4 MiB board probe".to_string(), sfc::sha256_hex(&build_hirom_4m(repo)?)),
        ("ExHiROM 6 MiB board probe".to_string(), sfc::sha256_hex(&build_exhirom_6m(repo)?)),
        (
            "kit runtime on 4 MiB HiROM".to_string(),
            sfc::sha256_hex(&build_kit_runtime_hirom(repo)?),
        ),
    ];
    let scratch = Scratch::new("hirom-synth-seq-digest")?;
    let pack = projection::synthetic_pack(scratch.path())?;
    out.push((
        "synthetic 5-layer sequence on 4 MiB HiROM".to_string(),
        sfc::sha256_hex(&build_synthetic_hirom_sequence(repo, scratch.path(), &pack)?),
    ));
    let (payload, _, _) = fetch_payload();
    for (idx, mode) in FETCH_MODES.iter().enumerate() {
        out.push((
            format!("fetch {}", mode.0),
            sfc::sha256_hex(&build_fetch_rom(repo, idx, &payload)?),
        ));
    }
    Ok(out)
}

fn run_fetch_comparison(repo: &Path, core: &Path) -> Result<Vec<FetchResult>, String> {
    let (payload, expected_rows, expected_sum) = fetch_payload();
    let mut out = Vec::with_capacity(FETCH_MODES.len());
    for (idx, &(label, _, _, _, pad_bytes, bank_switches)) in FETCH_MODES.iter().enumerate() {
        let rom = build_fetch_rom(repo, idx, &payload)?;
        let run = emu::run_core(core, &rom, 0x10, 1, 120, false)?;
        if run.wram.get(0x10) != Some(&1) || run.wram.get(0x12) != Some(&0x80) {
            return Err(format!("{label}: incomplete or wrong PBR"));
        }
        let got_rows = run.wram.get(0x0500..0x0500 + FETCH_ROWS).ok_or("missing row digests")?;
        if got_rows != expected_rows {
            return Err(format!("{label}: per-row packed-weight digest mismatch"));
        }
        let got_sum = read_u16(&run.wram, 0x0016)?;
        if got_sum != expected_sum {
            return Err(format!("{label}: sum ${got_sum:04X} != ${expected_sum:04X}"));
        }
        let marks = run.wram.get(0x0030..0x003E).ok_or("missing H/V marks")?;
        let start = Stamp::decode(&marks[0..7])?;
        let end = Stamp::decode(&marks[7..14])?;
        let (lines, clocks) = start.master_clocks(&end, run.frames + 2)?;
        out.push(FetchResult {
            label,
            clocks,
            lines,
            pad_bytes,
            bank_switches,
            sha256: sfc::sha256_hex(&rom),
        });
    }
    // Monotonic hardware guarantees:
    // HiROM linear <= LoROM bank-switched < LoROM long-indexed, and HiROM linear < ExHiROM upper SlowROM.
    if out[0].clocks > out[1].clocks {
        return Err(format!(
            "HiROM linear ({}) exceeded LoROM bank-switched ({})",
            out[0].clocks, out[1].clocks
        ));
    }
    if out[1].clocks >= out[2].clocks {
        return Err(format!(
            "LoROM bank-switched ({}) did not beat LoROM long-indexed ({})",
            out[1].clocks, out[2].clocks
        ));
    }
    if out[0].clocks >= out[3].clocks {
        return Err(format!(
            "HiROM FastROM linear ({}) did not beat ExHiROM SlowROM upper-2M ({})",
            out[0].clocks, out[3].clocks
        ));
    }
    Ok(out)
}

fn check_stock_hirom_replay(repo: &Path, core: &Path, args: &[String]) -> Result<Vec<String>, String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let scratch = Scratch::new("hirom-stock")?;
    convert::convert_stock(&model, &tok, scratch.path(), false, false)?;
    let pack = layout::from_tables(scratch.path())?;
    let tokenizer = Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let dispatch = crate::tools::dispatch_rows(&tokenizer)?;

    // 1. Stock 8-token BOS sequence on 4 MiB FastROM HiROM ($31).
    let seq_count = 8u16;
    let mut reference = IntTransformer::load(scratch.path())?;
    let mut residuals = Vec::new();
    let mut ids = Vec::new();
    let mut logits = Vec::new();
    let mut next = 1usize;
    for pos in 0..usize::from(seq_count) {
        let token = if pos == 0 { 1 } else { next };
        logits = reference.forward_layers(token, pos, &mut residuals);
        next = reference.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
    }
    let cache = reference.pack_prefix_kv(usize::from(seq_count))?;
    let seq_lorom = projection::build_sequence_rom(repo, scratch.path(), &pack, true, &dispatch, seq_count, &[1])?;
    let seq_hirom = wrap_fastrom_lorom_to_hirom4m(&seq_lorom)?;
    let seq_run = emu::drive_sequence(core, &seq_hirom, seq_count, false, None)?;
    projection::verify_sequence(&seq_run.wram, &ids, &cache, &logits, 0, 0)?;
    let seq_crc = projection::verify_layer_trace(&seq_run.wram, &residuals, &ids, 1, 0)?;

    // 2. Stock terminal ("AS" controller replay, 6 positions) on 4 MiB FastROM HiROM ($31).
    let term_count = 6u16;
    let prompt = tokenizer.encode("AS", true, false);
    let mut term_ref = IntTransformer::load(scratch.path())?;
    let mut term_res = Vec::new();
    let mut term_ids = Vec::new();
    let mut term_logits = Vec::new();
    let mut term_next = 1usize;
    for pos in 0..usize::from(term_count) {
        let token = prompt.get(pos).copied().unwrap_or(term_next);
        term_logits = term_ref.forward_layers(token, pos, &mut term_res);
        term_next = term_ref.sample_next(&term_logits, 1, 16, 0, &[], false).0;
        term_ids.push(term_next);
    }
    let term_cache = term_ref.pack_prefix_kv(usize::from(term_count))?;
    let term_lorom = projection::build_keyboard_rom(repo, scratch.path(), &pack, true, &dispatch, term_count, &tokenizer)?;
    let term_hirom = wrap_fastrom_lorom_to_hirom4m(&term_lorom)?;
    let term_run = emu::inspected_turn(core, &term_hirom, term_count, "AS", projection::editor_buttons)?;
    let skipped = prompt.len() - 1;
    projection::verify_sequence(&term_run.wram, &term_ids, &term_cache, &term_logits, skipped, 0)?;
    let term_crc = projection::verify_layer_trace(&term_run.wram, &term_res, &term_ids, prompt.len(), 0)?;
    let mut decoded = String::new();
    let mut prev = *prompt.last().ok_or("missing prompt")?;
    for &id in &term_ids[prompt.len() - 1..] {
        if id != 1 && id != 2 {
            decoded.push_str(&tokenizer.decode(prev, id));
        }
        prev = id;
    }
    emu::reading_page(
        term_run.frame.as_ref().ok_or("missing HiROM terminal frame")?,
        "AS",
        "",
        Some(&decoded),
        usize::from(term_count),
        usize::from(term_count),
    )?;

    Ok(vec![
        format!(
            "Stock 8-token BOS on 4 MiB HiROM ($31): T1/T2 matched after {} frames, IDs {:?}, {} KV bytes, CRC {seq_crc:04X}, SHA-256 {}",
            seq_run.frames,
            ids,
            cache.len(),
            sfc::sha256_hex(&seq_hirom)
        ),
        format!(
            "Stock terminal on 4 MiB HiROM ($31): T1/T2 + framebuffer matched for AS -> {decoded:?} after {} frames, continuation {:?}, CRC {term_crc:04X}, SHA-256 {}",
            term_run.frames,
            &term_ids[prompt.len() - 1..],
            sfc::sha256_hex(&term_hirom)
        ),
    ])
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("board-check requires --core <libretro.so>")?;
    let mut lines = vec![
        check_hirom_4m(repo, &core)?,
        check_exhirom_6m(repo, &core)?,
        check_kit_runtime_hirom(repo, &core)?,
        check_synthetic_hirom_sequence(repo, &core)?,
    ];
    let fetches = run_fetch_comparison(repo, &core)?;
    let base_clocks = fetches[0].clocks as f64;
    lines.push(format!(
        "Packed-weight fetch (48 KiB = {FETCH_ROWS}x{FETCH_COLS} bytes, T0 exact across all 256 rows):"
    ));
    for r in &fetches {
        let per_byte = r.clocks as f64 / FETCH_BYTES as f64;
        let delta_byte = (r.clocks as f64 - base_clocks) / FETCH_BYTES as f64;
        lines.push(format!(
            "  {}: {} master clocks ({:.3} clk/byte, {:+.3} vs HiROM linear, {} scanlines, {} switches, {} pad bytes, SHA-256 {})",
            r.label, r.clocks, per_byte, delta_byte, r.lines, r.bank_switches, r.pad_bytes, r.sha256
        ));
    }
    if args.iter().any(|a| a == "--stock-replay") {
        lines.extend(check_stock_hirom_replay(repo, &core, args)?);
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_fastrom_lorom_places_16_banks_in_upper_halves_of_4m_hirom() {
        let mut lorom = vec![0xEAu8; 512 * 1024];
        // Valid FastROM LoROM boot at $00:8000: SEI CLC XCE CLD LDA #1 STA $420D JML $80:8010; STP; RTI.
        lorom[0x0000..0x000D].copy_from_slice(&[
            0x78, 0x18, 0xFB, 0xD8, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x10, 0x80, 0x80,
        ]);
        lorom[0x0010] = 0xDB;
        lorom[0x0020] = 0x40;
        for bank in 1..16usize {
            lorom[bank * 0x8000] = bank as u8;
            lorom[bank * 0x8000 + 0x7FFF] = 0xF0 | (bank as u8);
        }
        let hdr = sfc::LOROM_HEADER;
        lorom[hdr..hdr + 21].copy_from_slice(b"STOCK FASTROM TEST   ");
        lorom[hdr + 0x15] = 0x30;
        lorom[hdr + 0x16] = 0x00;
        lorom[hdr + 0x17] = 9; // 512 KiB
        lorom[hdr + 0x18] = 0;
        lorom[hdr + 0x19] = 1;
        lorom[hdr + 0x2A..hdr + 0x2C].copy_from_slice(&0x8020u16.to_le_bytes());
        lorom[hdr + 0x3C..hdr + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        sfc::fix_lorom_checksum(&mut lorom).unwrap();

        let hi = wrap_fastrom_lorom_to_hirom4m(&lorom).unwrap();
        assert_eq!(hi.len(), HIROM_4M_BYTES);
        let rep = sfc::inspect(&hi).unwrap();
        assert_eq!(rep.map, RomMap::Hi);
        assert_eq!(rep.map_mode, 0x31);
        assert_eq!(rep.chipset, 0x02);
        assert_eq!(rep.rom_size_byte, 12);
        assert_eq!(rep.ram_size_byte, 5);
        for bank in 1..16usize {
            let off = bank * 0x10000 + 0x8000;
            assert_eq!(hi[off], bank as u8);
            assert_eq!(hi[off + 0x7FFF], 0xF0 | (bank as u8));
            assert_eq!(hi[bank * 0x10000], 0xFF);
        }
    }
}
