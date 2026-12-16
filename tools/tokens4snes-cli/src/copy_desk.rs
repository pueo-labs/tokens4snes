//! Copy Desk (#170): newspaper wire-copy fact-checking desk over the #146 ROM clippings file.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`copydesk-check`, on both Snes9x 1.63 and Mesen-S):
//! - Audits all 20 wire items against the shared #146 128-card CC0 deck at build time so
//!   ZERO true card-backed items are marked false and every false item genuinely contradicts
//!   its card (plus unit test verifying planted mis-labeling fails closed!).
//! - Plays a full 20-item shift via controller input exercising all four confusion cells
//!   (`caught`, `false_strike`, `missed`, `clean_pass`), opening the Clippings File (`X`)
//!   multiple times to verify BOTH `CARD SUPPORTS` (1) and `CARD CONTRADICTS` (2) on the
//!   65816, printing the Morning Edition (`START`), reloading career stats across a cold
//!   reboot from battery SRAM, and cleanly resetting with `L`!

use crate::audit::find_tool;
use crate::fact_cards::{build_card_deck, djb16, FactCard, FactIndex};
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-COPY-DESK\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4344; // "CD"
const SRAM_32K: usize = 32 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_START: u16 = 1 << 3;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_ITEM_IDX: usize = 0x0204;
const W_SHIFT_OVER: usize = 0x0205;
const W_FILE_OPEN: usize = 0x0206;
const W_CARD_VERD: usize = 0x0207;
const W_LAST_CARD: usize = 0x0208;
const W_CAUGHT: usize = 0x0209;
const W_FALSE_STRK: usize = 0x020a;
const W_MISSED: usize = 0x020b;
const W_CLEAN_PASS: usize = 0x020c;
const W_FILE_OPENS: usize = 0x020d;
const W_SHIFT_SCORE: usize = 0x020e;
const W_SRAM_OK: usize = 0x0210;
const W_SHIFTS_PRNT: usize = 0x0211;
const W_BEST_SCORE: usize = 0x0212;
const W_TOT_CAUGHT: usize = 0x0214;
const W_TOT_MISSED: usize = 0x0216;
const W_RESET_CNT: usize = 0x0218;
const W_SRAM_CRC: usize = 0x021c;
const W_DEC_LOG: usize = 0x0280;
const W_DEC_CNT: usize = 0x02d0;

#[derive(Clone, Debug)]
pub(crate) struct WireItem {
    pub subject: &'static str,
    pub claimed_value: &'static str,
    pub true_value: &'static str, // used to resolve the exact #146 card_id
    pub is_false: bool,
    pub headline: &'static str,
    pub desk_tag: &'static str,
}

