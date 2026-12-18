//! Jackdaw (#159): a bird you teach by praise, with a learner you can read in SRAM.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`jackdaw-check`, on both Snes9x 1.63 and Mesen-S):
//! - Drives all 200 canonical lesson events strictly via pad buttons (A=praise,
//!   B=discourage, Y=unpraised whistle observation) and verifies byte-for-byte
//!   Tsetlin SRAM + LFSR + action-trace training parity against Rust `TsetlinMachine`
//!   at both checkpoint 120 (pre-reversal: readable thought viewer exports
//!   "WHEN BEL !RAI ... :FETCHKEY") and event 200 (post-reversal: RING BELL!).
//! - Verifies two-copy battery SRAM save (`START`), cold-boot reload, torn-write
//!   power-cut recovery (cutting Page 1 magic recovers Page 0 cleanly), and
//!   `SELECT` "forget me" clean-slate reset.
//! - Verifies abstract-twin search confirms zero trivial open-loop single-action wins.

use crate::audit::find_tool;
use crate::learners::{LFSR_SEED, TsetlinMachine, canonical_200_lesson_log};
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-JACKDAW\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4a44; // "JD"
const SRAM_32K: usize = 32 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_A: u16 = 1 << 8;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_LESSONS: usize = 0x0204;
const W_THOUGHT_ON: usize = 0x0209;
const W_ACTIVE_PG: usize = 0x020b;
const W_SRAM_OK: usize = 0x020e;
const W_FORGOT: usize = 0x020f;
const W_TA_CRC: usize = 0x0210;
const W_FINAL_LFSR: usize = 0x0212;
const W_THOUGHT_TX: usize = 0x0240;
const W_TA_MIRROR: usize = 0x0300;
const W_ACT_TRACE: usize = 0x0400;

fn build_font_2bpp() -> Vec<u8> {
    let letters = scene_tiles::lettering();
    let digits: [[u8; 8]; 10] = [
        [0x70, 0x88, 0x98, 0xa8, 0xc8, 0x88, 0x70, 0],
        [0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70, 0],
        [0x70, 0x88, 0x08, 0x30, 0x40, 0x80, 0xf8, 0],
        [0x70, 0x88, 0x08, 0x30, 0x08, 0x88, 0x70, 0],
        [0x10, 0x30, 0x50, 0x90, 0xf8, 0x10, 0x10, 0],
        [0xf8, 0x80, 0xf0, 0x08, 0x08, 0x88, 0x70, 0],
        [0x38, 0x40, 0xf0, 0x88, 0x88, 0x88, 0x70, 0],
        [0xf8, 0x08, 0x10, 0x20, 0x40, 0x40, 0x40, 0],
        [0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70, 0],
        [0x70, 0x88, 0x88, 0x78, 0x08, 0x10, 0xe0, 0],
    ];
    let syms: [[u8; 8]; 3] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0], // ':' (37)
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0], // '-' (38)
        [0x20, 0x20, 0x20, 0x20, 0x20, 0x00, 0x20, 0], // '!' (39)
    ];
    let mut out = Vec::with_capacity(50 * 16);
    for g in letters {
        out.extend_from_slice(&g);
    }
    for d in digits {
        for row in d {
            out.push(row);
            out.push(0);
        }
    }
    for s in syms {
        for row in s {
            out.push(row);
            out.push(0);
        }
    }
    out.resize(50 * 16, 0);
    out
}

