//! Lantern Quiz (#162): zero-stall SNES parlor quiz backed by the #146 ROM fact deck.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`quiz-check`, on both Snes9x 1.63 and Mesen-S):
//! - Audits all 16 quiz questions against the shared #146 128-card CC0 deck at build time
//!   (and verifies planted wrong-fact rejection fails closed).
//! - Plays a full 2-player parlor round (8 questions, MODEL OFF default), verifying
//!   canonical answers, equivalent-answer acceptance (e.g. "AU" == "GOLD"), wrong answers,
//!   L Fact-Card Challenge (native 65816 ROM card guard CHECKED=1), START non-repeating
//!   Rematch onto slice 8..15, and CRC-16 battery SRAM persistence across cold reboot.

use crate::audit::find_tool;
use crate::fact_cards::{build_card_deck, djb16, FactCard, FactIndex};
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-LANTERN-QUIZ\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4c51; // "LQ"
const SRAM_32K: usize = 32 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_SLICE_BASE: usize = 0x0204;
const W_Q_IN_ROUND: usize = 0x0205;
const W_ROUND_OVER: usize = 0x0206;
const W_ACTIVE_PLR: usize = 0x0207;
const W_P1_SCORE: usize = 0x0208;
const W_P2_SCORE: usize = 0x0209;
const W_MODEL_ON: usize = 0x020a;
const W_LAST_RESULT: usize = 0x020b;
const W_CHALL_OPEN: usize = 0x020c;
const W_LAST_CARD: usize = 0x020d;
const W_LAST_CHECK: usize = 0x020e;
const W_CHALLENGES: usize = 0x020f;
const W_SRAM_OK: usize = 0x0210;
const W_BEST_P1: usize = 0x0211;
const W_BEST_P2: usize = 0x0212;
const W_MATCHES: usize = 0x0213;
const W_REMATCHES: usize = 0x0214;
const W_SRAM_CRC: usize = 0x021a;
const W_ANS_LOG: usize = 0x0280;
const W_ANS_CNT: usize = 0x02c0;