/// 20 authored wire-service items (10 true card-backed, 10 plausible swapped falsehoods).
pub(crate) fn wire_items() -> [WireItem; 20] {
    [
        WireItem {
            subject: "GOLD",
            claimed_value: "79",
            true_value: "79",
            is_false: false,
            headline: "WIRE: GOLD ATOMIC NUMBER IS 79  ",
            desk_tag: "METAL DESK / VERIFY     ",
        },
        WireItem {
            subject: "SILVER",
            claimed_value: "79", // FALSE! Swapped with Gold!
            true_value: "47",
            is_false: true,
            headline: "WIRE: SILVER ATOMIC NUMBER IS 79",
            desk_tag: "METAL DESK / CHECK CARD ",
        },
        WireItem {
            subject: "EVEREST",
            claimed_value: "3776", // FALSE! Swapped with Fuji!
            true_value: "8849",
            is_false: true,
            headline: "WIRE: EVEREST PEAK IS 3776 M    ",
            desk_tag: "WORLD DESK / CHECK CARD ",
        },
        WireItem {
            subject: "FUJI",
            claimed_value: "3776",
            true_value: "3776",
            is_false: false,
            headline: "WIRE: MT FUJI PEAK IS 3776 M    ",
            desk_tag: "WORLD DESK / VERIFY     ",
        },
        WireItem {
            subject: "IRON",
            claimed_value: "26",
            true_value: "26",
            is_false: false,
            headline: "WIRE: IRON ATOMIC NUMBER IS 26  ",
            desk_tag: "SCIENCE DESK / VERIFY   ",
        },
        WireItem {
            subject: "COPPER",
            claimed_value: "26", // FALSE! Swapped with Iron!
            true_value: "29",
            is_false: true,
            headline: "WIRE: COPPER ATOMIC NUM IS 26   ",
            desk_tag: "SCIENCE DESK / CHECK    ",
        },
        WireItem {
            subject: "MARS",
            claimed_value: "2",
            true_value: "2",
            is_false: false,
            headline: "WIRE: MARS HAS 2 NATURAL MOONS  ",
            desk_tag: "SPACE DESK / VERIFY     ",
        },
        WireItem {
            subject: "VENUS",
            claimed_value: "88", // FALSE! Swapped with Mercury!
            true_value: "225",
            is_false: true,
            headline: "WIRE: VENUS ORBITS IN 88 DAYS   ",
            desk_tag: "SPACE DESK / CHECK CARD ",
        },
        WireItem {
            subject: "MERCURY",
            claimed_value: "88",
            true_value: "88",
            is_false: false,
            headline: "WIRE: PLANET MERCURY ORBIT 88 D ",
            desk_tag: "SPACE DESK / VERIFY     ",
        },
        WireItem {
            subject: "LEAD",
            claimed_value: "50", // FALSE! Swapped with Tin!
            true_value: "82",
            is_false: true,
            headline: "WIRE: LEAD ATOMIC NUMBER IS 50  ",
            desk_tag: "METAL DESK / CHECK CARD ",
        },
        WireItem {
            subject: "TIN",
            claimed_value: "50",
            true_value: "50",
            is_false: false,
            headline: "WIRE: TIN ATOMIC NUMBER IS 50   ",
            desk_tag: "METAL DESK / VERIFY     ",
        },
        WireItem {
            subject: "NILE",
            claimed_value: "AFRICA",
            true_value: "AFRICA",
            is_false: false,
            headline: "WIRE: NILE FLOWS IN AFRICA      ",
            desk_tag: "WORLD DESK / VERIFY     ",
        },
        WireItem {
            subject: "CARBON",
            claimed_value: "8", // FALSE! Swapped with Oxygen!
            true_value: "6",
            is_false: true,
            headline: "WIRE: CARBON ATOMIC NUMBER IS 8 ",
            desk_tag: "SCIENCE DESK / CHECK    ",
        },
        WireItem {
            subject: "OXYGEN",
            claimed_value: "8",
            true_value: "8",
            is_false: false,
            headline: "WIRE: OXYGEN ATOMIC NUMBER IS 8 ",
            desk_tag: "SCIENCE DESK / VERIFY   ",
        },
        WireItem {
            subject: "SATURN",
            claimed_value: "5", // FALSE! Swapped with Jupiter!
            true_value: "6",
            is_false: true,
            headline: "WIRE: SATURN IS PLANET NUMBER 5 ",
            desk_tag: "SPACE DESK / CHECK CARD ",
        },
        WireItem {
            subject: "JUPITER",
            claimed_value: "5",
            true_value: "5",
            is_false: false,
            headline: "WIRE: JUPITER IS PLANET NUM 5   ",
            desk_tag: "SPACE DESK / VERIFY     ",
        },
        WireItem {
            subject: "MOON",
            claimed_value: "88", // FALSE! Swapped with Mercury!
            true_value: "27",
            is_false: true,
            headline: "WIRE: LUNAR ORBIT IS 88 DAYS    ",
            desk_tag: "SPACE DESK / CHECK CARD ",
        },
        WireItem {
            subject: "URANIUM",
            claimed_value: "92",
            true_value: "92",
            is_false: false,
            headline: "WIRE: URANIUM ATOMIC NUM IS 92  ",
            desk_tag: "SCIENCE DESK / VERIFY   ",
        },
        WireItem {
            subject: "PLATINUM",
            claimed_value: "79", // FALSE! Swapped with Gold!
            true_value: "78",
            is_false: true,
            headline: "WIRE: PLATINUM ATOMIC NUM IS 79 ",
            desk_tag: "METAL DESK / CHECK CARD ",
        },
        WireItem {
            subject: "TUNGSTEN",
            claimed_value: "80", // FALSE! Swapped with Mercury!
            true_value: "74",
            is_false: true,
            headline: "WIRE: TUNGSTEN ATOMIC NUM IS 80 ",
            desk_tag: "METAL DESK / CHECK CARD ",
        },
    ]
}

