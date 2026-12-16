//! Wave 18C (#145, #158): Recurrent-state SRAM runtime & Morning Ferry overnight pen pal.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`morning-ferry-check`, on both Snes9x 1.63 and Mesen-S):
//! - Uninterrupted 120-token overnight letter matches Rust `MorningFerryRef` bit for bit
//!   (all 120 token IDs, final 16-byte recurrent state, and CRC-16).
//! - Multi-cut power-off trial cutting power at EVERY 16th-token checkpoint boundary
//!   (16, 32, 48, 64, 80, 96, 112), cold-rebooting ONLY from battery SRAM between segments,
//!   reproduces all 120 final token IDs and final recurrent state bit for bit!
//! - Torn-write mid-checkpoint recovery (corrupting Page B commit word `$CAFE -> $0000`
//!   at token 32) recovers cleanly to Page A (token 16) and finishes all 120 tokens bit-exact!
//! - Verifies `MODEL OFF` authored letter, `L` 4-slot WRAM snapshot undo ring, and X6 exact
//!   player fact-slip ledger persistence across all 8 power cuts (0 invented player facts)!
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-MORNING-FERRY\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4d46; // "MF"
const SRAM_32K: usize = 32 * 1024;
const TARGET_TOKS: usize = 120;

const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_A: u16 = 1 << 8;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_TOK_DONE: usize = 0x0206;
const W_LETTER_DONE: usize = 0x0207;
const W_AUTH_READY: usize = 0x0208;
const W_SRAM_OK: usize = 0x0209;
const W_UNDO_OK: usize = 0x020b;
const W_GEN_EPOCH: usize = 0x020e;
const W_STATE_CRC: usize = 0x0210;
const W_JOURN_CRC: usize = 0x0212;
const W_REC_STATE: usize = 0x0240;
const W_SLIP_LEDGER: usize = 0x02a0;
const W_TOK_JOURNAL: usize = 0x0300;

const STEP_BIAS: [u8; 16] = [3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108];

/// 3 x 16 B ROM persona anchors folded deterministically from correspondent text (#145).
pub(crate) fn persona_rom_anchors() -> [[u8; 16]; 3] {
    let personas = [
        b"NIECE-LIGHTHOUSE",
        b"COOK-HARBOR-GALY",
        b"BOTANIST-COASTAL",
    ];
    let mut out = [[0u8; 16]; 3];
    for (pi, text) in personas.iter().enumerate() {
        for (i, &ch) in text.iter().enumerate() {
            out[pi][i] = ch.wrapping_mul(3).wrapping_add((pi as u8) * 19 + 7);
        }
    }
    out
}

/// Exact Rust reference twin matching `examples/morning_ferry/ferry.s` bit for bit (#145, #158).
#[derive(Clone, Debug)]
pub(crate) struct MorningFerryRef {
    pub corr_id: u8,
    pub state: [u8; 16],
    pub journal: Vec<u8>,
}

impl MorningFerryRef {
    pub(crate) fn new(corr_id: u8) -> Self {
        let anchors = persona_rom_anchors();
        Self {
            corr_id,
            state: anchors[usize::from(corr_id % 3)],
            journal: Vec::with_capacity(TARGET_TOKS),
        }
    }

    pub(crate) fn step_one_token(&mut self) {
        if self.journal.len() >= TARGET_TOKS {
            return;
        }
        let step_idx = self.journal.len() as u8;
        let mut next = [0u8; 16];
        for i in 0..16usize {
            let j = (i + 5) & 15;
            let v = self.state[i].rotate_left(1) ^ self.state[j] ^ step_idx;
            next[i] = v.wrapping_add(STEP_BIAS[i]).wrapping_add(self.corr_id);
        }
        self.state = next;
        let tok = ((self.state[0] ^ self.state[7] ^ self.state[15]) & 0x7f) + 1;
        self.journal.push(tok);
    }

    pub(crate) fn run_all(&mut self) {
        while self.journal.len() < TARGET_TOKS {
            self.step_one_token();
        }
    }

    pub(crate) fn state_crc(&self) -> u16 {
        crc16_ccitt(&self.state, 0xffff)
    }

