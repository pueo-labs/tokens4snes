//! Native 65816 Instruction, Addressing, Hardware Math & VBlank Timing
//! Cross-Check (#17).
//!
//! Runs `src/bench_cpu_audit.s` across THREE independent 65816 execution engines:
//!   1. Rust `cpu::Cpu` (`tools/tokens4snes-cli/src/cpu.rs`)
//!   2. Snes9x 1.63 (libretro)
//!   3. Mesen-S (libretro)
//!
//! Cross-checks all 8 vectors (32 bytes + CRC-16 CCITT) bit for bit against both
//! an independent analytical reference and `cpu::Cpu`, verifies a planted 1-byte
//! divergence fails closed, and runs a fresh-edge VBlank auto-joypad timing bench
//! across two consecutive distinct pad states (`BTN_A` then `BTN_X`).

use crate::cpu::{Cpu, RunOptions};
use crate::ref_model::crc16_ccitt;
use crate::{emu, flag_path, rombuild, sfc};
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-CPU-AUDIT\0";

const W_DONE: usize = 0x0010;
const W_RES: usize = 0x0400;
const W_RES_CRC: usize = 0x0420;
const W_PAD_0: usize = 0x0430;
const W_PAD_1: usize = 0x0432;
const W_PAD_NMI: usize = 0x0434;

// Libretro joypad bits -> SNES $4218 masks:
//   Libretro BTN_A (1 << 8) -> SNES $4218 bit 7 ($0080)
//   Libretro BTN_X (1 << 9) -> SNES $4218 bit 6 ($0040)
const LR_BTN_A: u16 = 1 << 8;
const LR_BTN_X: u16 = 1 << 9;
const SNES_BTN_A: u16 = 0x0080;
const SNES_BTN_X: u16 = 0x0040;

/// Analytical expected 32-byte vector table for `src/bench_cpu_audit.s`.
pub(crate) fn expected_vectors() -> ([u8; 32], u16) {
    let mut v = [0u8; 32];
    // V0: hidden B ($A5), low A ($37), TDC ($0250 LE)
    v[0] = 0xa5;
    v[1] = 0x37;
    v[2] = 0x50;
    v[3] = 0x02;
    // V1: $7FFF+1 = $8000 (flags N|V = $C0), $8000-1 flags V|C = $41
    v[4] = 0x00;
    v[5] = 0x80;
    v[6] = 0xc0;
    v[7] = 0x41;
    // V2: LDA [$04] = $5A, LDA [$04],Y = $C3, STA [$08],Y -> $BEEF
    v[8] = 0x5a;
    v[9] = 0xc3;
    v[10] = 0xef;
    v[11] = 0xbe;
    // V3: BIT #imm updates Z only while preserving N & V ($C2, $C0, $02, $00)
    v[12] = 0xc2;
    v[13] = 0xc0;
    v[14] = 0x02;
    v[15] = 0x00;
    // V4: PPU signed 16x8 mul: (-32768*-128)>>16=$40; -127*127=$FFC0FF ($FF,$C0,$FF)
    v[16] = 0x40;
    v[17] = 0xff;
    v[18] = 0xc0;
    v[19] = 0xff;
    // V5: S-CPU 255*255=$FE01, 1000/7=142($8E), 42/0 -> $FF ^ $2A = $D5
    v[20] = 0x01;
    v[21] = 0xfe;
    v[22] = 0x8e;
    v[23] = 0xd5;
    // V6: $7E:0300 == $00:0300 mirror ($1357), ~($1357) = $ECA8
    v[24] = 0x57;
    v[25] = 0x13;
    v[26] = 0xa8;
    v[27] = 0xec;
    // V7: native 65816 ".." escape scanner verdicts [0, 1, 0, 1]
    v[28] = 0;
    v[29] = 1;
    v[30] = 0;
    v[31] = 1;

    let crc = crc16_ccitt(&v, 0xffff);
    (v, crc)
}

fn compare_engine(
    label: &str,
    wram: &[u8],
    want_v: &[u8; 32],
    want_crc: u16,
) -> Result<(), String> {
    if wram.len() < W_RES_CRC + 2 {
        return Err(format!("{label}: short WRAM ({} B)", wram.len()));
    }
    if wram[W_DONE] != 1 {
        return Err(format!("{label}: bench_cpu_audit did not set W_DONE=1"));
    }
    let got_v = &wram[W_RES..W_RES + 32];
    let got_crc = u16::from_le_bytes([wram[W_RES_CRC], wram[W_RES_CRC + 1]]);
    if got_v != want_v || got_crc != want_crc {
        let mut diffs = Vec::new();
        for i in 0..32 {
            if got_v[i] != want_v[i] {
                diffs.push(format!("+${i:02x}: got ${:02x} want ${:02x}", got_v[i], want_v[i]));
            }
        }
        return Err(format!(
            "{label}: 65816 cross-check divergence (crc got ${got_crc:04x} want ${want_crc:04x}): {}",
            diffs.join(", ")
        ));
    }
    Ok(())
}

