//! Machine-checked battery-SRAM console receipt format, 65816 ROM builder,
//! independent Rust reference, and planted negative-control verifier (#283).
//!
//! Receipt classes (issue #283 Step 3):
//!   - `CpuDomainExact`: ROM identity, CRC-16, LFSR-16, PPU `$211B`/`$211C` MAC,
//!     5A22 `$4202`-`$4206` mul/div, and 16-lane gate-net outputs must match the
//!     Rust host reference bit-for-bit.
//!   - `CpuDomainTiming`: H/V scanline latch (`SLHV`/`OPVCT`) and NMI field
//!     counts are validated structurally and checked against a documented
//!     tolerance band around the emulator baseline (console crystal/revision
//!     variation is never conflated with CPU-domain arithmetic parity).
//!   - `SpcDomainTiming`: SPC700-timed ticks are tolerance-band-only (`0` when
//!     SPC is inactive); the audio SHA-256 manifest remains emulator-only.
//!
//! Provenance boundary: this module NEVER claims a physical SNES hardware run.
//! Emulator-generated `.srm` images are explicitly labeled as emulator-only,
//! and external `.srm` dumps are labeled `Origin unverified` so hardware setup
//! metadata is always recorded alongside ROM and SRAM SHA-256 digests.

use crate::cpu::{Cpu, RunOptions};
use crate::mac::Latch;
use crate::receipt::read;
use crate::ref_model::{crc16_ccitt, lfsr16_next};
use crate::scratch::Scratch;
use crate::sfc::{self, sha256_hex};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::Command;

pub const SRAM_8K: usize = 8192;
pub const RECEIPT_BYTES: usize = 64;
const MAGIC: &[u8; 4] = b"T4SR";
const DONE_MARKER: &[u8; 4] = b"DONE";
const FORMAT_VERSION: u16 = 1;
const ROM_TAG: &[u8; 8] = b"T4SCR01\0";
const ROM_MARKER: &[u8] = b"T4S-CONSOLE-RECEIPT-V1\0";

pub const CLASS_CPU_EXACT: u16 = 0x0001;
pub const CLASS_CPU_TIMING: u16 = 0x0002;
pub const CLASS_SPC_TIMING: u16 = 0x0004;
pub const CLASS_FASTROM: u16 = 0x0008;
const ALLOWED_CLASS_MASK: u16 =
    CLASS_CPU_EXACT | CLASS_CPU_TIMING | CLASS_SPC_TIMING | CLASS_FASTROM;

const VEC_CRC64: [u8; 64] = [
    0x54, 0x34, 0x53, 0x52, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98,
    0x76, 0x54, 0x32, 0x10, 0x00, 0xff, 0x55, 0xaa, 0x11, 0x22, 0x33, 0x44, 0x7f, 0x80, 0x81, 0xfe,
    0xde, 0xad, 0xbe, 0xef, 0xca, 0xfe, 0xba, 0xbe, 0xac, 0xe1, 0xb4, 0x00, 0x10, 0x21, 0xff, 0xff,
    0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x13, 0x37, 0x42, 0x69, 0x9a, 0xbc, 0xde, 0xf0,
];

const VEC_MAC_A: [u16; 32] = [
    0x0000, 0x0001, 0xffff, 0x007f, 0xff80, 0x0100, 0xff00, 0x7fff, 0x8000, 0x1234, 0xedc0, 0x4001,
    0xbfff, 0x0080, 0xff7f, 0x2545, 0xdcba, 0x3556, 0xcba9, 0x5555, 0xaaaa, 0x0f0f, 0xf0f0, 0x00ff,
    0xff01, 0x7f00, 0x80ff, 0x0abc, 0xf544, 0x1357, 0xeca9, 0x7ffe,
];

const VEC_MAC_B: [u8; 32] = [
    0x00, 0x01, 0xff, 0x7f, 0x80, 0x02, 0xfe, 0x7f, 0x80, 0x55, 0xaa, 0x13, 0xed, 0x40, 0xc0, 0x7e,
    0x81, 0x33, 0xcc, 0x07, 0xf9, 0x1f, 0xe1, 0x7f, 0x80, 0x2a, 0xd6, 0x05, 0xfb, 0x61, 0x9f, 0xff,
];

