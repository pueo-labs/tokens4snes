//! Assemble the T0 kernel bench and run it on the small 65816 core.
//!
//! CRC-16/CCITT, the 16-bit LFSR, and signed argmax match the integer
//! reference. The ROM holds the vectors. It does not hold the model and it
//! does not choose a cartridge bank. Clock totals are not a speed claim.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::cpu::{Cpu, RunOptions};
use crate::ref_model::{crc16_ccitt, lfsr16_next};
use crate::sfc;

const MARKER: &[u8] = b"TOKENS4SNES-T0KERNEL\0";

pub fn check(repo: &Path) -> Result<String, String> {
    let rom = link_bench(repo)?;
    sfc::inspect(&rom)?;
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let n = check_results(&rom, &cpu.wram)?;
    let math = crate::mathbench::check(repo)?;
    let tok = crate::tokbench::check(repo)?;
    let scan = crate::scanbench::check(repo)?;
    let rescale = crate::rescalebench::check(repo)?;
    let attn = crate::attnbench::check(repo)?;
    let ternary = crate::ternarybench::check(repo)?;
    Ok(format!(
        "t0-check: {n} kernel results match the integer reference on the 65816 core (CRC-16, LFSR-16, argmax)\n{math}\n{tok}\n{scan}\n{rescale}\n{attn}\n{ternary}"
    ))
}

pub(crate) fn linked_rom(repo: &Path) -> Result<Vec<u8>, String> {
    link_bench(repo)
}

/// Word count at `$0400` once this WRAM matches the integer reference.
pub(crate) fn prove(rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    check_results(rom, wram)
}