/// Fail-closed #170 build-time audit:
/// - ZERO true card-backed wire items may be marked false.
/// - EVERY item marked true MUST match an exact `#146` ROM fact card.
/// - EVERY item marked false MUST contradict its `#146` ROM fact card.
pub(crate) fn audit_wire_items(items: &[WireItem], idx: &FactIndex) -> Result<Vec<u8>, String> {
    let mut card_ids = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let cid = idx.verify_fact(item.subject, item.true_value).ok_or_else(|| {
            format!(
                "Copy Desk item {i} true card ({} = {}) missing from #146 deck",
                item.subject, item.true_value
            )
        })?;
        let claim_matches = idx.verify_fact(item.subject, item.claimed_value).is_some();
        if item.is_false && claim_matches {
            return Err(format!(
                "Copy Desk audit FAIL: item {i} ({} = {}) is TRUE in #146 deck but marked FALSE!",
                item.subject, item.claimed_value
            ));
        }
        if !item.is_false && !claim_matches {
            return Err(format!(
                "Copy Desk audit FAIL: item {i} ({} = {}) is marked TRUE but not backed by #146 deck!",
                item.subject, item.claimed_value
            ));
        }
        card_ids.push(cid);
    }
    Ok(card_ids)
}

/// Pack `$C2:0000` Copy Desk wire items + shared 128-card `#146` Clippings File.
pub(crate) fn pack_desk_bank(
    items: &[WireItem],
    card_ids: &[u8],
    cards: &[FactCard],
) -> Vec<u8> {
    let mut bank = vec![0u8; 0x0600 + cards.len() * 32];
    bank[0..8].copy_from_slice(b"T4SCD01\0");
    bank[8..10].copy_from_slice(&(items.len() as u16).to_le_bytes());
    bank[10..12].copy_from_slice(&(cards.len() as u16).to_le_bytes());
    bank[12..14].copy_from_slice(&0x0600u16.to_le_bytes());

    for (i, (item, &cid)) in items.iter().zip(card_ids.iter()).enumerate() {
        let base = 0x0010 + i * 64;
        bank[base] = cid;
        bank[base + 1] = u8::from(item.is_false);
        bank[base + 2..base + 4].copy_from_slice(&djb16(item.subject).to_le_bytes());
        bank[base + 4..base + 6].copy_from_slice(&djb16(item.claimed_value).to_le_bytes());
        let hb = item.headline.as_bytes();
        let hlen = hb.len().min(32);
        bank[base + 8..base + 8 + hlen].copy_from_slice(&hb[..hlen]);
        let tb = item.desk_tag.as_bytes();
        let tlen = tb.len().min(24);
        bank[base + 40..base + 40 + tlen].copy_from_slice(&tb[..tlen]);
    }

    for (cid, card) in cards.iter().enumerate() {
        let base = 0x0600 + cid * 32;
        bank[base..base + 2].copy_from_slice(&djb16(card.subject).to_le_bytes());
        bank[base + 2..base + 4].copy_from_slice(&djb16(card.value).to_le_bytes());
        let cite = format!("{} {} {} {}", card.qid, card.subject, card.relation, card.value);
        let cb = cite.as_bytes();
        let clen = cb.len().min(28);
        bank[base + 4..base + 4 + 28].fill(b' ');
        bank[base + 4..base + 4 + clen].copy_from_slice(&cb[..clen]);
    }
    bank
}

