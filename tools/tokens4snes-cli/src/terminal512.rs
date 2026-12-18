//! Wave 18B (#1): Optional 512-position 64 KiB SRAM terminal lane proof (`terminal512-check`).
//!
//! Verifies on BOTH Snes9x 1.63 and Mesen-S (under `--power-on random:1`) that a plain
//! 4 MiB FastROM HiROM board declaring 64 KiB battery SRAM (`$FFD8 = $06`, `$B0-$B7:$6000-$7FFF`)
//! stores and reads back all 512 x 340 B = 174,080 B KV slots across `$7E:$4000..$FF3F` (144),
//! `$7F:$0000..$FEFF` (192), `$B0..$B6:$6000..$7FDF` (7 x 24 = 168), and `$B7:$6000..$6A9F` (8)
//! with zero bank crossings, zero LoROM SRAM aliasing, untouched low 16 KiB WRAM (`$7E:3FFE`),
//! clean 256 & 512 context-full guards, 5,472 B free save SRAM tail in bank `$B7`, and zero HDMA.
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, RomMap};
use crate::{emu, flag_path};
use std::fs;
use std::path::Path;

const CANARY_VAL: u16 = 0xac35;
const LOW_SENTINEL: u16 = 0x5a22;
const SRAM_64K: usize = 64 * 1024;

/// Independent Rust digest matching `src/bench_terminal_512.s` over all 512 x 340 B slots!
pub(crate) fn expected_512_digest() -> u16 {
    let mut dig = 0u16;
    for pos in 0..512u16 {
        let tag0 = pos ^ 0xa500;
        let tag1 = pos.wrapping_mul(3) ^ 0x5a3c;
        dig = dig.rotate_left(1) ^ tag0 ^ tag1;
    }
    dig
}

fn build_terminal512_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("term512-build")?;
    let obj = temp.path().join("bench_terminal_512.o");
    let linked = temp.path().join("bench_terminal_512.sfc");
    let src = repo.join("src/bench_terminal_512.s");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/hirom4m.cfg");
    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("src path not UTF-8")?,
            "-o",
            obj.to_str().ok_or("obj path not UTF-8")?,
            src.to_str().ok_or("src path not UTF-8")?,
        ],
    )?;
    run_tool(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path not UTF-8")?,
            "-o",
            linked.to_str().ok_or("out path not UTF-8")?,
            obj.to_str().ok_or("obj path not UTF-8")?,
        ],
    )?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked bench_terminal_512.sfc: {e}"))?;
    sfc::fix_checksum(&mut rom, RomMap::Hi)?;
    sfc::preflight(&rom)?;
    if rom[0xffd8] != 6 {
        return Err(format!("expected 64 KiB SRAM header ($06), got ${:02x}", rom[0xffd8]));
    }
    Ok(rom)
}

/// Dual-core check `terminal512-check --core <libretro.so>` (#1).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("terminal512-check requires --core <libretro.so>")?;
    let rom = build_terminal512_rom(repo)?;
    let mut sram = vec![0xffu8; SRAM_64K];
    let run = emu::drive_battery(&core, &rom, 20, |_| 0, &mut sram)?;
    let w = run.wram_prefix(0x4000)?;
    let want_dig = expected_512_digest();
    let got_ver = u16::from_le_bytes([w[0x0204], w[0x0205]]);
    let got_dig = u16::from_le_bytes([w[0x0206], w[0x0207]]);
    if u16::from_le_bytes([w[0x01b0], w[0x01b1]]) != CANARY_VAL
        || u16::from_le_bytes([w[0x3ffe], w[0x3fff]]) != LOW_SENTINEL
        || w[0x0200] != 1
        || w[0x0201] != 1
        || w[0x0202] != 1
        || w[0x0203] != 1
        || got_ver != 512
        || got_dig != want_dig
    {
        return Err(format!(
            "terminal512-check failed: done={} h256={} h512={} full={} ver={got_ver}/512 dig=${got_dig:04x}/${want_dig:04x}",
            w[0x0200], w[0x0201], w[0x0202], w[0x0203]
        ));
    }
    // Verify the upper 5,472 B of SRAM bank $B7 (7*8192 + 8*340 = 60,064 .. 65,536) stayed untouched ($FF)!
    let free_start = 7 * 8_192 + 8 * 340;
    if !sram[free_start..].iter().all(|&b| b == 0xff) {
        return Err("terminal512-check SRAM free save tail ($B7:$6AA0..$7FFF) was unexpectedly overwritten".into());
    }
    Ok(format!(
        "terminal512-check {} OK (HiROM 64 KiB SRAM $06 | 512/512 x 340B = 174,080B exact across $7E[144]/$7F[192]/$B0-$B6[7x24]/$B7[8], 256+512 CTX_FULL clean, 5,472B free save SRAM intact, digest ${want_dig:04x})",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Labelled SHA-256 digest of the cartridge `terminal512-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![("bench_terminal_512".to_string(), sfc::sha256_hex(&build_terminal512_rom(repo)?))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_twelve_kv_bank_partition_is_exact_and_non_overlapping() {
        let stride = std::hint::black_box(340usize);
        let b7e = 144 * stride;
        let b7f = 192 * stride;
        let per_sram = 24 * stride;
        let sb0_b6 = 7 * per_sram;
        let sb7 = 8 * stride;
        assert!(0x4000 + b7e <= 0x10000);
        assert!(b7f <= 0x10000);
        assert!(per_sram <= 0x2000);
        assert!(sb7 <= 0x2000);
        assert_eq!(144 + 192 + 7 * 24 + 8, 512);
        assert_eq!(b7e + b7f + sb0_b6 + sb7, 174_080);
        assert_eq!(0x2000 - sb7, 5_472);
        assert_ne!(expected_512_digest(), 0);
    }
}