#[derive(Clone, Debug)]
pub(crate) struct QuizQuestion {
    pub subject: &'static str,
    pub value: &'static str,
    pub prompt: &'static str,
    pub choices: [&'static str; 4],
    pub correct_choice: u8,
    pub equiv_mask: u8, // bitmask of accepted choices (e.g. both "GOLD" and "AU"!)
}

/// 16 authored parlor questions backed 100% by the #146 CC0 128-card deck (two disjoint 8-Q slices).
pub(crate) fn quiz_questions() -> [QuizQuestion; 16] {
    [
        // --- Slice 0 (questions 0..7) ---
        QuizQuestion {
            subject: "GOLD",
            value: "79",
            prompt: "ELEMENT 79 - GOLD OR SYMBOL AU  ",
            choices: ["GOLD  ", "AU    ", "SILVER", "IRON  "],
            correct_choice: 0,
            equiv_mask: 0b0011, // BOTH choice 0 ("GOLD") AND choice 1 ("AU") accepted!
        },
        QuizQuestion {
            subject: "SILVER",
            value: "47",
            prompt: "ELEMENT 47 - SILVER OR AG       ",
            choices: ["COPPER", "SILVER", "AG    ", "LEAD  "],
            correct_choice: 1,
            equiv_mask: 0b0110, // BOTH "SILVER" and "AG" accepted!
        },
        QuizQuestion {
            subject: "IRON",
            value: "26",
            prompt: "ELEMENT 26 - IRON OR SYMBOL FE  ",
            choices: ["NICKEL", "COBALT", "IRON  ", "FE    "],
            correct_choice: 2,
            equiv_mask: 0b1100, // BOTH "IRON" and "FE" accepted!
        },
        QuizQuestion {
            subject: "EVEREST",
            value: "8849",
            prompt: "MT EVEREST PEAK HEIGHT IN METRES",
            choices: ["8849  ", "3776  ", "5895  ", "4808  "],
            correct_choice: 0,
            equiv_mask: 0b0001,
        },
        QuizQuestion {
            subject: "FUJI",
            value: "3776",
            prompt: "MT FUJI PEAK HEIGHT IN METRES   ",
            choices: ["8849  ", "3776  ", "2917  ", "4167  "],
            correct_choice: 1,
            equiv_mask: 0b0010,
        },
        QuizQuestion {
            subject: "MARS",
            value: "2",
            prompt: "HOW MANY MOONS ORBIT MARS       ",
            choices: ["0     ", "1     ", "2     ", "4     "],
            correct_choice: 2,
            equiv_mask: 0b0100,
        },
        QuizQuestion {
            subject: "NILE",
            value: "AFRICA",
            prompt: "CONTINENT OF THE NILE RIVER     ",
            choices: ["ASIA  ", "EUROPE", "ARCTIC", "AFRICA"],
            correct_choice: 3,
            equiv_mask: 0b1000,
        },
        QuizQuestion {
            subject: "CARBON",
            value: "6",
            prompt: "ATOMIC NUMBER OF CARBON         ",
            choices: ["6     ", "7     ", "8     ", "12    "],
            correct_choice: 0,
            equiv_mask: 0b0001,
        },
        // --- Slice 1 (questions 8..15, non-repeating Rematch!) ---
        QuizQuestion {
            subject: "COPPER",
            value: "29",
            prompt: "ELEMENT 29 - COPPER OR CU       ",
            choices: ["COPPER", "CU    ", "ZINC  ", "TIN   "],
            correct_choice: 0,
            equiv_mask: 0b0011,
        },
        QuizQuestion {
            subject: "OXYGEN",
            value: "8",
            prompt: "ATOMIC NUMBER OF OXYGEN         ",
            choices: ["6     ", "8     ", "10    ", "16    "],
            correct_choice: 1,
            equiv_mask: 0b0010,
        },
        QuizQuestion {
            subject: "LEAD",
            value: "82",
            prompt: "ELEMENT 82 - LEAD OR SYMBOL PB  ",
            choices: ["TIN   ", "MERCUR", "LEAD  ", "PB    "],
            correct_choice: 2,
            equiv_mask: 0b1100,
        },
        QuizQuestion {
            subject: "TIN",
            value: "50",
            prompt: "ATOMIC NUMBER OF TIN            ",
            choices: ["47    ", "48    ", "49    ", "50    "],
            correct_choice: 3,
            equiv_mask: 0b1000,
        },
        QuizQuestion {
            subject: "MERCURY",
            value: "88",
            prompt: "PLANET MERCURY ORBIT IN DAYS    ",
            choices: ["88    ", "225   ", "365   ", "687   "],
            correct_choice: 0,
            equiv_mask: 0b0001,
        },
        QuizQuestion {
            subject: "VENUS",
            value: "225",
            prompt: "PLANET VENUS ORBIT IN DAYS      ",
            choices: ["88    ", "225   ", "27    ", "365   "],
            correct_choice: 1,
            equiv_mask: 0b0010,
        },
        QuizQuestion {
            subject: "SATURN",
            value: "6",
            prompt: "PLANET ORDER NUMBER OF SATURN   ",
            choices: ["4     ", "5     ", "6     ", "7     "],
            correct_choice: 2,
            equiv_mask: 0b0100,
        },
        QuizQuestion {
            subject: "MOON",
            value: "27",
            prompt: "LUNAR SIDEREAL ORBIT IN DAYS    ",
            choices: ["14    ", "21    ", "24    ", "27    "],
            correct_choice: 3,
            equiv_mask: 0b1000,
        },
    ]
}

/// Fail-closed build-time audit: every question MUST map to an exact verified #146 card!
pub(crate) fn verify_quiz_against_deck(
    questions: &[QuizQuestion],
    idx: &FactIndex,
) -> Result<Vec<u8>, String> {
    let mut card_ids = Vec::with_capacity(questions.len());
    for (qi, q) in questions.iter().enumerate() {
        let cid = idx.verify_fact(q.subject, q.value).ok_or_else(|| {
            format!(
                "Lantern Quiz Q{qi} ({} = {}) rejected: no matching #146 ROM fact card",
                q.subject, q.value
            )
        })?;
        if (q.equiv_mask & (1 << q.correct_choice)) == 0 {
            return Err(format!("Lantern Quiz Q{qi} equiv_mask omits canonical choice"));
        }
        card_ids.push(cid);
    }
    Ok(card_ids)
}

/// Pack `$C2:0000` Quiz table + shared 128-card `#146` citation table.
pub(crate) fn pack_quiz_bank(
    questions: &[QuizQuestion],
    card_ids: &[u8],
    cards: &[FactCard],
) -> Vec<u8> {
    let mut bank = vec![0u8; 0x0500 + cards.len() * 32];
    bank[0..8].copy_from_slice(b"T4SLQ01\0");
    bank[8..10].copy_from_slice(&(questions.len() as u16).to_le_bytes());
    bank[10..12].copy_from_slice(&8u16.to_le_bytes());
    bank[12..14].copy_from_slice(&(cards.len() as u16).to_le_bytes());
    bank[14..16].copy_from_slice(&0x0500u16.to_le_bytes());

    for (qi, (q, &cid)) in questions.iter().zip(card_ids.iter()).enumerate() {
        let base = 0x0010 + qi * 64;
        bank[base] = cid;
        bank[base + 1] = q.correct_choice;
        bank[base + 2] = q.equiv_mask;
        bank[base + 3] = 0;
        bank[base + 4..base + 6].copy_from_slice(&djb16(q.subject).to_le_bytes());
        bank[base + 6..base + 8].copy_from_slice(&djb16(q.value).to_le_bytes());
        let p = q.prompt.as_bytes();
        let plen = p.len().min(32);
        bank[base + 8..base + 8 + plen].copy_from_slice(&p[..plen]);
        for (ci, choice) in q.choices.iter().enumerate() {
            let cbytes = choice.as_bytes();
            let clen = cbytes.len().min(6);
            bank[base + 40 + ci * 6..base + 40 + ci * 6 + clen].copy_from_slice(&cbytes[..clen]);
        }
    }

    for (cid, card) in cards.iter().enumerate() {
        let base = 0x0500 + cid * 32;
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

/// Exact Rust reference twin matching `examples/lantern_quiz/quiz.s` byte for byte (#162).
#[derive(Clone, Debug, Default)]
pub(crate) struct QuizRef {
    pub slice_base: u8,
    pub q_in_round: u8,
    pub round_over: bool,
    pub active_plr: u8,
    pub p1_score: u8,
    pub p2_score: u8,
    pub last_result: u8,
    pub last_card: u8,
    pub last_check: u8,
    pub challenges: u8,
    pub best_p1: u8,
    pub best_p2: u8,
    pub matches: u8,
    pub rematches: u8,
    pub last_q_idx: u8,
    pub log: Vec<[u8; 4]>,
}

impl QuizRef {
    pub(crate) fn buzz(&mut self, questions: &[QuizQuestion], card_ids: &[u8], choice: u8) {
        if self.round_over {
            return;
        }
        let q_abs = (self.slice_base + self.q_in_round) & 0x0f;
        self.last_q_idx = q_abs;
        let q = &questions[usize::from(q_abs)];
        let bit = 1u8 << choice;
        let res = if (q.equiv_mask & bit) != 0 {
            if choice == q.correct_choice { 1 } else { 2 }
        } else {
            3
        };
        self.last_result = res;
        if res == 1 || res == 2 {
            if self.active_plr == 0 {
                self.p1_score += 1;
            } else {
                self.p2_score += 1;
            }
        }
        if self.log.len() < 16 {
            self.log.push([q_abs, choice, res, card_ids[usize::from(q_abs)]]);
        }
        self.q_in_round += 1;
        if self.q_in_round >= 8 {
            self.round_over = true;
            self.best_p1 = self.best_p1.max(self.p1_score);
            self.best_p2 = self.best_p2.max(self.p2_score);
            self.matches += 1;
        }
    }

    pub(crate) fn challenge(&mut self, card_ids: &[u8]) {
        let q_abs = if self.log.is_empty() {
            (self.slice_base + self.q_in_round) & 0x0f
        } else {
            self.last_q_idx
        };
        self.last_card = card_ids[usize::from(q_abs)];
        self.last_check = 1;
        self.challenges += 1;
    }

    pub(crate) fn rematch(&mut self) {
        self.slice_base = (self.slice_base + 8) & 0x0f;
        self.q_in_round = 0;
        self.round_over = false;
        self.p1_score = 0;
        self.p2_score = 0;
        self.last_result = 0;
        self.rematches += 1;
    }

    pub(crate) fn sram_crc16(&self) -> u16 {
        let mut buf = [0u8; 30];
        buf[0..4].copy_from_slice(b"LQ01");
        buf[4] = self.best_p1;
        buf[5] = self.best_p2;
        buf[6] = self.matches;
        buf[7] = self.challenges;
        buf[8] = self.slice_base;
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

fn assemble_quiz(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("lantern-quiz-build")?;
    let obj = temp.path().join("quiz.o");
    let linked = temp.path().join("quiz.sfc");
    let src = repo.join("examples/lantern_quiz/quiz.s");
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
        ca_args.push("QUIZ_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Lantern Quiz ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Lantern Quiz ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Lantern Quiz ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let cards = build_card_deck()?;
    let idx = FactIndex::build(cards.clone(), true);
    let questions = quiz_questions();
    let card_ids = verify_quiz_against_deck(&questions, &idx)?;
    let deck_bank = pack_quiz_bank(&questions, &card_ids, &cards);
    let font = build_font_2bpp();
    let mut rom = assemble_quiz(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Lantern Quiz ROM len {} != {expected}", rom.len()));
    }

    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);
    rom[0x02_0000..0x02_0000 + deck_bank.len()].copy_from_slice(&deck_bank);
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
        "built {} ({}, {}, 16 #146-verified parlor questions + L Fact-Card Challenge)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn check_quiz_board(
    core: &Path,
    rom: &[u8],
    expect_board: u8,
    questions: &[QuizQuestion],
    card_ids: &[u8],
) -> Result<u16, String> {
    // Full 2-player 8-question round + L Fact-Card Challenge + START non-repeating Rematch + 2nd slice Q8!
    let mut qref = QuizRef::default();
    let mut seq: Vec<u16> = Vec::new();
    // Q0 (GOLD): P1 buzzes choice 1 ("AU" -> equivalent-answer accepted! result=2), then L challenges ROM card!
    seq.push(BTN_Y);
    qref.buzz(questions, card_ids, 1);
    seq.push(BTN_L);
    qref.challenge(card_ids);
    // Switch to P2 (SELECT), Q1 (SILVER): P2 buzzes choice 2 ("AG" -> equiv accepted! result=2)
    seq.push(BTN_SELECT);
    qref.active_plr ^= 1;
    seq.push(BTN_X);
    qref.buzz(questions, card_ids, 2);
    // Switch to P1, Q2 (IRON): P1 buzzes choice 2 ("IRON" -> canonical right! result=1)
    seq.push(BTN_SELECT);
    qref.active_plr ^= 1;
    seq.push(BTN_X);
    qref.buzz(questions, card_ids, 2);
    // Q3 (EVEREST): P1 buzzes choice 1 ("3776" -> wrong! result=3), then L challenges ROM card!
    seq.push(BTN_Y);
    qref.buzz(questions, card_ids, 1);
    seq.push(BTN_L);
    qref.challenge(card_ids);
    // Switch to P2, Q4 (FUJI): P2 buzzes choice 1 ("3776" -> canonical right! result=1)
    seq.push(BTN_SELECT);
    qref.active_plr ^= 1;
    seq.push(BTN_Y);
    qref.buzz(questions, card_ids, 1);
    // Q5 (MARS): P2 buzzes choice 2 ("2" -> right! result=1)
    seq.push(BTN_X);
    qref.buzz(questions, card_ids, 2);
    // Switch to P1, Q6 (NILE): P1 buzzes choice 3 ("AFRICA" -> right! result=1)
    seq.push(BTN_SELECT);
    qref.active_plr ^= 1;
    seq.push(BTN_A);
    qref.buzz(questions, card_ids, 3);
    // Q7 (CARBON): P1 buzzes choice 0 ("6" -> right! finishes round 1 -> P1=4, P2=3, SRAM committed!)
    seq.push(BTN_B);
    qref.buzz(questions, card_ids, 0);
    // Press START for Rematch (advances slice_base 0 -> 8, disjoint questions 8..15!)
    seq.push(BTN_START);
    qref.rematch();
    let want_crc = qref.sram_crc16();
    // Q8 (COPPER, slice 1): P1 buzzes choice 1 ("CU" -> equiv accepted!)
    seq.push(BTN_Y);
    qref.buzz(questions, card_ids, 1);
    // L challenges Q8 card -> confirms non-repeating slice card!
    seq.push(BTN_L);
    qref.challenge(card_ids);

    let mut sram = vec![0xffu8; SRAM_32K];
    let r = emu::drive_battery(
        core,
        rom,
        75,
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
    let w = r.wram_prefix(0x0300)?;
    let got_crc = u16::from_le_bytes([w[W_SRAM_CRC], w[W_SRAM_CRC + 1]]);
    if got_crc != want_crc {
        return Err(format!(
            "Lantern Quiz {expect_board}M SRAM CRC mismatch: got ${got_crc:04x} vs want ${want_crc:04x}"
        ));
    }
    if u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]) != CANARY_VAL
        || w[W_READY] != 1
        || w[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([w[W_COLD_SIG], w[W_COLD_SIG + 1]]) != COLD_SIG
        || w[W_MODEL_ON] != 0
        || w[W_SLICE_BASE] != qref.slice_base
        || w[W_Q_IN_ROUND] != qref.q_in_round
        || w[W_ROUND_OVER] != u8::from(qref.round_over)
        || w[W_ACTIVE_PLR] != qref.active_plr
        || w[W_P1_SCORE] != qref.p1_score
        || w[W_P2_SCORE] != qref.p2_score
        || w[W_LAST_RESULT] != qref.last_result
        || w[W_CHALL_OPEN] != 1
        || w[W_LAST_CARD] != qref.last_card
        || w[W_LAST_CHECK] != 1
        || w[W_CHALLENGES] != qref.challenges
        || w[W_BEST_P1] != qref.best_p1
        || w[W_BEST_P2] != qref.best_p2
        || w[W_MATCHES] != qref.matches
        || w[W_REMATCHES] != qref.rematches
        || usize::from(w[W_ANS_CNT]) != qref.log.len()
    {
        return Err(format!(
            "Lantern Quiz {expect_board}M state mismatch: slice={} q={} p1={}/{} p2={}/{} chall={} best={}/{}",
            w[W_SLICE_BASE], w[W_Q_IN_ROUND], w[W_P1_SCORE], qref.p1_score, w[W_P2_SCORE], qref.p2_score, w[W_CHALLENGES], w[W_BEST_P1], w[W_BEST_P2]
        ));
    }
    for (i, want_row) in qref.log.iter().enumerate() {
        let got_row = &w[W_ANS_LOG + i * 4..W_ANS_LOG + i * 4 + 4];
        if got_row != want_row {
            return Err(format!(
                "Lantern Quiz {expect_board}M log[{i}] mismatch: got {got_row:?} vs want {want_row:?}"
            ));
        }
    }
    // Confirm equivalent answer ("AU" on Q0, "CU" on Q8) scored result=2 and slice 1 didn't repeat slice 0!
    if qref.log[0][2] != 2 || qref.log[8][2] != 2 || qref.log[8][0] != 8 {
        return Err("Lantern Quiz equivalent-answer or rematch non-repeat invariant failed".into());
    }

    // Cold reboot from battery SRAM: verify high scores, match count, and rematch slice survive!
    let mut sram_cold = sram;
    let rc = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_cold)?;
    let wc = rc.wram_prefix(0x0220)?;
    if wc[W_SRAM_OK] != 1
        || wc[W_BEST_P1] != qref.best_p1
        || wc[W_BEST_P2] != qref.best_p2
        || wc[W_MATCHES] != qref.matches
        || wc[W_SLICE_BASE] != 8
    {
        return Err(format!(
            "Lantern Quiz {expect_board}M cold-boot SRAM restore failed: ok={} best={}/{} slice={}",
            wc[W_SRAM_OK], wc[W_BEST_P1], wc[W_BEST_P2], wc[W_SLICE_BASE]
        ));
    }
    Ok(got_crc)
}

/// Dual-core check `quiz-check --core <libretro.so>` (#162):
/// verifies Lantern Quiz on BOTH 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("quiz-check requires --core <libretro.so>")?;
    let cards = build_card_deck()?;
    let idx = FactIndex::build(cards, true);
    let questions = quiz_questions();
    let card_ids = verify_quiz_against_deck(&questions, &idx)?;

    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let crc_4m = check_quiz_board(&core, &rom_4m, 4, &questions, &card_ids)?;
    let crc_6m = check_quiz_board(&core, &rom_6m, 6, &questions, &card_ids)?;
    if crc_4m != crc_6m {
        return Err("Lantern Quiz 4M vs 6M SRAM CRC diverged".into());
    }
    Ok(format!(
        "quiz-check 4M:{} 6M:{} OK (16/16 #146-verified Qs, MODEL OFF playable, equiv answers AU/AG/CU accepted, L Fact-Card Challenge CHECKED=1, non-repeating START rematch, 2P + SRAM CRC ${crc_4m:04x})",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lantern_quiz_rejects_planted_false_card_claim_fail_closed() {
        let cards = build_card_deck().unwrap();
        let idx = FactIndex::build(cards, true);
        let mut qs = quiz_questions();
        assert!(verify_quiz_against_deck(&qs, &idx).is_ok());
        // Plant swapped falsehood: GOLD = 47 (Silver's atomic number!)
        qs[0].value = "47";
        assert!(verify_quiz_against_deck(&qs, &idx).is_err());
    }
}