/// Host-only unit/CI check (`cpu::Cpu` vs analytical reference + planted divergence).
pub(crate) fn host_check(repo: &Path) -> Result<(Vec<u8>, [u8; 32], u16), String> {
    let rom = rombuild::diagnostic(repo, "bench_cpu_audit.s", &[], MARKER)?;
    sfc::preflight(&rom)?;
    let (want_v, want_crc) = expected_vectors();

    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    compare_engine("Rust cpu::Cpu", &cpu.wram, &want_v, want_crc)?;

    // Planted divergence negative control: flip 1 bit in expected table -> must fail!
    let mut bad_wram = cpu.wram.clone();
    bad_wram[W_RES + 12] ^= 0x01;
    if compare_engine("planted-divergence", &bad_wram, &want_v, want_crc).is_ok() {
        return Err("cpu-audit comparator failed to catch planted 1-bit divergence".into());
    }

    Ok((rom, want_v, want_crc))
}

/// Dual-core CI check (`cpu-audit-check --core <libretro.so>`, #17):
/// 1. Cross-checks all 8 65816 instruction/addressing/math/scanner vectors
///    (32 bytes + CRC-16) identically across analytical reference, Rust `cpu::Cpu`,
///    and the libretro emulator core (`Snes9x` or `Mesen-S`) under `--power-on random:1`.
/// 2. Verifies a planted 1-bit divergence is rejected fail-closed.
/// 3. Runs the `-D PAD_TIMING_BENCH` build on the libretro core across two
///    deliberately distinct consecutive pad states (`BTN_A` then `BTN_X`) proving
///    fresh post-`HVBJOY` auto-joypad latches with zero stale reads.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("cpu-audit-check needs --core <libretro.so>")?;
    let (rom, want_v, want_crc) = host_check(repo)?;
    let rom_hash = sfc::sha256_hex(&rom)[..12].to_owned();
    let snap = emu::CoreSnapshot::new(&core)?;

    // Phase 1: Core cross-check on exact same ROM that ran on Rust cpu::Cpu!
    let emu_run = emu::drive_pad(&snap.path, &rom, Some((W_DONE, 1)), 12, |_| 0)?;
    compare_engine("libretro core", &emu_run.wram, &want_v, want_crc)?;

    // Phase 2: VBlank auto-joypad timing bench (two consecutive distinct pad states)
    let pad_rom = build_pad_rom(repo)?;
    let pad_run = emu::drive_pad(&snap.path, &pad_rom, Some((W_DONE, 1)), 60, |f| {
        if (8..14).contains(&f) {
            LR_BTN_A
        } else if (22..28).contains(&f) {
            LR_BTN_X
        } else {
            0
        }
    })?;
    compare_engine("libretro core (pad-timing)", &pad_run.wram, &want_v, want_crc)?;
    let w = pad_run.wram_prefix(W_PAD_NMI + 2)?;
    let p0 = u16::from_le_bytes([w[W_PAD_0], w[W_PAD_0 + 1]]);
    let p1 = u16::from_le_bytes([w[W_PAD_1], w[W_PAD_1 + 1]]);
    let nmis = u16::from_le_bytes([w[W_PAD_NMI], w[W_PAD_NMI + 1]]);
    if p0 != SNES_BTN_A || p1 != SNES_BTN_X || nmis < 10 {
        return Err(format!(
            "VBlank auto-joypad timing mismatch: got p0=${p0:04x} (want ${SNES_BTN_A:04x}), p1=${p1:04x} (want ${SNES_BTN_X:04x}), nmis={nmis}"
        ));
    }

    Ok(format!(
        "cpu-audit-check {rom_hash} OK (Rust cpu::Cpu == core 32/32 bytes CRC ${want_crc:04x}, 0 disagreements across width/B/TCD/LDA[dp],Y/BIT#imm/PPU-mul/CPU-mul-div0/WRAM-mirror/scanner, planted divergence rejected, VBlank pad timing ${p0:04x}->${p1:04x} @ {nmis} NMIs)"
    ))
}

fn build_pad_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let pad_rom = rombuild::diagnostic(repo, "bench_cpu_audit.s", &["PAD_TIMING_BENCH"], MARKER)?;
    sfc::preflight(&pad_rom)?;
    Ok(pad_rom)
}

/// Labelled SHA-256 digests of the two cartridges `cpu-audit-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let (rom, _, _) = host_check(repo)?;
    Ok(vec![
        ("bench_cpu_audit".to_string(), sfc::sha256_hex(&rom)),
        ("bench_cpu_audit PAD_TIMING_BENCH".to_string(), sfc::sha256_hex(&build_pad_rom(repo)?)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_cpu_matches_analytical_audit_vectors_and_catches_divergence() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let (_, _, crc) = host_check(repo).unwrap();
        assert_ne!(crc, 0);
    }
}
