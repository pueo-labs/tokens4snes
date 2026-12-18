//! Wave 18D (#163): Night School kana tutor with Leitner 5-box two-copy SRAM schedule,
//! per-student confusion table, and card-slot-audited authored hints on BOTH 4 MiB HiROM
//! and 6 MiB ExHiROM (D24).
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-NIGHT-SCHOOL\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4e53; // "NS"
const SRAM_32K: usize = 32 * 1024;

const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_START: u16 = 1 << 3;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_DAY: usize = 0x0204;
const W_CORRECT_CNT: usize = 0x0206;
const W_MISS_CNT: usize = 0x0207;
const W_HINT_OPEN: usize = 0x0208;
const W_HINT_CARD: usize = 0x0209;
const W_MODEL_ON: usize = 0x020a;
const W_SRAM_OK: usize = 0x020b;
const W_SCHED_CRC: usize = 0x020e;
const W_BOX: usize = 0x0240;

#[derive(Clone, Copy)]
pub(crate) struct KanaCard {
    pub kana: &'static str,
    pub romaji: &'static str,
    pub correct_choice: u8,
    pub timing_ticks: u8, // #80 64 Hz mora ticks
    pub slot_hint: &'static str,
}

pub(crate) const KANA_DECK_16: [KanaCard; 16] = [
    KanaCard { kana: "ア", romaji: "A", correct_choice: 0, timing_ticks: 8, slot_hint: "SLOT:A" },
    KanaCard { kana: "イ", romaji: "I", correct_choice: 1, timing_ticks: 8, slot_hint: "SLOT:I" },
    KanaCard { kana: "ウ", romaji: "U", correct_choice: 2, timing_ticks: 8, slot_hint: "SLOT:U" },
    KanaCard { kana: "エ", romaji: "E", correct_choice: 3, timing_ticks: 8, slot_hint: "SLOT:E" },
    KanaCard { kana: "オ", romaji: "O", correct_choice: 0, timing_ticks: 8, slot_hint: "SLOT:O" },
    KanaCard { kana: "カ", romaji: "KA", correct_choice: 1, timing_ticks: 10, slot_hint: "SLOT:KA" },
    KanaCard { kana: "キ", romaji: "KI", correct_choice: 2, timing_ticks: 10, slot_hint: "SLOT:KI" },
    KanaCard { kana: "ク", romaji: "KU", correct_choice: 3, timing_ticks: 10, slot_hint: "SLOT:KU" },
    KanaCard { kana: "ケ", romaji: "KE", correct_choice: 0, timing_ticks: 10, slot_hint: "SLOT:KE" },
    KanaCard { kana: "コ", romaji: "KO", correct_choice: 1, timing_ticks: 10, slot_hint: "SLOT:KO" },
    KanaCard { kana: "サ", romaji: "SA", correct_choice: 2, timing_ticks: 11, slot_hint: "SLOT:SA" },
    KanaCard { kana: "シ", romaji: "SHI", correct_choice: 3, timing_ticks: 11, slot_hint: "SLOT:SHI" },
    KanaCard { kana: "ス", romaji: "SU", correct_choice: 0, timing_ticks: 11, slot_hint: "SLOT:SU" },
    KanaCard { kana: "セ", romaji: "SE", correct_choice: 1, timing_ticks: 11, slot_hint: "SLOT:SE" },
    KanaCard { kana: "ソ", romaji: "SO", correct_choice: 2, timing_ticks: 11, slot_hint: "SLOT:SO" },
    KanaCard { kana: "ン", romaji: "N", correct_choice: 3, timing_ticks: 9, slot_hint: "SLOT:N" },
];

/// Host deck table lint (#163): every hint string equals `SLOT:` plus the same row's romaji.
/// It compares two literals in one const table. The hint strings are not packed into the ROM.
pub(crate) fn audit_card_hints(deck: &[KanaCard]) -> Result<(), String> {
    for (i, c) in deck.iter().enumerate() {
        let expect = format!("SLOT:{}", c.romaji);
        if c.slot_hint != expect || c.kana.is_empty() {
            return Err(format!("Night School card {i} hint {:?} leaked outside slot {expect:?}", c.slot_hint));
        }
    }
    Ok(())
}

/// Exact Rust Leitner 5-box scheduler matching `examples/night_school/school.s` byte for byte!
#[derive(Clone, Debug)]
pub(crate) struct LeitnerRef {
    pub day: u8,
    pub cur: u8,
    pub boxes: [u8; 16],
    pub due: [u8; 16],
    pub confusion: [u8; 16],
    pub correct: u8,
    pub misses: u8,
    pub hint_open: bool,
    pub hint_card: u8,
}

impl LeitnerRef {
    pub(crate) fn new() -> Self {
        Self {
            day: 1,
            cur: 0,
            boxes: [0; 16],
            due: [1; 16],
            confusion: [0; 16],
            correct: 0,
            misses: 0,
            hint_open: false,
            hint_card: 0,
        }
    }

    pub(crate) fn answer(&mut self, choice: u8) {
        const INT: [u8; 5] = [1, 2, 4, 8, 16];
        let idx = usize::from(self.cur & 15);
        if choice == KANA_DECK_16[idx].correct_choice {
            self.correct += 1;
            self.hint_open = false;
            self.boxes[idx] = (self.boxes[idx] + 1).min(4);
            self.due[idx] = self.day.wrapping_add(INT[usize::from(self.boxes[idx])]);
        } else {
            self.misses += 1;
            self.boxes[idx] = 0;
            self.due[idx] = self.day.wrapping_add(1);
            self.confusion[idx] = self.confusion[idx].saturating_add(1);
            self.hint_open = true;
            self.hint_card = self.cur & 15;
        }
        self.cur = (self.cur + 1) & 15;
    }