fn assemble_jackdaw(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("jackdaw-build")?;
    let obj = temp.path().join("jackdaw.o");
    let linked = temp.path().join("jackdaw.sfc");
    let src = repo.join("examples/jackdaw/jackdaw.s");
    let inc = repo.join("src");
    let cfg = repo.join(if exhirom {
        "cfg/exhirom6m.cfg"
    } else {
        "cfg/hirom4m.cfg"
    });
    let mut ca_args = vec![
        "--cpu",
        "65816",
        "-I",
        inc.to_str().ok_or("src path not UTF-8")?,
    ];
    if exhirom {
        ca_args.push("-D");
        ca_args.push("JACKDAW_EXHIROM");
    }
    ca_args.extend([
        "-o",
        obj.to_str().ok_or("obj path not UTF-8")?,
        src.to_str().ok_or("src path not UTF-8")?,
    ]);
    run_tool(&ca65, &ca_args)?;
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Jackdaw ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Jackdaw ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Jackdaw ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let font = build_font_2bpp();
    let events = canonical_200_lesson_log();
    let mut rom = assemble_jackdaw(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Jackdaw ROM len {} != {expected}", rom.len()));
    }

    // $C1:0000: 2bpp clock-tower font
    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);

    // Cold archive at $C3:0000 (4M HiROM) or $41:0000 (6M ExHiROM SlowROM)
    let cold_off = if exhirom { 0x41_0000usize } else { 0x03_0000usize };
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());
    for (i, ev) in events.iter().enumerate() {
        let p = cold_off + 0x0010 + i * 2;
        rom[p] = ev.percepts;
        rom[p + 1] = ev.action;
    }

    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    profile.verify(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let exhirom = args.iter().any(|a| a == "--exhirom");
    let force = args.iter().any(|a| a == "--force");
    let rom = build_rom(repo, exhirom)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} ({}, {}, 16-clause Tsetlin learner + readable thought viewer + 2-copy SRAM)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Abstract-twin trivial-win audit (#159): verify no constant single-action policy solves
/// the 4-way context-dependent Fair Day trial (each single action scores exactly 25% = 1/4).
pub(crate) fn abstract_twin_audit() -> (usize, usize) {
    let fair_day = [(0x01u8, 0u8), (0x09u8, 3u8), (0x10u8, 1u8), (0x00u8, 2u8)];
    let best_open_loop = (0..4u8)
        .map(|a| fair_day.iter().filter(|&&(_, want)| want == a).count())
        .max()
        .unwrap_or(0);
    let mut tm = TsetlinMachine::new();
    for ev in canonical_200_lesson_log().into_iter().take(120) {
        tm.update(ev.percepts, ev.action, ev.reward);
    }
    let tm_score = fair_day
        .iter()
        .filter(|&&(p, want)| tm.predict(p) == want)
        .count();
    (best_open_loop, tm_score)
}

fn check_jackdaw_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<(u16, String), String> {
    let events = canonical_200_lesson_log();
    let mut tm_120 = TsetlinMachine::new();
    let mut tm_200 = TsetlinMachine::new();
    let mut trace_200 = [0u8; 200];
    for (i, &ev) in events.iter().enumerate() {
        trace_200[i] = tm_200.predict(ev.percepts);
        tm_200.update(ev.percepts, ev.action, ev.reward);
        if i == 119 {
            tm_120 = tm_200.clone();
        }
    }

    // 1. Live controller replay of first 120 events + L (open thoughts) + START (save Page 0!)
    let mut sram = vec![0xffu8; SRAM_32K];
    let r120 = emu::drive_battery(
        core,
        rom,
        270,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(2) {
                let idx = ((f - 6) / 2) as usize;
                if idx < 120 {
                    return match events[idx].reward {
                        r if r > 0 => BTN_A,
                        r if r < 0 => BTN_B,
                        _ => BTN_Y,
                    };
                }
            }
            if f == 252 {
                return BTN_L;
            }
            if f == 258 {
                return BTN_START;
            }
            0
        },
        &mut sram,
    )?;
    let w120 = r120.wram_prefix(0x0500)?;
    let thought = std::str::from_utf8(&w120[W_THOUGHT_TX..W_THOUGHT_TX + 32])
        .unwrap_or("")
        .trim()
        .to_string();
    if u16::from_le_bytes([w120[W_CANARY], w120[W_CANARY + 1]]) != CANARY_VAL
        || w120[W_READY] != 1
        || w120[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([w120[W_COLD_SIG], w120[W_COLD_SIG + 1]]) != COLD_SIG
        || u16::from_le_bytes([w120[W_LESSONS], w120[W_LESSONS + 1]]) != 120
        || w120[W_THOUGHT_ON] != 1
        || w120[W_ACTIVE_PG] != 0
        || w120[W_TA_MIRROR..W_TA_MIRROR + 256] != tm_120.ta
        || u16::from_le_bytes([w120[W_FINAL_LFSR], w120[W_FINAL_LFSR + 1]]) != tm_120.lfsr
        || !thought.contains("BEL")
        || !thought.contains("!RAI")
        || !thought.contains("FETCHKEY")
    {
        return Err(format!(
            "Jackdaw {expect_board}M 120-event replay failed: lessons={} pg={} thought={thought:?}",
            u16::from_le_bytes([w120[W_LESSONS], w120[W_LESSONS + 1]]),
            w120[W_ACTIVE_PG]
        ));
    }

    // 2. Full 200-event controller replay (including reversal!) + two alternating START commits (Page 0 -> Page 1)
    let mut sram_full = vec![0xffu8; SRAM_32K];
    let r200 = emu::drive_battery(
        core,
        rom,
        445,
        |f| {
            if (6..=244).contains(&f) && (f - 6).is_multiple_of(2) {
                let idx = ((f - 6) / 2) as usize;
                if idx < 120 {
                    return match events[idx].reward {
                        r if r > 0 => BTN_A,
                        r if r < 0 => BTN_B,
                        _ => BTN_Y,
                    };
                }
            }
            if f == 250 {
                return BTN_START; // Save Page 0 mid-session (gen 1)
            }
            if (260..=418).contains(&f) && (f - 260).is_multiple_of(2) {
                let idx = 120 + ((f - 260) / 2) as usize;
                if idx < 200 {
                    return match events[idx].reward {
                        r if r > 0 => BTN_A,
                        r if r < 0 => BTN_B,
                        _ => BTN_Y,
                    };
                }
            }
            if f == 426 {
                return BTN_START; // Save Page 1 after all 200 events (gen 2)
            }
            0
        },
        &mut sram_full,
    )?;
    let w200 = r200.wram_prefix(0x0500)?;
    let got_crc = u16::from_le_bytes([w200[W_TA_CRC], w200[W_TA_CRC + 1]]);
    let want_crc = tm_200.ta_crc16();
    if u16::from_le_bytes([w200[W_LESSONS], w200[W_LESSONS + 1]]) != 200
        || w200[W_ACTIVE_PG] != 1
        || got_crc != want_crc
        || u16::from_le_bytes([w200[W_FINAL_LFSR], w200[W_FINAL_LFSR + 1]]) != tm_200.lfsr
        || w200[W_TA_MIRROR..W_TA_MIRROR + 256] != tm_200.ta
        || w200[W_ACT_TRACE..W_ACT_TRACE + 200] != trace_200
        || sram_full[0x1000 + 10..0x1000 + 266] != tm_200.ta
    {
        return Err(format!(
            "Jackdaw {expect_board}M 200-event training parity mismatch: crc=${got_crc:04x} want ${want_crc:04x} pg={}",
            w200[W_ACTIVE_PG]
        ));
    }

    // 3. Cold-boot reload of Page 1 -> exact 200-event TA bytes + SELECT forget-me reset!
    let mut sram_cold = sram_full.clone();
    let rc = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_cold)?;
    let wc = rc.wram_prefix(0x0400)?;
    if wc[W_SRAM_OK] != 1
        || wc[W_ACTIVE_PG] != 1
        || wc[W_TA_MIRROR..W_TA_MIRROR + 256] != tm_200.ta
    {
        return Err(format!("Jackdaw {expect_board}M cold-boot reload failed"));
    }

    // 4. Torn-write power-cut on Page 1 commit magic -> cold boot cleanly recovers Page 0!
    let mut torn = sram_full.clone();
    torn[0x1003] ^= 0xff; // cut single commit byte '1' on Page 1 ($B0:7003)!
    let rt = emu::drive_battery(core, rom, 20, |_| 0, &mut torn)?;
    let wt = rt.wram_prefix(0x0220)?;
    if wt[W_SRAM_OK] != 1 || wt[W_ACTIVE_PG] != 0 {
        return Err(format!(
            "Jackdaw {expect_board}M torn-write failed to recover Page 0: ok={} pg={}",
            wt[W_SRAM_OK], wt[W_ACTIVE_PG]
        ));
    }

    // 5. SELECT "forget me" clean-slate reset!
    let mut sram_fg = sram_full;
    let rf = emu::drive_battery(
        core,
        rom,
        24,
        |f| if f == 8 { BTN_SELECT } else { 0 },
        &mut sram_fg,
    )?;
    let wf = rf.wram_prefix(0x0400)?;
    if wf[W_FORGOT] != 1
        || u16::from_le_bytes([wf[W_FINAL_LFSR], wf[W_FINAL_LFSR + 1]]) != LFSR_SEED
        || wf[W_TA_MIRROR..W_TA_MIRROR + 256] != [64u8; 256]
    {
        return Err(format!("Jackdaw {expect_board}M forget-me reset failed"));
    }

    Ok((want_crc, thought))
}