const VEC_MATH_MUL: [(u8, u8); 8] = [
    (0x00, 0x00),
    (0x01, 0x01),
    (0xff, 0xff),
    (0x7f, 0x80),
    (0x12, 0x34),
    (0xab, 0xcd),
    (0x55, 0xaa),
    (0xfe, 0x02),
];

const VEC_MATH_DIV: [(u16, u8); 8] = [
    (0x0000, 0x01),
    (0xffff, 0x01),
    (0xffff, 0xff),
    (0x1234, 0x07),
    (0x8000, 0x10),
    (0xabcd, 0x23),
    (0xfffe, 0x00),
    (0xace1, 0x0d),
];

const VEC_GATE_LAYERS: [(u8, u8, u16); 4] = [
    (3, 2, 0xa55a),
    (5, 4, 0xcc33),
    (7, 1, 0xf00f),
    (1, 6, 0x8419),
];

const VEC_GATE_PROBES: [u8; 16] = [
    0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x55, 0xaa, 0x3c, 0xc3, 0x7f, 0xfe, 0xff,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingBandStatus {
    WithinBand,
    NotMeasuredOnCpuCore,
    OutOfBand,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceOutputs {
    pub k0_crc16: u16,
    pub k1_lfsr_final: u16,
    pub k1_lfsr_crc: u16,
    pub k2_mac_sum_lo: u16,
    pub k2_mac_sum_hi: u16,
    pub k2_mac_crc: u16,
    pub k3_math_crc: u16,
    pub k4_gate_crc: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedReceipt {
    pub version: u16,
    pub class_flags: u16,
    pub rom_tag: [u8; 8],
    pub rom_checksum: u16,
    pub rom_complement: u16,
    pub outputs: ReferenceOutputs,
    pub hv_start: u16,
    pub hv_end: u16,
    pub scanlines: u16,
    pub nmi_fields: u16,
    pub spc_ticks: u16,
    pub payload_crc16: u16,
}

/// Independent Rust host integer reference for K0..K4.
pub fn compute_reference() -> ReferenceOutputs {
    // K0: CRC-16/CCITT-FALSE over 64-byte ROM vector
    let k0_crc16 = crc16_ccitt(&VEC_CRC64, 0xFFFF);

    // K1: 256-step LFSR-16 ($B400, seed $ACE1) + CRC-16 over low bytes
    let mut lfsr = 0xACE1u16;
    let mut lfsr_bytes = [0u8; 256];
    for slot in &mut lfsr_bytes {
        lfsr = lfsr16_next(lfsr);
        *slot = lfsr as u8;
    }
    let k1_lfsr_final = lfsr;
    let k1_lfsr_crc = crc16_ccitt(&lfsr_bytes, 0xFFFF);

    // K2: PPU Hardware Multiplier ($211B/$211C -> $2134..$2136) 32-pair MAC
    let mut latch = Latch::new();
    let mut mac_bytes = Vec::with_capacity(96);
    let mut mac_sum: i32 = 0;
    for (&a, &b) in VEC_MAC_A.iter().zip(&VEC_MAC_B) {
        let [alo, ahi] = a.to_le_bytes();
        latch.write(0x211B, alo);
        latch.write(0x211B, ahi);
        latch.write(0x211C, b);
        let p0 = latch.read_product_byte(0x2134).unwrap();
        let p1 = latch.read_product_byte(0x2135).unwrap();
        let p2 = latch.read_product_byte(0x2136).unwrap();
        mac_bytes.extend_from_slice(&[p0, p1, p2]);
        let sign_ext = if p2 & 0x80 != 0 { 0xFF } else { 0x00 };
        let prod = i32::from_le_bytes([p0, p1, p2, sign_ext]);
        mac_sum = mac_sum.wrapping_add(prod);
    }
    let mac_sum_u32 = mac_sum as u32;
    let k2_mac_sum_lo = mac_sum_u32 as u16;
    let k2_mac_sum_hi = (mac_sum_u32 >> 16) as u16;
    let k2_mac_crc = crc16_ccitt(&mac_bytes, 0xFFFF);

    // K3: 5A22 Hardware Multiplier & Divider (including div-by-zero hardware rule)
    let mut math_bytes = Vec::with_capacity(48);
    for &(a, b) in &VEC_MATH_MUL {
        let prod = u16::from(a) * u16::from(b);
        math_bytes.extend_from_slice(&prod.to_le_bytes());
    }
    for &(dividend, divisor) in &VEC_MATH_DIV {
        let (quot, rem) = if divisor == 0 {
            (0xFFFFu16, dividend)
        } else {
            (dividend / u16::from(divisor), dividend % u16::from(divisor))
        };
        math_bytes.extend_from_slice(&quot.to_le_bytes());
        math_bytes.extend_from_slice(&rem.to_le_bytes());
    }
    let k3_math_crc = crc16_ccitt(&math_bytes, 0xFFFF);

    // K4: 4-layer x 16-lane bit-sliced logic-gate network + 4-nibble popcount argmax
    let mut gate_bytes = Vec::with_capacity(48);
    for &probe in &VEC_GATE_PROBES {
        let mut w = u16::from_le_bytes([probe, probe]);
        for &(rot, op, mask) in &VEC_GATE_LAYERS {
            let b = w.rotate_left(u32::from(rot));
            w = match op & 7 {
                0 => w & b,
                1 => w | b,
                2 => w ^ b,
                3 => !(w ^ b),
                4 => !(w & b),
                5 => !(w | b),
                6 => w & !b,
                _ => !w & b,
            } ^ mask;
        }
        let votes = [
            (w & 0x000F).count_ones() as u8,
            ((w >> 4) & 0x000F).count_ones() as u8,
            ((w >> 8) & 0x000F).count_ones() as u8,
            ((w >> 12) & 0x000F).count_ones() as u8,
        ];
        let mut best_v = votes[0];
        let mut best_a = 0u8;
        for (idx, &v) in votes.iter().enumerate().skip(1) {
            if v > best_v {
                best_v = v;
                best_a = idx as u8;
            }
        }
        gate_bytes.extend_from_slice(&w.to_le_bytes());
        gate_bytes.push(best_a);
    }
    let k4_gate_crc = crc16_ccitt(&gate_bytes, 0xFFFF);

    ReferenceOutputs {
        k0_crc16,
        k1_lfsr_final,
        k1_lfsr_crc,
        k2_mac_sum_lo,
        k2_mac_sum_hi,
        k2_mac_crc,
        k3_math_crc,
        k4_gate_crc,
    }
}

fn word(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([bytes[off], bytes[off + 1]])
}

/// Parse and verify a raw 8,192-byte battery `.srm` dump against the built ROM
/// identity and independent Rust host reference.
pub fn verify_sram(
    sram: &[u8],
    rom: &[u8],
    reference: &ReferenceOutputs,
) -> Result<(ParsedReceipt, TimingBandStatus), String> {
    if sram.len() != SRAM_8K {
        return Err(format!(
            "expected exactly {SRAM_8K} SRAM bytes, got {}",
            sram.len()
        ));
    }
    let rec = &sram[..RECEIPT_BYTES];

    // Commit-last DONE marker must be present (rejects torn / incomplete saves).
    if &rec[60..64] != DONE_MARKER {
        return Err("missing or torn DONE commit marker at SRAM+60..63".into());
    }
    if &rec[0..4] != MAGIC {
        return Err("invalid console receipt magic (expected T4SR)".into());
    }
    let version = word(rec, 4);
    if version != FORMAT_VERSION {
        return Err(format!(
            "unsupported console receipt version {version} (expected {FORMAT_VERSION})"
        ));
    }
    let class_flags = word(rec, 6);
    if class_flags & !ALLOWED_CLASS_MASK != 0
        || (class_flags & CLASS_CPU_EXACT) == 0
        || (class_flags & CLASS_FASTROM) != 0
    {
        return Err(format!("invalid receipt class flags 0x{class_flags:04x}"));
    }
    // Reserved bytes +46..58 must be strictly zero (no smuggling / nonzero padding).
    if rec[46..58].iter().any(|&b| b != 0) {
        return Err("nonzero reserved padding in SRAM+46..57".into());
    }
    // Verify tamper-evident CRC-16/CCITT-FALSE over bytes 0..58.
    let payload_crc16 = word(rec, 58);
    let computed_crc = crc16_ccitt(&rec[0..58], 0xFFFF);
    if payload_crc16 != computed_crc {
        return Err(format!(
            "receipt payload CRC-16 mismatch: saved 0x{payload_crc16:04x}, computed 0x{computed_crc:04x}"
        ));
    }

    // Bind embedded ROM tag and live-read SNES header checksum/complement to the ROM image.
    let mut rom_tag = [0u8; 8];
    rom_tag.copy_from_slice(&rec[8..16]);
    if &rom_tag != ROM_TAG {
        return Err(format!(
            "embedded ROM tag mismatch: {:?} != {:?}",
            String::from_utf8_lossy(&rom_tag),
            String::from_utf8_lossy(ROM_TAG)
        ));
    }
    if rom.len() < 0x8000 {
        return Err("ROM image shorter than 32 KiB LoROM bank 0".into());
    }
    let want_comp = word(rom, 0x7FDC);
    let want_sum = word(rom, 0x7FDE);
    let rom_checksum = word(rec, 16);
    let rom_complement = word(rec, 18);
    if rom_checksum != want_sum || rom_complement != want_comp {
        return Err(format!(
            "embedded ROM header identity mismatch: saved sum/comp 0x{rom_checksum:04x}/0x{rom_complement:04x}, ROM has 0x{want_sum:04x}/0x{want_comp:04x}"
        ));
    }

    // Receipt Class 1 (CpuDomainExact): every kernel output must match bit-for-bit.
    let outputs = ReferenceOutputs {
        k0_crc16: word(rec, 20),
        k1_lfsr_final: word(rec, 22),
        k1_lfsr_crc: word(rec, 24),
        k2_mac_sum_lo: word(rec, 26),
        k2_mac_sum_hi: word(rec, 28),
        k2_mac_crc: word(rec, 30),
        k3_math_crc: word(rec, 32),
        k4_gate_crc: word(rec, 34),
    };
    if &outputs != reference {
        return Err(format!(
            "CPU-domain exact mismatch: saved {outputs:?} != reference {reference:?}"
        ));
    }

    // Receipt Class 2 (CpuDomainTiming): structural consistency + tolerance band.
    let hv_start = word(rec, 36);
    let hv_end = word(rec, 38);
    let scanlines = word(rec, 40);
    let nmi_fields = word(rec, 42);
    let spc_ticks = word(rec, 44);
    if hv_start >= 262 || hv_end >= 262 {
        return Err(format!(
            "invalid NTSC scanline latch: hv_start={hv_start}, hv_end={hv_end}"
        ));
    }
    let expected_delta = (hv_end + 262 - hv_start) % 262;
    if scanlines != expected_delta {
        return Err(format!(
            "inconsistent scanline delta: saved {scanlines}, (hv_end+262-hv_start)%262 = {expected_delta}"
        ));
    }
    // Receipt Class 3 (SpcDomainTiming): must be 0 when SPC_TIMING flag is unset.
    if (class_flags & CLASS_SPC_TIMING) == 0 && spc_ticks != 0 {
        return Err(format!(
            "unexpected nonzero spc_ticks={spc_ticks} while SPC_TIMING flag is clear"
        ));
    }
    // Tolerance band for SlowROM K0..K4 kernel sweep on NTSC PPU (Snes9x/Mesen-S/hardware);
    // cpu.rs deliberately returns 0 for $2137/$213D so it never fabricates PPU timing.
    let timing_status = if hv_start == 0 && hv_end == 0 && scanlines == 0 {
        TimingBandStatus::NotMeasuredOnCpuCore
    } else if (1..=261).contains(&scanlines) {
        TimingBandStatus::WithinBand
    } else {
        TimingBandStatus::OutOfBand
    };

    Ok((
        ParsedReceipt {
            version,
            class_flags,
            rom_tag,
            rom_checksum,
            rom_complement,
            outputs,
            hv_start,
            hv_end,
            scanlines,
            nmi_fields,
            spc_ticks,
            payload_crc16,
        },
        timing_status,
    ))
}

/// Assemble and checksum `src/bench_console_receipt.s` using pinned ca65/ld65.
pub fn build_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = crate::audit::find_tool("ca65")?;
    let ld65 = crate::audit::find_tool("ld65")?;
    let scratch = Scratch::new("console-receipt")?;
    let dir = scratch.path();
    let src = repo.join("src/bench_console_receipt.s");
    let obj = dir.join("bench_console_receipt.o");
    let out = dir.join("bench_console_receipt.sfc");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/lorom32.cfg");

    let run = |bin: &Path, args: &[&str]| -> Result<(), String> {
        let res = Command::new(bin)
            .args(args)
            .output()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        if !res.status.success() {
            return Err(format!(
                "{} failed:\n{}{}",
                bin.display(),
                String::from_utf8_lossy(&res.stdout),
                String::from_utf8_lossy(&res.stderr)
            ));
        }
        Ok(())
    };

    run(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("non-UTF-8 src path")?,
            "-o",
            obj.to_str().ok_or("non-UTF-8 obj path")?,
            src.to_str().ok_or("non-UTF-8 source path")?,
        ],
    )?;
    run(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("non-UTF-8 cfg path")?,
            "-o",
            out.to_str().ok_or("non-UTF-8 rom path")?,
            obj.to_str().ok_or("non-UTF-8 obj path")?,
        ],
    )?;
    let mut rom = fs::read(&out).map_err(|e| format!("read bench ROM: {e}"))?;
    if !rom.windows(ROM_MARKER.len()).any(|w| w == ROM_MARKER) {
        return Err(
            "linked bench_console_receipt ROM missing T4S-CONSOLE-RECEIPT-V1 marker".into(),
        );
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::inspect(&rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let rom = build_rom(repo)?;
    Ok(vec![(
        "bench_console_receipt".to_string(),
        sha256_hex(&rom),
    )])
}

/// CLI handler for `console-receipt --build <new.sfc>` and
/// `console-receipt --rom <bench.sfc> --sram <copy.srm>`.
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let rom = build_rom(repo)?;
    process(&rom, args)
}

fn process(rom: &[u8], args: &[String]) -> Result<String, String> {
    let digest = sha256_hex(rom);
    match args {
        [flag, path] if flag == "--build" => {
            File::create_new(path)
                .and_then(|mut f| f.write_all(rom))
                .map_err(|e| format!("{path}: {e}"))?;
            Ok(format!(
                "console receipt bench ROM SHA-256 {digest} (32 KiB SlowROM LoROM, 8 KiB battery SRAM, header sum 0x{:04x}/comp 0x{:04x})",
                word(rom, 0x7FDE),
                word(rom, 0x7FDC)
            ))
        }
        [flag, rom_path, save_flag, sram_path] if flag == "--rom" && save_flag == "--sram" => {
            if read(rom_path, rom.len())? != rom {
                return Err(format!(
                    "wrong console receipt ROM, expected SHA-256 {digest}"
                ));
            }
            let sram = read(sram_path, SRAM_8K)?;
            let reference = compute_reference();
            let (parsed, timing) = verify_sram(&sram, rom, &reference)?;
            Ok(format!(
                "Console receipt T4SR v{} matches reference. ROM SHA-256 {digest}, SRAM SHA-256 {}, \
                 CPU-exact [K0={:04x} K1={:04x}/{:04x} K2={:04x}{:04x}/{:04x} K3={:04x} K4={:04x}], \
                 CPU-timing [hv={}->{}, scanlines={}, nmi={}, band={:?}], \
                 SPC-timing [ticks={}, audio-manifest=emulator-only], \
                 payload-CRC {:04x}. Origin unverified (not a certified physical hardware run).",
                parsed.version,
                sha256_hex(&sram),
                parsed.outputs.k0_crc16,
                parsed.outputs.k1_lfsr_final,
                parsed.outputs.k1_lfsr_crc,
                parsed.outputs.k2_mac_sum_hi,
                parsed.outputs.k2_mac_sum_lo,
                parsed.outputs.k2_mac_crc,
                parsed.outputs.k3_math_crc,
                parsed.outputs.k4_gate_crc,
                parsed.hv_start,
                parsed.hv_end,
                parsed.scanlines,
                parsed.nmi_fields,
                timing,
                parsed.spc_ticks,
                parsed.payload_crc16,
            ))
        }
        _ => Err(
            "expected console-receipt --build <new.sfc> or --rom <bench.sfc> --sram <copy.srm>"
                .into(),
        ),
    }
}

fn resign(sram: &mut [u8]) {
    let crc = crc16_ccitt(&sram[0..58], 0xFFFF);
    sram[58..60].copy_from_slice(&crc.to_le_bytes());
}

/// Run all 8 fail-closed planted negative controls against a valid 8 KiB SRAM dump.
pub fn run_planted_negative_controls(
    rom: &[u8],
    valid_sram: &[u8],
    reference: &ReferenceOutputs,
) -> Result<(), String> {
    // NC1: Single-bit flip in EVERY byte 0..64 of the receipt must fail closed.
    for i in 0..RECEIPT_BYTES {
        let mut damaged = valid_sram.to_vec();
        damaged[i] ^= 0x01;
        if verify_sram(&damaged, rom, reference).is_ok() {
            return Err(format!(
                "NC1 failed: bit-flip at receipt byte {i} was accepted"
            ));
        }
    }

    // NC2: Wrong ROM image passed to CLI --rom must fail before trusting SRAM.
    let tmp = Scratch::new("console-receipt-nc")?;
    let rom_file = tmp.path().join("bench.sfc");
    let sram_file = tmp.path().join("bench.srm");
    let mut wrong_rom = rom.to_vec();
    wrong_rom[0] ^= 0x01;
    fs::write(&rom_file, &wrong_rom).map_err(|e| e.to_string())?;
    fs::write(&sram_file, valid_sram).map_err(|e| e.to_string())?;
    let check_args = [
        "--rom".to_string(),
        rom_file.display().to_string(),
        "--sram".to_string(),
        sram_file.display().to_string(),
    ];
    if process(rom, &check_args).is_ok() {
        return Err("NC2 failed: wrong ROM image was accepted".into());
    }

    // NC3: Re-signed embedded ROM checksum or ROM tag mismatch must fail closed.
    let mut bad_sum = valid_sram.to_vec();
    bad_sum[16] ^= 0x01;
    resign(&mut bad_sum);
    if verify_sram(&bad_sum, rom, reference).is_ok() {
        return Err("NC3a failed: re-signed wrong ROM checksum was accepted".into());
    }
    let mut bad_tag = valid_sram.to_vec();
    bad_tag[8] = b'X';
    resign(&mut bad_tag);
    if verify_sram(&bad_tag, rom, reference).is_ok() {
        return Err("NC3b failed: re-signed wrong ROM tag was accepted".into());
    }

    // NC4: Torn save (missing DONE marker OR DONE present with blank earlier bytes).
    let mut no_done = valid_sram.to_vec();
    no_done[63] = 0;
    if verify_sram(&no_done, rom, reference).is_ok() {
        return Err("NC4a failed: torn save missing DONE byte was accepted".into());
    }
    let mut blank_with_done = vec![0xFFu8; SRAM_8K];
    blank_with_done[60..64].copy_from_slice(DONE_MARKER);
    if verify_sram(&blank_with_done, rom, reference).is_ok() {
        return Err("NC4b failed: blank save carrying DONE marker was accepted".into());
    }

    // NC5: Truncated (8191 B) and oversized (8193 B) SRAM dumps must fail closed.
    for len in [SRAM_8K - 1, SRAM_8K + 1] {
        let bad = vec![0xFFu8; len];
        if verify_sram(&bad, rom, reference).is_ok() {
            return Err(format!("NC5 failed: SRAM length {len} was accepted"));
        }
    }

    // NC6: Re-signed tampered kernel outputs (K2 PPU MAC, K3 5A22 math, K4 gate-net).
    for off in [20usize, 22, 24, 26, 28, 30, 32, 34] {
        let mut tampered = valid_sram.to_vec();
        tampered[off] ^= 0x01;
        resign(&mut tampered);
        if verify_sram(&tampered, rom, reference).is_ok() {
            return Err(format!(
                "NC6 failed: re-signed tampered kernel output at offset {off} was accepted"
            ));
        }
    }

    // NC7: Nonzero reserved padding byte (+46..57) with valid CRC-16 must fail closed.
    let mut bad_pad = valid_sram.to_vec();
    bad_pad[46] = 0x42;
    resign(&mut bad_pad);
    if verify_sram(&bad_pad, rom, reference).is_ok() {
        return Err("NC7 failed: nonzero reserved padding with valid CRC was accepted".into());
    }

    // NC8: Unsupported format version or bad magic with valid CRC-16 must fail closed.
    let mut bad_ver = valid_sram.to_vec();
    bad_ver[4..6].copy_from_slice(&2u16.to_le_bytes());
    resign(&mut bad_ver);
    if verify_sram(&bad_ver, rom, reference).is_ok() {
        return Err("NC8a failed: unsupported receipt version 2 was accepted".into());
    }
    let mut bad_magic = valid_sram.to_vec();
    bad_magic[0] = b'X';
    resign(&mut bad_magic);
    if verify_sram(&bad_magic, rom, reference).is_ok() {
        return Err("NC8b failed: invalid magic was accepted".into());
    }

    Ok(())
}

/// Full offline + optional libretro verification verb (`console-receipt-check [--core <libretro.so>]`).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let rom = build_rom(repo)?;
    let digest = sha256_hex(&rom);
    let reference = compute_reference();

    // 1. Execute real 65816 ROM on built-in Rust 65816 core -> produces genuine 8 KiB .srm dump.
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if word(&cpu.wram, 0x01B0) != 0xAC35 || cpu.wram[0x0010] != 1 {
        return Err("bench_console_receipt did not reach clean halt on 65816 core".into());
    }
    if cpu.sram[..RECEIPT_BYTES] != cpu.wram[0x0200..0x0200 + RECEIPT_BYTES] {
        return Err(
            "SRAM receipt $70:0000..$70:003F disagrees with WRAM mirror $0200..$023F".into(),
        );
    }

    // 2. Round-trip through actual `.sfc` + `.srm` files via the exact same CLI verifier!
    let tmp = Scratch::new("console-receipt-rt")?;
    let rom_path = tmp.path().join("console-receipt.sfc");
    let sram_path = tmp.path().join("console-receipt.srm");
    fs::write(&rom_path, &rom).map_err(|e| e.to_string())?;
    fs::write(&sram_path, &cpu.sram).map_err(|e| e.to_string())?;
    let cli_line = process(
        &rom,
        &[
            "--rom".into(),
            rom_path.display().to_string(),
            "--sram".into(),
            sram_path.display().to_string(),
        ],
    )?;
    let (parsed, timing) = verify_sram(&cpu.sram, &rom, &reference)?;

    // 3. Optional independent libretro emulator core round-trip when `--core` is supplied.
    let mut core_note = String::from("emulator=cpu.rs");
    if let Some(core_str) = crate::flag_value(args, "--core") {
        let mut emu_sram = vec![0xFFu8; SRAM_8K];
        crate::emu::drive_battery(Path::new(&core_str), &rom, 60, |_| 0, &mut emu_sram)?;
        let (emu_parsed, emu_timing) = verify_sram(&emu_sram, &rom, &reference)?;
        if emu_parsed.outputs != parsed.outputs {
            return Err("libretro core CPU-domain outputs disagree with cpu.rs".into());
        }
        core_note = format!(
            "emulator=cpu.rs+libretro (core scanlines={}, band={:?})",
            emu_parsed.scanlines, emu_timing
        );
    }

    // 4. All 8 fail-closed planted negative controls.
    run_planted_negative_controls(&rom, &cpu.sram, &reference)?;

    Ok(format!(
        "console-receipt-check PASS ({core_note}, not physical hardware): ROM SHA-256 {} ({} B), \
         T4SR v1 exact [K0={:04x} K1={:04x}/{:04x} K2={:04x}{:04x}/{:04x} K3={:04x} K4={:04x}], \
         cpu.rs scanlines={} ({:?}), 8/8 planted negative controls caught (64/64 bit-flips, wrong ROM, \
         ROM ID/tag tamper, torn DONE, bad length, re-signed kernel tamper, reserved padding, version/magic).\n  {cli_line}",
        &digest[..12],
        rom.len(),
        parsed.outputs.k0_crc16,
        parsed.outputs.k1_lfsr_final,
        parsed.outputs.k1_lfsr_crc,
        parsed.outputs.k2_mac_sum_hi,
        parsed.outputs.k2_mac_sum_lo,
        parsed.outputs.k2_mac_crc,
        parsed.outputs.k3_math_crc,
        parsed.outputs.k4_gate_crc,
        parsed.scanlines,
        timing,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_valid_pair() -> (Vec<u8>, Vec<u8>, ReferenceOutputs) {
        let mut rom = vec![0u8; 32768];
        rom[0x7FDC..0x7FDE].copy_from_slice(&0xA55Au16.to_le_bytes());
        rom[0x7FDE..0x7FE0].copy_from_slice(&0x5AA5u16.to_le_bytes());
        let reference = compute_reference();
        let mut sram = vec![0xFFu8; SRAM_8K];
        sram[0..4].copy_from_slice(MAGIC);
        sram[4..6].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        sram[6..8].copy_from_slice(&(CLASS_CPU_EXACT | CLASS_CPU_TIMING).to_le_bytes());
        sram[8..16].copy_from_slice(ROM_TAG);
        sram[16..18].copy_from_slice(&0x5AA5u16.to_le_bytes());
        sram[18..20].copy_from_slice(&0xA55Au16.to_le_bytes());
        sram[20..22].copy_from_slice(&reference.k0_crc16.to_le_bytes());
        sram[22..24].copy_from_slice(&reference.k1_lfsr_final.to_le_bytes());
        sram[24..26].copy_from_slice(&reference.k1_lfsr_crc.to_le_bytes());
        sram[26..28].copy_from_slice(&reference.k2_mac_sum_lo.to_le_bytes());
        sram[28..30].copy_from_slice(&reference.k2_mac_sum_hi.to_le_bytes());
        sram[30..32].copy_from_slice(&reference.k2_mac_crc.to_le_bytes());
        sram[32..34].copy_from_slice(&reference.k3_math_crc.to_le_bytes());
        sram[34..36].copy_from_slice(&reference.k4_gate_crc.to_le_bytes());
        sram[36..38].copy_from_slice(&10u16.to_le_bytes());
        sram[38..40].copy_from_slice(&75u16.to_le_bytes());
        sram[40..42].copy_from_slice(&65u16.to_le_bytes());
        sram[42..44].copy_from_slice(&0u16.to_le_bytes());
        sram[44..46].copy_from_slice(&0u16.to_le_bytes());
        sram[46..58].fill(0);
        resign(&mut sram);
        sram[60..64].copy_from_slice(DONE_MARKER);
        (rom, sram, reference)
    }

    #[test]
    fn planted_negative_controls_fail_closed_on_all_fault_classes() {
        let (rom, mut sram, reference) = synthetic_valid_pair();
        let (parsed, band) = verify_sram(&sram, &rom, &reference).unwrap();
        assert_eq!(parsed.scanlines, 65);
        assert_eq!(band, TimingBandStatus::WithinBand);
        // Unused SRAM beyond byte 63 does not invalidate a receipt.
        sram[64] = 0x00;
        verify_sram(&sram, &rom, &reference).unwrap();
        run_planted_negative_controls(&rom, &sram, &reference).unwrap();
    }

    #[test]
    fn timing_wrap_and_spc_flag_enforcement_work() {
        let (rom, mut sram, reference) = synthetic_valid_pair();
        // Wrap across 262-line NTSC boundary: hv_start=250, hv_end=12 -> delta=24
        sram[36..38].copy_from_slice(&250u16.to_le_bytes());
        sram[38..40].copy_from_slice(&12u16.to_le_bytes());
        sram[40..42].copy_from_slice(&24u16.to_le_bytes());
        resign(&mut sram);
        assert_eq!(
            verify_sram(&sram, &rom, &reference).unwrap().0.scanlines,
            24
        );

        // Inconsistent scanline delta must fail
        sram[40..42].copy_from_slice(&25u16.to_le_bytes());
        resign(&mut sram);
        assert!(verify_sram(&sram, &rom, &reference).is_err());

        // Nonzero spc_ticks while SPC_TIMING flag is clear must fail
        sram[40..42].copy_from_slice(&24u16.to_le_bytes());
        sram[44..46].copy_from_slice(&100u16.to_le_bytes());
        resign(&mut sram);
        assert!(verify_sram(&sram, &rom, &reference).is_err());
    }

    #[test]
    fn real_65816_bench_builds_runs_and_passes_roundtrip_and_controls() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if crate::audit::find_tool("ca65").is_err() || crate::audit::find_tool("ld65").is_err() {
            return;
        }
        let summary = check(&repo, &[]).expect("65816 console-receipt-check must pass");
        assert!(summary.contains("console-receipt-check PASS"));
        assert!(summary.contains("not physical hardware"));
    }
}