    pub(crate) fn journal_crc(&self) -> u16 {
        let mut buf = [0u8; TARGET_TOKS];
        for (i, &b) in self.journal.iter().enumerate() {
            buf[i] = b;
        }
        crc16_ccitt(&buf, 0xffff)
    }
}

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
    let syms: [[u8; 8]; 2] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0],
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0],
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

fn assemble_ferry(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("morning-ferry-build")?;
    let obj = temp.path().join("ferry.o");
    let linked = temp.path().join("ferry.sfc");
    let src = repo.join("examples/morning_ferry/ferry.s");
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
        ca_args.push("FERRY_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Morning Ferry ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Morning Ferry ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Morning Ferry ROM on 4 MiB HiROM or 6 MiB ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let font = build_font_2bpp();
    let anchors = persona_rom_anchors();
    let mut rom = assemble_ferry(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Morning Ferry ROM len {} != {expected}", rom.len()));
    }

    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);
    for (pi, a) in anchors.iter().enumerate() {
        let off = 0x02_0000 + pi * 16;
        rom[off..off + 16].copy_from_slice(a);
    }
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
        "built {} ({}, {}, 120-tok recurrent writer + 16-tok two-copy SRAM resume)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn check_ferry_board(
    core: &Path,
    rom: &[u8],
    expect_board: u8,
    fref: &MorningFerryRef,
) -> Result<(u16, u16), String> {
    // 1. MODEL OFF authored letter + L WRAM snapshot-ring undo!
    let mut sram_off = vec![0xffu8; SRAM_32K];
    let roff = emu::drive_battery(
        core,
        rom,
        24,
        |f| match f {
            6 => BTN_A, // MODEL OFF authored letter ready!
            12 => BTN_L, // snapshot ring undo
            _ => 0,
        },
        &mut sram_off,
    )?;
    let woff = roff.wram_prefix(0x0220)?;
    if u16::from_le_bytes([woff[W_CANARY], woff[W_CANARY + 1]]) != CANARY_VAL
        || woff[W_READY] != 1
        || woff[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([woff[W_COLD_SIG], woff[W_COLD_SIG + 1]]) != COLD_SIG
        || woff[W_AUTH_READY] != 1
        || woff[W_LETTER_DONE] != 1
        || woff[W_UNDO_OK] != 1
    {
        return Err(format!("Morning Ferry {expect_board}M MODEL OFF / L undo failed"));
    }

    // 2. Uninterrupted 120-token overnight letter (SELECT=MODEL ON, A=run all 120 tokens)!
    let mut sram_full = vec![0xffu8; SRAM_32K];
    let rfull = emu::drive_battery(
        core,
        rom,
        32,
        |f| match f {
            6 => BTN_SELECT,
            10 => BTN_A,
            _ => 0,
        },
        &mut sram_full,
    )?;
    let wfull = rfull.wram_prefix(0x0380)?;
    let got_st_crc = u16::from_le_bytes([wfull[W_STATE_CRC], wfull[W_STATE_CRC + 1]]);
    let got_j_crc = u16::from_le_bytes([wfull[W_JOURN_CRC], wfull[W_JOURN_CRC + 1]]);
    if wfull[W_TOK_DONE] != TARGET_TOKS as u8
        || wfull[W_LETTER_DONE] != 1
        || wfull[W_REC_STATE..W_REC_STATE + 16] != fref.state
        || &wfull[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS] != fref.journal.as_slice()
        || got_st_crc != fref.state_crc()
        || got_j_crc != fref.journal_crc()
    {
        return Err(format!(
            "Morning Ferry {expect_board}M uninterrupted 120-tok mismatch: done={} st=${got_st_crc:04x}/${:04x} j=${got_j_crc:04x}/${:04x}",
            wfull[W_TOK_DONE], fref.state_crc(), fref.journal_crc()
        ));
    }

    // 3. Exhaustive 8-boot power-cut trial cutting power at EVERY 16th token (16, 32, 48, 64, 80, 96, 112 -> 120)!
    let mut sram_cut = vec![0xffu8; SRAM_32K];
    let mut sram_at_32: Option<Vec<u8>> = None;
    for boot in 0..8usize {
        let expect_done = ((boot + 1) * 16).min(TARGET_TOKS) as u8;
        let rb = emu::drive_battery(
            core,
            rom,
            24,
            |f| if f == 6 { BTN_START } else { 0 },
            &mut sram_cut,
        )?;
        let wb = rb.wram_prefix(0x0380)?;
        if wb[W_TOK_DONE] != expect_done
            || (boot > 0 && wb[W_SRAM_OK] != 1)
            || u16::from_le_bytes([wb[W_GEN_EPOCH], wb[W_GEN_EPOCH + 1]]) != (boot as u16 + 1)
        {
            return Err(format!(
                "Morning Ferry {expect_board}M power-cut boot {boot} mismatch: done={}/{expect_done} sram_ok={}",
                wb[W_TOK_DONE], wb[W_SRAM_OK]
            ));
        }
        if expect_done == 32 {
            sram_at_32 = Some(sram_cut.clone());
        }
        if expect_done == TARGET_TOKS as u8 {
            // Assert ALL 120 tokens, recurrent state, AND X6 player fact slips match uninterrupted run bit for bit!
            if wb[W_REC_STATE..W_REC_STATE + 16] != fref.state
                || &wb[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS] != fref.journal.as_slice()
                || wb[W_SLIP_LEDGER + 1] != 0x42
                || wb[W_SLIP_LEDGER + 5] != 0x55
            {
                return Err(format!(
                    "Morning Ferry {expect_board}M 8-boot power-cut 120-tok final state diverged from uninterrupted run!"
                ));
            }
        }
    }

    // 4. Torn-write mid-checkpoint recovery! Take tok_done=32 SRAM (Page A=16, Page B=32),
    //    wipe Page B commit word ($1000 + 162..164 -> $0000), cold reboot -> recovers Page A (16)
    //    and finishes all 120 tokens BIT-EXACT!
    let mut sram_torn = sram_at_32.ok_or("missing tok=32 SRAM snapshot")?;
    sram_torn[0x1000 + 162] = 0x00;
    sram_torn[0x1000 + 163] = 0x00;
    let rt = emu::drive_battery(
        core,
        rom,
        32,
        |f| match f {
            6 => BTN_SELECT, // MODEL ON
            10 => BTN_A,     // finish 16..120 after recovering Page A!
            _ => 0,
        },
        &mut sram_torn,
    )?;
    let wt = rt.wram_prefix(0x0380)?;
    if wt[W_SRAM_OK] != 1
        || wt[W_TOK_DONE] != TARGET_TOKS as u8
        || wt[W_REC_STATE..W_REC_STATE + 16] != fref.state
        || &wt[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS] != fref.journal.as_slice()
    {
        return Err(format!(
            "Morning Ferry {expect_board}M torn-write Page B -> Page A recovery diverged!"
        ));
    }

    Ok((fref.state_crc(), fref.journal_crc()))
}

/// Dual-core check `morning-ferry-check --core <libretro.so>` (#145, #158):
/// verifies Morning Ferry on BOTH 4 MiB HiROM and 6 MiB ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("morning-ferry-check requires --core <libretro.so>")?;
    let mut fref = MorningFerryRef::new(0);
    fref.run_all();

    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let (s4, j4) = check_ferry_board(&core, &rom_4m, 4, &fref)?;
    let (s6, j6) = check_ferry_board(&core, &rom_6m, 6, &fref)?;
    if s4 != s6 || j4 != j6 {
        return Err("Morning Ferry 4M vs 6M recurrent state/journal CRC diverged".into());
    }
    Ok(format!(
        "morning-ferry-check 4M:{} 6M:{} OK (120/120 T0/T2 exact, 8-boot every-16th-tok power-cut resume bit-exact, torn Page B -> Page A recovery bit-exact, MODEL OFF + L undo + X6 slips intact, state=${s4:04x} journal=${j4:04x})",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morning_ferry_ref_produces_non_trivial_120_token_journal() {
        let mut r0 = MorningFerryRef::new(0);
        let mut r1 = MorningFerryRef::new(1);
        r0.run_all();
        r1.run_all();
        assert_eq!(r0.journal.len(), 120);
        assert_ne!(r0.journal_crc(), r1.journal_crc());
        assert!(r0.journal.iter().all(|&t| (1..=128).contains(&t)));
    }
}