fn link_bench(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = crate::audit::find_tool("ca65")?;
    let ld65 = crate::audit::find_tool("ld65")?;
    let temp = crate::scratch::Scratch::new("t0")?;
    let scratch = temp.path();
    let src = repo.join("src/bench_t0.s");
    let obj = scratch.join("bench_t0.o");
    let linked = scratch.join("bench.sfc");
    let src_s = src.to_str().ok_or("source path is not UTF-8")?;
    let obj_s = obj.to_str().ok_or("object path is not UTF-8")?;
    let cfg_s = repo
        .join("cfg/lorom32.cfg")
        .to_str()
        .ok_or("cfg path is not UTF-8")?
        .to_string();
    let inc = repo.join("src");
    let inc_s = inc.to_str().ok_or("src path is not UTF-8")?;
    run_tool(&ca65, &["--cpu", "65816", "-I", inc_s, "-o", obj_s, src_s])?;
    let link_s = linked.to_str().ok_or("link path is not UTF-8")?;
    run_tool(&ld65, &["-C", &cfg_s, "-o", link_s, obj_s])?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked bench: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked bench ROM is missing the TOKENS4SNES-T0KERNEL marker".to_string());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

fn run_tool(bin: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    Err(format!("{} failed:\n{stdout}{err}", bin.display()))
}

fn check_results(rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("t0 marker missing")?;
    let mut rest = &rom[at + MARKER.len()..];
    let mut expect = Vec::new();
    let n_crc = take(&mut rest)?;
    for _ in 0..n_crc {
        let addr = take16(&mut rest)?;
        let len = take(&mut rest)?;
        let bytes = rom_bytes(rom, addr, usize::from(len))?;
        expect.push(crc16_ccitt(bytes, 0xFFFF));
    }
    let n_lfsr = take(&mut rest)?;
    for _ in 0..n_lfsr {
        let seed = take16(&mut rest)?;
        let steps = take(&mut rest)?;
        let mut state = seed;
        for _ in 0..steps {
            state = lfsr16_next(state);
        }
        expect.push(state);
    }
    let n_arg = take(&mut rest)?;
    for _ in 0..n_arg {
        let addr = take16(&mut rest)?;
        let count = take(&mut rest)?;
        let raw = rom_bytes(rom, addr, usize::from(count) * 2)?;
        let mut words = Vec::with_capacity(usize::from(count));
        for chunk in raw.chunks(2) {
            words.push(i16::from_le_bytes([chunk[0], chunk[1]]));
        }
        expect.push(argmax(&words));
    }
    if expect.is_empty() {
        return Err("t0 directory has no results".to_string());
    }
    for (i, want) in expect.iter().enumerate() {
        let off = 0x0400 + i * 2;
        let got = u16::from_le_bytes([
            *wram.get(off).ok_or("t0 result is outside WRAM")?,
            *wram.get(off + 1).ok_or("t0 result is outside WRAM")?,
        ]);
        if got != *want {
            return Err(format!(
                "t0 result {i}: core ${got:04X}, reference ${want:04X}"
            ));
        }
    }
    let end = 0x0400 + expect.len() * 2;
    if wram[end] != 0 || wram[end + 1] != 0 {
        return Err("t0 wrote a result past the directory".to_string());
    }
    Ok(expect.len())
}

fn argmax(words: &[i16]) -> u16 {
    let mut best_i = 0_usize;
    let mut best_v = words[0];
    for (i, &v) in words.iter().enumerate().skip(1) {
        if v > best_v {
            best_v = v;
            best_i = i;
        }
    }
    best_i as u16
}

fn rom_bytes(rom: &[u8], addr: u16, len: usize) -> Result<&[u8], String> {
    if addr < 0x8000 {
        return Err(format!("t0 vector ${addr:04X} is outside the LoROM window"));
    }
    let off = usize::from(addr - 0x8000);
    rom.get(off..off + len)
        .ok_or_else(|| format!("t0 vector ${addr:04X} length {len} overruns the ROM"))
}

fn take(rest: &mut &[u8]) -> Result<u8, String> {
    if rest.is_empty() {
        return Err("t0 directory truncated".to_string());
    }
    let b = rest[0];
    *rest = &rest[1..];
    Ok(b)
}

fn take16(rest: &mut &[u8]) -> Result<u16, String> {
    let lo = take(rest)?;
    let hi = take(rest)?;
    Ok(u16::from_le_bytes([lo, hi]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rombuild::repo_root_from_manifest;

    #[test]
    fn shifts_logic_and_sbc_match_integer_arithmetic() {
        let mut rom = vec![0u8; 32 * 1024];
        let prog = [
            0x78, 0x18, 0xFB, // SEI CLC XCE
            0xC2, 0x20, // REP #$20
            0xA9, 0x01, 0x80, // LDA #$8001
            0x0A, // ASL
            0x8D, 0x00, 0x04, // STA $0400
            0xA9, 0xFF, 0x00, // LDA #$00FF
            0x49, 0xF0, 0x0F, // EOR #$0FF0
            0x8D, 0x02, 0x04, // STA $0402
            0xA9, 0xFF, 0x7F, // LDA #$7FFF
            0x38, // SEC
            0xE9, 0xFF, 0xFF, // SBC #$FFFF
            0x8D, 0x04, 0x04, // STA $0404
            0xA9, 0x81, 0xAB, // LDA #$AB81
            0xE2, 0x20, // SEP #$20
            0x0A, // ASL, high byte stays
            0x8D, 0x06, 0x04, // STA $0406
            0xC2, 0x20, // REP #$20
            0x8D, 0x08, 0x04, // STA $0408
            0xA9, 0xF0, 0xAB, // LDA #$ABF0
            0xE2, 0x20, // SEP #$20
            0x29, 0x0F, // AND #$0F
            0x8D, 0x0A, 0x04, // STA $040A
            0xC2, 0x20, // REP #$20
            0x8D, 0x0C, 0x04, // STA $040C
            0xA9, 0x03, 0x00, // LDA #$0003
            0x4A, // LSR
            0x8D, 0x0E, 0x04, // STA $040E
            0xA9, 0x0F, 0xAB, // LDA #$AB0F
            0xE2, 0x20, // SEP #$20
            0x49, 0xF0, // EOR #$F0
            0x8D, 0x10, 0x04, // STA $0410
            0xC2, 0x20, // REP #$20
            0x8D, 0x12, 0x04, // STA $0412
            0xE2, 0x20, // SEP #$20
            0xA9, 0x01, // LDA #$01
            0x8D, 0x10, 0x00, // STA $0010
            0x80, 0xFE, // BRA *
        ];
        rom[..prog.len()].copy_from_slice(&prog);
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        let cpu = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        let word = |off: usize| u16::from_le_bytes([cpu.wram[off], cpu.wram[off + 1]]);
        assert_eq!(word(0x0400), 0x8001u16 << 1);
        assert_eq!(word(0x0402), 0x00FF ^ 0x0FF0);
        let sbc = (u32::from(0x7FFFu16) + u32::from(!0xFFFFu16) + 1) as u16;
        assert_eq!(word(0x0404), sbc);
        assert_eq!(cpu.wram[0x0406], 0x81u8 << 1);
        assert_eq!(word(0x0408), 0xAB00 | u16::from(0x81u8 << 1));
        assert_eq!(cpu.wram[0x040A], 0xF0 & 0x0F);
        assert_eq!(word(0x040C), 0xAB00 | u16::from(0xF0u8 & 0x0F));
        assert_eq!(word(0x040E), 0x0003u16 >> 1);
        assert_eq!(cpu.wram[0x0410], 0x0F ^ 0xF0);
        assert_eq!(word(0x0412), 0xAB00 | u16::from(0x0Fu8 ^ 0xF0));
    }

    #[test]
    fn kernel_bench_matches_the_integer_reference() {
        let repo = repo_root_from_manifest();
        let msg = check(&repo).unwrap();
        assert!(msg.contains("t0-check:"), "{msg}");
        assert!(msg.contains("12 kernel results"), "{msg}");
        assert!(msg.contains("math-check:"), "{msg}");
        assert!(msg.contains("tok-check:"), "{msg}");
        assert!(msg.contains("scan-check:"), "{msg}");
        assert!(msg.contains("rescale-check:"), "{msg}");
        assert!(msg.contains("attn-check:"), "{msg}");
    }
}