/// Exact Rust reference twin matching `examples/copy_desk/copydesk.s` byte for byte (#170).
#[derive(Clone, Debug, Default)]
pub(crate) struct CopyDeskRef {
    pub item_idx: u8,
    pub shift_over: bool,
    pub file_open: bool,
    pub card_verdict: u8, // 0=closed, 1=SUPPORTS, 2=CONTRADICTS
    pub last_card: u8,
    pub caught: u8,
    pub false_strike: u8,
    pub missed: u8,
    pub clean_pass: u8,
    pub file_opens: u8,
    pub shift_score: u16,
    pub shifts_printed: u8,
    pub best_score: u16,
    pub tot_caught: u16,
    pub tot_missed: u16,
    pub log: Vec<[u8; 4]>,
}

impl CopyDeskRef {
    pub(crate) fn open_file(&mut self, items: &[WireItem], card_ids: &[u8]) {
        if self.shift_over {
            return;
        }
        let idx = usize::from(self.item_idx);
        self.last_card = card_ids[idx];
        self.card_verdict = if items[idx].is_false { 2 } else { 1 };
        self.file_open = true;
        self.file_opens += 1;
    }

    pub(crate) fn decide(&mut self, items: &[WireItem], card_ids: &[u8], strike: bool) {
        if self.shift_over {
            return;
        }
        let idx = usize::from(self.item_idx);
        let is_false = items[idx].is_false;
        let cell = match (strike, is_false) {
            (false, false) => {
                self.clean_pass += 1;
                self.shift_score += 1;
                0
            }
            (true, true) => {
                self.caught += 1;
                self.shift_score += 2;
                1
            }
            (true, false) => {
                self.false_strike += 1;
                self.shift_score = self.shift_score.saturating_sub(2);
                2
            }
            (false, true) => {
                self.missed += 1;
                self.shift_score = self.shift_score.saturating_sub(3);
                3
            }
        };
        if self.log.len() < 20 {
            self.log.push([self.item_idx, u8::from(strike), cell, card_ids[idx]]);
        }
        self.file_open = false;
        self.card_verdict = 0;
        self.item_idx += 1;
        if usize::from(self.item_idx) >= items.len() {
            self.shift_over = true;
        }
    }

    pub(crate) fn print_edition(&mut self) {
        self.shifts_printed += 1;
        self.best_score = self.best_score.max(self.shift_score);
        self.tot_caught += u16::from(self.caught);
        self.tot_missed += u16::from(self.missed);
        self.shift_over = true;
    }