/// Dual-core check `jackdaw-check --core <libretro.so>` (#159):
/// verifies Jackdaw on both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("jackdaw-check requires --core <libretro.so>")?;
    let (best_open, tm_fair) = abstract_twin_audit();
    if best_open > 1 || tm_fair != 4 {
        return Err(format!(
            "Jackdaw abstract-twin audit failed: best_open={best_open}/4 tm_fair={tm_fair}/4"
        ));
    }
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let (crc_4m, th_4m) = check_jackdaw_board(&core, &rom_4m, 4)?;
    let (crc_6m, th_6m) = check_jackdaw_board(&core, &rom_6m, 6)?;
    if crc_4m != crc_6m || th_4m != th_6m {
        return Err("Jackdaw 4M vs 6M training parity diverged".into());
    }
    Ok(format!(
        "jackdaw-check 4M:{} 6M:{} OK (200-event pad replay T0 SRAM exact CRC ${crc_4m:04x}, thought={th_4m:?}, 2-copy torn-write recovered, forget-me clean, host twin only, 4 contexts that appear in its 120 training events: best fixed action={best_open}/4 vs TM={tm_fair}/4)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jackdaw_abstract_twin_has_no_trivial_open_loop_win() {
        let (best_open, tm_fair) = abstract_twin_audit();
        assert_eq!(best_open, 1);
        assert_eq!(tm_fair, 4);
    }
}