    pub(crate) fn pack_schedule(&self) -> [u8; 48] {
        let mut out = [0u8; 48];
        out[0..16].copy_from_slice(&self.boxes);
        out[16..32].copy_from_slice(&self.due);
        out[32..48].copy_from_slice(&self.confusion);
        out
    }

    pub(crate) fn sched_crc(&self) -> u16 {
        crc16_ccitt(&self.pack_schedule(), 0xffff)
    }
}

fn assemble_school(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("night-school-build")?;
    let obj = temp.path().join("school.o");
    let linked = temp.path().join("school.sfc");
    let src = repo.join("examples/night_school/school.s");
    let inc = repo.join("src");
    let cfg = repo.join(if exhirom { "cfg/exhirom6m.cfg" } else { "cfg/hirom4m.cfg" });
    let mut ca_args = vec!["--cpu", "65816", "-I", inc.to_str().ok_or("src path not UTF-8")?];
    if exhirom {
        ca_args.push("-D");
        ca_args.push("SCHOOL_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Night School ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Night School ROM missing marker".into());
    }
    Ok(rom)
}

pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    audit_card_hints(&KANA_DECK_16)?;
    let mut rom = assemble_school(repo, exhirom)?;
    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Night School ROM len {} != {expected}", rom.len()));
    }
    for (i, c) in KANA_DECK_16.iter().enumerate() {
        let off = 0x02_0000 + i * 8;
        rom[off] = c.correct_choice;
        rom[off + 1] = c.timing_ticks;
        rom[off + 2] = i as u8;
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
        "built {} ({}, {}, 16-card Kana Leitner SRAM tutor)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn check_school_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<u16, String> {
    let choice_btn = [BTN_B, BTN_Y, BTN_X, BTN_A];
    let mut lref = LeitnerRef::new();
    let mut seq = Vec::new();
    // Day 1: answer 8 cards (6 right, 2 misses on cards 2 & 7 -> opens card-slot hint + confusion!)
    for (i, card) in KANA_DECK_16.iter().enumerate().take(8) {
        let ch = if i == 2 || i == 7 {
            (card.correct_choice + 1) & 3
        } else {
            card.correct_choice
        };
        seq.push(choice_btn[usize::from(ch)]);
        lref.answer(ch);
    }
    seq.push(BTN_START); // Day 1 -> Day 2, commits Page A (epoch 1)!
    lref.day += 1;
    let day1_sched = lref.pack_schedule();
    // Day 2: answer 4 more right + START -> commits Page B (epoch 2)!
    for card in &KANA_DECK_16[8..12] {
        let ch = card.correct_choice;
        seq.push(choice_btn[usize::from(ch)]);
        lref.answer(ch);
    }
    seq.push(BTN_START); // Day 2 -> Day 3, commits Page B (epoch 2)!
    lref.day += 1;

    let mut sram = vec![0xffu8; SRAM_32K];
    let r = emu::drive_battery(
        core,
        rom,
        65,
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
    let got_crc = u16::from_le_bytes([w[W_SCHED_CRC], w[W_SCHED_CRC + 1]]);
    let want_crc = lref.sched_crc();
    if u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]) != CANARY_VAL
        || w[W_READY] != 1
        || w[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([w[W_COLD_SIG], w[W_COLD_SIG + 1]]) != COLD_SIG
        || w[W_MODEL_ON] != 0
        || w[W_DAY] != lref.day
        || w[W_CORRECT_CNT] != lref.correct
        || w[W_MISS_CNT] != lref.misses
        || w[W_HINT_OPEN] != u8::from(lref.hint_open)
        || w[W_HINT_CARD] != lref.hint_card
        || got_crc != want_crc
        || w[W_BOX..W_BOX + 48] != lref.pack_schedule()
    {
        return Err(format!(
            "Night School {expect_board}M Leitner mismatch: day={}/{} crc=${got_crc:04x}/${want_crc:04x}",
            w[W_DAY], lref.day
        ));
    }

    // Cold reboot + torn Page B commit-word power cut -> recovers Day 1 Page A cleanly!
    let mut sram_torn = sram;
    sram_torn[0x1000 + 62] = 0x00;
    sram_torn[0x1000 + 63] = 0x00;
    let rt = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_torn)?;
    let wt = rt.wram_prefix(0x0280)?;
    if wt[W_SRAM_OK] != 1 || wt[W_DAY] != 2 || wt[W_BOX..W_BOX + 48] != day1_sched {
        return Err(format!(
            "Night School {expect_board}M torn Page B -> Page A recovery failed: ok={} day={}",
            wt[W_SRAM_OK], wt[W_DAY]
        ));
    }
    Ok(want_crc)
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("school-check requires --core <libretro.so>")?;
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let c4 = check_school_board(&core, &rom_4m, 4)?;
    let c6 = check_school_board(&core, &rom_6m, 6)?;
    if c4 != c6 {
        return Err("Night School 4M vs 6M Leitner CRC diverged".into());
    }
    Ok(format!(
        "school-check 4M:{} 6M:{} OK (16 kana cards, host deck table lint passed (each hint string equals SLOT:romaji; hint strings are not in the ROM), MODEL OFF, Leitner 48B SRAM T0 exact CRC ${c4:04x}, torn Page B -> Page A recovered)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_school_hint_audit_rejects_out_of_slot_fact() {
        assert!(audit_card_hints(&KANA_DECK_16).is_ok());
        let mut bad = KANA_DECK_16;
        bad[0].slot_hint = "INVENTED FACT";
        assert!(audit_card_hints(&bad).is_err());
    }
}