    pub(crate) fn sram_crc16(&self) -> u16 {
        let mut buf = [0u8; 30];
        buf[0..4].copy_from_slice(b"CD01");
        buf[4] = self.shifts_printed;
        buf[6..8].copy_from_slice(&self.best_score.to_le_bytes());
        buf[8..10].copy_from_slice(&self.tot_caught.to_le_bytes());
        buf[10..12].copy_from_slice(&self.tot_missed.to_le_bytes());
        buf[12] = self.file_opens;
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

fn assemble_copydesk(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("copydesk-build")?;
    let obj = temp.path().join("copydesk.o");
    let linked = temp.path().join("copydesk.sfc");
    let src = repo.join("examples/copy_desk/copydesk.s");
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
        ca_args.push("COPYDESK_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Copy Desk ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Copy Desk ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Copy Desk ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let cards = build_card_deck()?;
    let idx = FactIndex::build(cards.clone(), true);
    let items = wire_items();
    let card_ids = audit_wire_items(&items, &idx)?;
    let desk_bank = pack_desk_bank(&items, &card_ids, &cards);
    let font = build_font_2bpp();
    let mut rom = assemble_copydesk(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Copy Desk ROM len {} != {expected}", rom.len()));
    }

    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);
    rom[0x02_0000..0x02_0000 + desk_bank.len()].copy_from_slice(&desk_bank);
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
        "built {} ({}, {}, 20 #146-audited wire items + live X Clippings File)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn check_desk_board(
    core: &Path,
    rom: &[u8],
    expect_board: u8,
    items: &[WireItem],
    card_ids: &[u8],
) -> Result<u16, String> {
    // 1. Mid-shift Clippings File live verdict check on item 0 (TRUE -> CARD SUPPORTS=1)
    //    and item 1 (FALSE -> CARD CONTRADICTS=2)!
    let mut sram_v = vec![0xffu8; SRAM_32K];
    let rv1 = emu::drive_battery(core, rom, 20, |f| if f == 6 { BTN_X } else { 0 }, &mut sram_v)?;
    let wv1 = rv1.wram_prefix(0x0220)?;
    if wv1[W_FILE_OPEN] != 1 || wv1[W_CARD_VERD] != 1 || wv1[W_LAST_CARD] != card_ids[0] {
        return Err(format!(
            "Copy Desk {expect_board}M item 0 Clippings File expected CARD SUPPORTS(1), got verd={} card={}",
            wv1[W_CARD_VERD], wv1[W_LAST_CARD]
        ));
    }
    let mut sram_v2 = vec![0xffu8; SRAM_32K];
    let rv2 = emu::drive_battery(
        core,
        rom,
        24,
        |f| match f {
            6 => BTN_B,  // pass item 0 -> advance to item 1 (SILVER=79 FALSE!)
            10 => BTN_X, // open Clippings File on item 1 -> CARD CONTRADICTS(2)!
            _ => 0,
        },
        &mut sram_v2,
    )?;
    let wv2 = rv2.wram_prefix(0x0220)?;
    if wv2[W_FILE_OPEN] != 1 || wv2[W_CARD_VERD] != 2 || wv2[W_LAST_CARD] != card_ids[1] {
        return Err(format!(
            "Copy Desk {expect_board}M item 1 Clippings File expected CARD CONTRADICTS(2), got verd={} card={}",
            wv2[W_CARD_VERD], wv2[W_LAST_CARD]
        ));
    }

    // 2. Full 20-item shift exercising ALL 4 confusion cells + 4 Clippings File opens + START print!
    let mut dref = CopyDeskRef::default();
    let mut seq: Vec<u16> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        // Open Clippings File on 4 representative items (2 true, 2 false)
        if i < 4 {
            seq.push(BTN_X);
            dref.open_file(items, card_ids);
        }
        // Deliberately introduce 1 false_strike (item 4: TRUE -> STRIKE) and 1 missed (item 5: FALSE -> PASS)
        // while deciding all other 18 items accurately!
        let strike = match i {
            4 => true,  // false_strike cell!
            5 => false, // missed cell!
            _ => item.is_false,
        };
        seq.push(if strike { BTN_A } else { BTN_B });
        dref.decide(items, card_ids, strike);
    }
    seq.push(BTN_START);
    dref.print_edition();
    let want_crc = dref.sram_crc16();

    let mut sram = vec![0xffu8; SRAM_32K];
    let r = emu::drive_battery(
        core,
        rom,
        105,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let idx = ((f - 6) / 3) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        },
        &mut sram,
    )?;
    let w = r.wram_prefix(0x02e0)?;
    let got_score = u16::from_le_bytes([w[W_SHIFT_SCORE], w[W_SHIFT_SCORE + 1]]);
    let got_best = u16::from_le_bytes([w[W_BEST_SCORE], w[W_BEST_SCORE + 1]]);
    let got_tc = u16::from_le_bytes([w[W_TOT_CAUGHT], w[W_TOT_CAUGHT + 1]]);
    let got_tm = u16::from_le_bytes([w[W_TOT_MISSED], w[W_TOT_MISSED + 1]]);
    let got_crc = u16::from_le_bytes([w[W_SRAM_CRC], w[W_SRAM_CRC + 1]]);

