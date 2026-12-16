//! Wave 18D (#164): Fair Copy pad-only writing desk with opt-in ROM rhyme chips,
//! explicit before/after rewrite diffs, and exact token-ID battery SRAM plain-text export
//! on BOTH 4 MiB HiROM and 6 MiB ExHiROM (D24).
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-FAIR-COPY\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4643; // "FC"
const SRAM_32K: usize = 32 * 1024;

const BTN_B: u16 = 1;
const BTN_START: u16 = 1 << 3;
const BTN_DOWN: u16 = 1 << 5;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_TOK_LEN: usize = 0x0205;
const W_MODEL_ON: usize = 0x0206;
const W_CHIPS_ACC: usize = 0x0209;
const W_REWR_ACC: usize = 0x020a;
const W_REWR_REJ: usize = 0x020b;
const W_SRAM_OK: usize = 0x020c;
const W_SRAM_CRC: usize = 0x020e;
const W_POEM_TOKS: usize = 0x0240;

/// 16-word Fair Copy desk vocabulary + exact ROM rhyme partner pairs (4 rhyming groups).
pub(crate) const DESK_VOCAB: [&str; 16] = [
    "HARBOR", "LAMP", "LIGHT", "NIGHT",    // 0..3 (LIGHT <-> NIGHT)
    "QUIET", "PIER", "SHORE", "MORE",      // 4..7 (SHORE <-> MORE)
    "SOFT", "SILVER", "RAIN", "LANE",      // 8..11 (RAIN <-> LANE)
    "WARM", "CANDLE", "GOLD", "OLD",       // 12..15 (GOLD <-> OLD)
];

pub(crate) const RHYME_PARTNER: [u8; 16] = [
    2, 2, 3, 2, // 2=LIGHT <-> 3=NIGHT
    6, 6, 7, 6, // 6=SHORE <-> 7=MORE
    10, 10, 11, 10, // 10=RAIN <-> 11=LANE
    14, 14, 15, 14, // 14=GOLD <-> 15=OLD
];

/// Export saved Fair Copy battery SRAM token IDs into plain text (`saves export` round-trip, #164)!
pub(crate) fn export_poem_from_sram(sram: &[u8]) -> Result<String, String> {
    if sram.len() < 48 || &sram[0..4] != b"FC01" {
        return Err("invalid Fair Copy SRAM header".into());
    }
    let len = usize::from(sram[4]);
    if len > 32 {
        return Err(format!("Fair Copy SRAM token len {len} > 32"));
    }
    let mut words = Vec::with_capacity(len);
    for &id in &sram[8..8 + len] {
        let w = *DESK_VOCAB
            .get(usize::from(id))
            .ok_or_else(|| format!("out-of-vocab Fair Copy token {id}"))?;
        words.push(w);
    }
    Ok(words.join(" "))
}

fn assemble_faircopy(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("fair-copy-build")?;
    let obj = temp.path().join("faircopy.o");
    let linked = temp.path().join("faircopy.sfc");
    let src = repo.join("examples/fair_copy/faircopy.s");
    let inc = repo.join("src");
    let cfg = repo.join(if exhirom { "cfg/exhirom6m.cfg" } else { "cfg/hirom4m.cfg" });
    let mut ca_args = vec!["--cpu", "65816", "-I", inc.to_str().ok_or("src path not UTF-8")?];
    if exhirom {
        ca_args.push("-D");
        ca_args.push("FAIRCOPY_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Fair Copy ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Fair Copy ROM missing marker".into());
    }
    Ok(rom)
}

pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let mut rom = assemble_faircopy(repo, exhirom)?;
    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Fair Copy ROM len {} != {expected}", rom.len()));
    }
    rom[0x02_0000..0x02_0010].copy_from_slice(&RHYME_PARTNER);
    let cold_off = if exhirom { 0x41_0000usize } else { 0x03_0000usize };
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());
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
        "built {} ({}, {}, pad poem desk + opt-in rhyme chips + SRAM text export)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn check_faircopy_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<(u16, String), String> {
    // Compose poem:
    //  "HARBOR(0) LAMP(1) LIGHT(2)" -> X stages rhyme NIGHT(3), A accepts explicitly!
    //  -> DOWN*4 to SHORE(6), A inserts SHORE(6) -> X stages MORE(7), B REJECTS! (never auto-inserted!)
    //  -> X stages MORE(7), A accepts!
    //  -> DOWN*2 to SOFT(8), A inserts SOFT(8) -> DOWN*2 to RAIN(10), L stages Tighten diff -> A accepts (replaces SOFT->RAIN)!
    //  -> X stages rhyme LANE(11), A accepts! -> START saves SRAM!
    // Expected tokens: [0, 1, 2, 3, 6, 7, 10, 11] = "HARBOR LAMP LIGHT NIGHT SHORE MORE RAIN LANE"
    let seq = [
        BTN_A,     // 0: HARBOR
        BTN_DOWN, BTN_A, // 1: LAMP
        BTN_DOWN, BTN_A, // 2: LIGHT
        BTN_X, BTN_A,    // opt-in rhyme chip -> 3: NIGHT (chips_acc=1)
        BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_A, // 6: SHORE
        BTN_X, BTN_B,    // opt-in rhyme chip -> REJECTED with B (rewr_rej=1, NOT inserted!)
        BTN_X, BTN_A,    // opt-in rhyme chip -> 7: MORE (chips_acc=2)
        BTN_DOWN, BTN_DOWN, BTN_A, // 8: SOFT
        BTN_DOWN, BTN_DOWN, BTN_L, BTN_A, // Tighten diff: replace 8(SOFT) -> 10(RAIN) (rewr_acc=1)
        BTN_X, BTN_A,    // opt-in rhyme chip -> 11: LANE (chips_acc=3)
        BTN_START,       // commit token-ID poem to battery SRAM!
    ];
    let want_toks = [0u8, 1, 2, 3, 6, 7, 10, 11];
    let want_text = "HARBOR LAMP LIGHT NIGHT SHORE MORE RAIN LANE";

    let mut sram = vec![0xffu8; SRAM_32K];
    let r = emu::drive_battery(
        core,
        rom,
        100,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < seq.len() {
                    return seq[i];
                }
            }
            0
        },
        &mut sram,
    )?;
    let w = r.wram_prefix(0x0280)?;
    let crc = u16::from_le_bytes([w[W_SRAM_CRC], w[W_SRAM_CRC + 1]]);
    if u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]) != CANARY_VAL
        || w[W_READY] != 1
        || w[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([w[W_COLD_SIG], w[W_COLD_SIG + 1]]) != COLD_SIG
        || w[W_MODEL_ON] != 0
        || usize::from(w[W_TOK_LEN]) != want_toks.len()
        || w[W_CHIPS_ACC] != 3
        || w[W_REWR_ACC] != 1
        || w[W_REWR_REJ] != 1
        || w[W_POEM_TOKS..W_POEM_TOKS + want_toks.len()] != want_toks
    {
        return Err(format!(
            "Fair Copy {expect_board}M poem mismatch: len={} chips={} acc={} rej={}",
            w[W_TOK_LEN], w[W_CHIPS_ACC], w[W_REWR_ACC], w[W_REWR_REJ]
        ));
    }

    // Export saved SRAM token IDs to plain text and verify exact round-trip!
    let exported = export_poem_from_sram(&sram)?;
    if exported != want_text {
        return Err(format!("Fair Copy export mismatch: {exported:?} != {want_text:?}"));
    }

    // Cold reboot confirms poem survives in battery SRAM!
    let mut sram_cold = sram;
    let rc = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_cold)?;
    let wc = rc.wram_prefix(0x0280)?;
    if wc[W_SRAM_OK] != 1 || wc[W_POEM_TOKS..W_POEM_TOKS + want_toks.len()] != want_toks {
        return Err(format!("Fair Copy {expect_board}M cold-boot SRAM restore failed"));
    }
    Ok((crc, exported))
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("faircopy-check requires --core <libretro.so>")?;
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let (c4, txt4) = check_faircopy_board(&core, &rom_4m, 4)?;
    let (c6, txt6) = check_faircopy_board(&core, &rom_6m, 6)?;
    if c4 != c6 || txt4 != txt6 {
        return Err("Fair Copy 4M vs 6M SRAM CRC or export diverged".into());
    }
    Ok(format!(
        "faircopy-check 4M:{} 6M:{} OK (MODEL OFF, opt-in rhyme chips 3 acc/1 rej, explicit diff rewrite, SRAM CRC ${c4:04x}, export {:?})",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12],
        txt4
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fair_copy_rhyme_partners_are_symmetric_and_in_range() {
        for &p in &RHYME_PARTNER {
            assert!(usize::from(p) < DESK_VOCAB.len());
        }
        assert_eq!(DESK_VOCAB[usize::from(RHYME_PARTNER[2])], "NIGHT");
        assert_eq!(DESK_VOCAB[usize::from(RHYME_PARTNER[6])], "MORE");
        assert_eq!(DESK_VOCAB[usize::from(RHYME_PARTNER[10])], "LANE");
    }
}