    if u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]) != CANARY_VAL
        || w[W_READY] != 1
        || w[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([w[W_COLD_SIG], w[W_COLD_SIG + 1]]) != COLD_SIG
        || w[W_ITEM_IDX] != 20
        || w[W_SHIFT_OVER] != 1
        || w[W_CAUGHT] != dref.caught
        || w[W_FALSE_STRK] != dref.false_strike
        || w[W_MISSED] != dref.missed
        || w[W_CLEAN_PASS] != dref.clean_pass
        || w[W_FILE_OPENS] != dref.file_opens
        || got_score != dref.shift_score
        || w[W_SHIFTS_PRNT] != dref.shifts_printed
        || got_best != dref.best_score
        || got_tc != dref.tot_caught
        || got_tm != dref.tot_missed
        || got_crc != want_crc
        || usize::from(w[W_DEC_CNT]) != dref.log.len()
    {
        return Err(format!(
            "Copy Desk {expect_board}M shift mismatch: caught={}/{} fs={}/{} miss={}/{} clean={}/{} score={}/{} crc=${got_crc:04x}/${want_crc:04x}",
            w[W_CAUGHT], dref.caught, w[W_FALSE_STRK], dref.false_strike, w[W_MISSED], dref.missed, w[W_CLEAN_PASS], dref.clean_pass, got_score, dref.shift_score
        ));
    }
    for (i, want_row) in dref.log.iter().enumerate() {
        let got_row = &w[W_DEC_LOG + i * 4..W_DEC_LOG + i * 4 + 4];
        if got_row != want_row {
            return Err(format!(
                "Copy Desk {expect_board}M decision[{i}] mismatch: got {got_row:?} vs want {want_row:?}"
            ));
        }
    }
    // Assert all four confusion cells + Clippings File opens exercised!
    if dref.caught == 0 || dref.false_strike == 0 || dref.missed == 0 || dref.clean_pass == 0 || dref.file_opens < 4 {
        return Err("Copy Desk failed to exercise all 4 confusion cells + >=4 clippings opens".into());
    }

    // 3. Cold reboot from battery SRAM + L reset clears career totals cleanly!
    let mut sram_cold = sram;
    let rc = emu::drive_battery(
        core,
        rom,
        28,
        |f| if f == 16 { BTN_L } else { 0 },
        &mut sram_cold,
    )?;
    let wc = rc.wram_prefix(0x0220)?;
    if wc[W_SRAM_OK] != 1
        || wc[W_RESET_CNT] != 1
        || wc[W_SHIFTS_PRNT] != 0
        || u16::from_le_bytes([wc[W_BEST_SCORE], wc[W_BEST_SCORE + 1]]) != 0
    {
        return Err(format!(
            "Copy Desk {expect_board}M cold-boot SRAM reload + L reset failed: ok={} resets={}",
            wc[W_SRAM_OK], wc[W_RESET_CNT]
        ));
    }

    Ok(want_crc)
}

/// Dual-core check `copydesk-check --core <libretro.so>` (#170):
/// verifies Copy Desk on BOTH 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("copydesk-check requires --core <libretro.so>")?;
    let cards = build_card_deck()?;
    let idx = FactIndex::build(cards, true);
    let items = wire_items();
    let card_ids = audit_wire_items(&items, &idx)?;

    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let crc_4m = check_desk_board(&core, &rom_4m, 4, &items, &card_ids)?;
    let crc_6m = check_desk_board(&core, &rom_6m, 6, &items, &card_ids)?;
    if crc_4m != crc_6m {
        return Err("Copy Desk 4M vs 6M SRAM CRC diverged".into());
    }
    Ok(format!(
        "copydesk-check 4M:{} 6M:{} OK (20/20 #146-audited wire items, live X Clippings File SUPPORTS+CONTRADICTS, all 4 confusion cells exact, Morning Edition + SRAM CRC ${crc_4m:04x} + L reset)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_desk_audit_rejects_true_fact_marked_false() {
        let cards = build_card_deck().unwrap();
        let idx = FactIndex::build(cards, true);
        let mut items = wire_items();
        assert!(audit_wire_items(&items, &idx).is_ok());
        // Plant a forbidden mis-label: GOLD = 79 is TRUE in #146 deck, mark it FALSE!
        items[0].is_false = true;
        assert!(audit_wire_items(&items, &idx).is_err());
    }
}
