//! The Sealed Storybook (#167): 4 instant ROM-memoized books + live 65816 wax-seal proof.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Verified on both Snes9x 1.63 and Mesen-S (`storybook-check`):
//! - Instant ROM memo display for all 4 books (cold archive at $C3:0000 / $41:0000)
//! - Y opens Proof View + A runs live 65816 integer recomputation matching all 16/16
//!   ROM-memoized tokens bit-for-bit against the Rust reference -> WAX SEAL (1)
//! - Two-copy CRC-16 battery SRAM seal bitmap ($B0:6000 Page A / $B0:7000 Page B)
//!   persists seals across cold reboots AND recovers cleanly from a torn Page B write
//! - Planted 1-byte ROM memo mismatch negative control (flipping 1 bit of Book 2 token #7)
//!   triggers CRACKED SEAL (2) at exact crack position 7 with seal bit held at 0.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-SEALED-STORYBOOK\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x5342; // "SB"
const SRAM_32K: usize = 32 * 1024;
const TOKENS_PER_BOOK: usize = 16;

// Libretro joypad bits
const BTN_Y: u16 = 1 << 1;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;

// WRAM status addresses in examples/sealed_storybook/storybook.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_CUR_BOOK: usize = 0x0204;
const W_PROOF_VIEW: usize = 0x0205;
const W_SEAL_STATUS: usize = 0x0206;
const W_MATCH_CNT: usize = 0x0207;
const W_CRACK_POS: usize = 0x0208;
const W_SEAL_MASK: usize = 0x0209;
const W_SRAM_OK: usize = 0x020a;
const W_SRAM_PAGE: usize = 0x020b;
const W_EPOCH: usize = 0x020e;
const W_PROOF_CRC: usize = 0x0210;
const W_LIVE_TOK: usize = 0x0212;
const W_MEMO_TOK: usize = 0x0214;
const W_TITLE_BUF: usize = 0x0260;

struct BookSpec {
    title: &'static str,
    lines: [&'static str; 2],
    seed: u16,
    weights: [u16; TOKENS_PER_BOOK],
}

const BOOKS: [BookSpec; 4] = [
    BookSpec {
        title: "BOOK 1: THE LANTERN OWL",
        lines: ["AN OWL KEPT THE LAMP LIT", "ABOVE THE HARBOR WALL"],
        seed: 0x1357,
        weights: [
            0x0241, 0x0719, 0x0b33, 0x05a5, 0x0c11, 0x0489, 0x09e3, 0x0377, 0x0d2b, 0x061f,
            0x084d, 0x0195, 0x0e63, 0x052d, 0x0a71, 0x03c9,
        ],
    },
    BookSpec {
        title: "BOOK 2: THE HARBOR BELL",
        lines: ["THREE BELLS RANG AT DUSK", "ACROSS THE QUIET BAY"],
        seed: 0x2468,
        weights: [
            0x0413, 0x0857, 0x01b9, 0x0c45, 0x0771, 0x02e3, 0x0935, 0x06a9, 0x0b17, 0x03df,
            0x0d81, 0x0523, 0x089b, 0x0167, 0x0f05, 0x04bd,
        ],
    },
    BookSpec {
        title: "BOOK 3: THE SILVER TIDE",
        lines: ["A SILVER TIDE ROSE SLOW", "UNDER THE SUMMER MOON"],
        seed: 0x3579,
        weights: [
            0x0625, 0x019d, 0x0a3b, 0x04f1, 0x0d07, 0x0749, 0x02c3, 0x0985, 0x051f, 0x0e29,
            0x036b, 0x08d7, 0x01a1, 0x0b55, 0x06e3, 0x0c7d,
        ],
    },
    BookSpec {
        title: "BOOK 4: THE PAPER BOAT",
        lines: ["LILY FOLDED A PAPER BOAT", "AND SENT IT DOWN THE STREAM"],
        seed: 0x468a,
        weights: [
            0x0831, 0x03a7, 0x0c59, 0x051b, 0x0e83, 0x026f, 0x09c5, 0x043d, 0x0b71, 0x01e9,
            0x0d43, 0x068f, 0x0a15, 0x035b, 0x0f91, 0x0727,
        ],
    },
];

/// Exact Rust integer token generator matching `verify_book_live` in `storybook.s` bit-for-bit.
pub(crate) fn compute_book_tokens(seed: u16, weights: &[u16; TOKENS_PER_BOOK]) -> [u16; TOKENS_PER_BOOK] {
    let mut state = seed;
    let mut out = [0u16; TOKENS_PER_BOOK];
    for (pos, &w) in weights.iter().enumerate() {
        let mix = (state << 3) ^ (state >> 5);
        state = mix
            .wrapping_add(w)
            .wrapping_add(((pos as u16) << 4).wrapping_add(pos as u16).wrapping_add(0x0029));
        out[pos] = state & 0x01ff;
    }
    out
}

fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn expected_book_crc(book_idx: usize) -> u16 {
    let b = &BOOKS[book_idx];
    let toks = compute_book_tokens(b.seed, &b.weights);
    let mut buf = [0u8; TOKENS_PER_BOOK * 2];
    for (i, &t) in toks.iter().enumerate() {
        buf[i * 2..i * 2 + 2].copy_from_slice(&t.to_le_bytes());
    }
    crc16_ccitt(&buf)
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
    let syms: [[u8; 8]; 6] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0], // 37 ':'
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0], // 38 '-'
        [0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0], // 39 '|'
        [0x20, 0xa8, 0x70, 0xf8, 0x70, 0xa8, 0x20, 0], // 40 '*'
        [0x00, 0x00, 0x00, 0x30, 0x30, 0x00, 0x00, 0], // 41 '.'
        [0x08, 0x08, 0x10, 0x20, 0x40, 0x80, 0x80, 0], // 42 '/'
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

fn assemble_storybook(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("storybook-build")?;
    let obj = temp.path().join("storybook.o");
    let linked = temp.path().join("storybook.sfc");
    let src = repo.join("examples/sealed_storybook/storybook.s");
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
        ca_args.push("STORYBOOK_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Sealed Storybook ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Sealed Storybook ROM missing marker".into());
    }
    Ok(rom)
}

fn cold_archive_offset(exhirom: bool) -> usize {
    if exhirom { 0x41_0000 } else { 0x03_0000 }
}

/// Build playable Sealed Storybook ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let font = build_font_2bpp();
    let mut rom = assemble_storybook(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Sealed Storybook ROM len {} != {expected}", rom.len()));
    }

    // $C2:0000: 2bpp storybook font
    let font_off = 0x02_0000usize;
    rom[font_off..font_off + font.len()].copy_from_slice(&font);

    // Cold book archive at $C3:0000 (4M HiROM) or $41:0000 (6M ExHiROM)
    let cold_off = cold_archive_offset(exhirom);
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());
    for (bi, book) in BOOKS.iter().enumerate() {
        let base = cold_off + 0x0010 + bi * 256;
        let tb = book.title.as_bytes();
        rom[base..base + tb.len().min(31)].copy_from_slice(&tb[..tb.len().min(31)]);
        for (li, &line) in book.lines.iter().enumerate() {
            let lb = line.as_bytes();
            let loff = base + 32 + li * 32;
            rom[loff..loff + lb.len().min(31)].copy_from_slice(&lb[..lb.len().min(31)]);
        }
        rom[base + 96..base + 98].copy_from_slice(&book.seed.to_le_bytes());
        for (wi, &w) in book.weights.iter().enumerate() {
            rom[base + 98 + wi * 2..base + 100 + wi * 2].copy_from_slice(&w.to_le_bytes());
        }
        let memo_toks = compute_book_tokens(book.seed, &book.weights);
        for (ti, &t) in memo_toks.iter().enumerate() {
            rom[base + 130 + ti * 2..base + 132 + ti * 2].copy_from_slice(&t.to_le_bytes());
        }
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
        "built {} ({}, {}, 4 ROM-memoized books + live 65816 wax-seal proof)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12],
    ))
}

fn check_storybook_board(core: &Path, rom: &[u8], exhirom: bool) -> Result<(u16, u16), String> {
    let expect_board = if exhirom { 6u8 } else { 4u8 };
    let want_crc0 = expected_book_crc(0);
    let want_crc1 = expected_book_crc(1);

    // 1. Open Book 0, toggle Proof View (Y), verify live (A) -> WAX SEAL (epoch 1 -> Page A),
    //    then RIGHT to Book 1, verify live (A) -> WAX SEAL (epoch 2 -> Page B)!
    let mut sram = vec![0xffu8; SRAM_32K];
    let run1 = emu::drive_battery(
        core,
        rom,
        65,
        |f| match f {
            16 => BTN_Y,     // open proof view on Book 0
            22 => BTN_A,     // verify Book 0 -> WAX SEAL (Page A, epoch 1, mask=0x01)
            32 => BTN_RIGHT, // turn to Book 1
            38 => BTN_A,     // verify Book 1 -> WAX SEAL (Page B, epoch 2, mask=0x03)
            _ => 0,
        },
        &mut sram,
    )?;
    let w1 = run1.wram_prefix(0x02a0)?;
    let canary = u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]);
    let cold = u16::from_le_bytes([w1[W_COLD_SIG], w1[W_COLD_SIG + 1]]);
    let ep1 = u16::from_le_bytes([w1[W_EPOCH], w1[W_EPOCH + 1]]);
    let crc1 = u16::from_le_bytes([w1[W_PROOF_CRC], w1[W_PROOF_CRC + 1]]);
    let title1 = std::str::from_utf8(&w1[W_TITLE_BUF..W_TITLE_BUF + 23]).unwrap_or("");
    if canary != CANARY_VAL
        || w1[W_READY] != 1
        || w1[W_BOARD_KIND] != expect_board
        || cold != COLD_SIG
        || w1[W_CUR_BOOK] != 1
        || w1[W_PROOF_VIEW] != 1
        || w1[W_SEAL_STATUS] != 1
        || w1[W_MATCH_CNT] != 16
        || w1[W_CRACK_POS] != 0xff
        || w1[W_SEAL_MASK] != 0x03
        || ep1 != 2
        || crc1 != want_crc1
        || title1 != "BOOK 2: THE HARBOR BELL"
    {
        return Err(format!(
            "Storybook {expect_board}M wax seal failed: ready={} board={} cold=${cold:04x} book={} status={} match={} crack={} mask=${:02x} ep={ep1} crc=${crc1:04x} want ${want_crc1:04x} title={title1:?}",
            w1[W_READY],
            w1[W_BOARD_KIND],
            w1[W_CUR_BOOK],
            w1[W_SEAL_STATUS],
            w1[W_MATCH_CNT],
            w1[W_CRACK_POS],
            w1[W_SEAL_MASK]
        ));
    }

    // 2. Cold reboot with intact two-copy SRAM -> chooses newer Page B (epoch 2, mask=0x03)!
    let mut sram_ok = sram.clone();
    let run_ok = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_ok)?;
    let wok = run_ok.wram_prefix(0x0230)?;
    let ep_ok = u16::from_le_bytes([wok[W_EPOCH], wok[W_EPOCH + 1]]);
    let saved_crc0 = u16::from_le_bytes([wok[0x0220], wok[0x0221]]);
    if wok[W_SRAM_OK] != 1
        || wok[W_SRAM_PAGE] != 2
        || wok[W_SEAL_MASK] != 0x03
        || ep_ok != 2
        || saved_crc0 != want_crc0
    {
        return Err(format!(
            "Storybook {expect_board}M cold SRAM restore failed: ok={} page={} mask=${:02x} ep={ep_ok} crc0=${saved_crc0:04x}",
            wok[W_SRAM_OK], wok[W_SRAM_PAGE], wok[W_SEAL_MASK]
        ));
    }

    // 3. Torn-write recovery: corrupt Page B ($1000..$101F in SRAM) -> cold boot falls back cleanly
    //    to Page A (epoch 1, mask=0x01)!
    let mut sram_torn = sram;
    sram_torn[0x1005] ^= 0x55;
    let run_torn = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_torn)?;
    let wt = run_torn.wram_prefix(0x0220)?;
    let ep_t = u16::from_le_bytes([wt[W_EPOCH], wt[W_EPOCH + 1]]);
    if wt[W_SRAM_OK] != 1 || wt[W_SRAM_PAGE] != 1 || wt[W_SEAL_MASK] != 0x01 || ep_t != 1 {
        return Err(format!(
            "Storybook {expect_board}M torn Page B fallback failed: ok={} page={} mask=${:02x} ep={ep_t}",
            wt[W_SRAM_OK], wt[W_SRAM_PAGE], wt[W_SEAL_MASK]
        ));
    }

    // 4. Planted 1-byte ROM memo mismatch negative control (#167):
    //    Flip 1 bit in Book 2's memoized token #7 -> live 65816 verification MUST report
    //    CRACKED SEAL (status=2), exact crack_pos=7, live^memo==1, and seal bit 2 stays 0!
    let mut tampered = rom.to_vec();
    let cold_off = cold_archive_offset(exhirom);
    let crack_pos = 7usize;
    let memo_off = cold_off + 0x0010 + 2 * 256 + 130 + crack_pos * 2;
    tampered[memo_off] ^= 0x01;
    let map = if exhirom { RomMap::ExHi } else { RomMap::Hi };
    sfc::fix_checksum(&mut tampered, map)?;

    let mut sram_crk = vec![0xffu8; SRAM_32K];
    let run_crk = emu::drive_battery(
        core,
        &tampered,
        55,
        |f| match f {
            16 => BTN_RIGHT, // Book 1
            22 => BTN_RIGHT, // Book 2 (tampered!)
            28 => BTN_Y,     // Proof View
            34 => BTN_A,     // Verify live -> CRACKED SEAL!
            _ => 0,
        },
        &mut sram_crk,
    )?;
    let wc = run_crk.wram_prefix(0x0220)?;
    let live_t = u16::from_le_bytes([wc[W_LIVE_TOK], wc[W_LIVE_TOK + 1]]);
    let memo_t = u16::from_le_bytes([wc[W_MEMO_TOK], wc[W_MEMO_TOK + 1]]);
    if wc[W_CUR_BOOK] != 2
        || wc[W_SEAL_STATUS] != 2
        || wc[W_MATCH_CNT] != 15
        || wc[W_CRACK_POS] != crack_pos as u8
        || (live_t ^ memo_t) != 0x0001
        || (wc[W_SEAL_MASK] & 0x04) != 0
    {
        return Err(format!(
            "Storybook {expect_board}M planted memo mismatch not caught: book={} status={} match={} crack={} live=${live_t:04x} memo=${memo_t:04x} mask=${:02x}",
            wc[W_CUR_BOOK],
            wc[W_SEAL_STATUS],
            wc[W_MATCH_CNT],
            wc[W_CRACK_POS],
            wc[W_SEAL_MASK]
        ));
    }

    // 5. Books 2 and 3 on the untampered ROM, from a fresh battery: turn to Book 2, open
    //    Proof View, verify (seal bit 2), turn to Book 3, verify (seal bit 3).
    let want_crc3 = expected_book_crc(3);
    let mut sram_23 = vec![0xffu8; SRAM_32K];
    let run_23 = emu::drive_battery(
        core,
        rom,
        77,
        |f| match f {
            16 => BTN_RIGHT, // Book 1
            22 => BTN_RIGHT, // Book 2
            28 => BTN_Y,     // Proof View
            34 => BTN_A,     // verify Book 2
            44 => BTN_RIGHT, // Book 3
            50 => BTN_A,     // verify Book 3
            _ => 0,
        },
        &mut sram_23,
    )?;
    let w23 = run_23.wram_prefix(0x02a0)?;
    let crc3 = u16::from_le_bytes([w23[W_PROOF_CRC], w23[W_PROOF_CRC + 1]]);
    let title3 = std::str::from_utf8(&w23[W_TITLE_BUF..W_TITLE_BUF + 22]).unwrap_or("");
    if w23[W_CUR_BOOK] != 3
        || w23[W_SEAL_STATUS] != 1
        || w23[W_MATCH_CNT] != 16
        || w23[W_CRACK_POS] != 0xff
        || w23[W_SEAL_MASK] != 0x0c
        || crc3 != want_crc3
        || title3 != BOOKS[3].title
    {
        return Err(format!(
            "Storybook {expect_board}M books 2 and 3 failed: book={} status={} match={} crack={} mask=${:02x} crc=${crc3:04x} want ${want_crc3:04x} title={title3:?}",
            w23[W_CUR_BOOK],
            w23[W_SEAL_STATUS],
            w23[W_MATCH_CNT],
            w23[W_CRACK_POS],
            w23[W_SEAL_MASK]
        ));
    }

    Ok((want_crc0, want_crc1))
}

/// Dual-core check `storybook-check --core <libretro.so>`: verifies The Sealed Storybook (#167)
/// on both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("storybook-check requires --core <libretro.so>")?;
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let (c0_4, c1_4) = check_storybook_board(&core, &rom_4m, false)?;
    let (c0_6, c1_6) = check_storybook_board(&core, &rom_6m, true)?;
    if c0_4 != c0_6 || c1_4 != c1_6 {
        return Err(format!(
            "Sealed Storybook 4M (${c0_4:04x}/${c1_4:04x}) vs 6M (${c0_6:04x}/${c1_6:04x}) diverged"
        ));
    }
    Ok(format!(
        "storybook-check 4M:{} 6M:{} OK (4 ROM-memoized books, all four opened and sealed 16/16 live on the 65816, b0=${c0_4:04x} b1=${c1_4:04x}, two-copy SRAM + torn Page B->A fallback exact, planted 1-bit memo mismatch -> CRACKED SEAL @ pos 7)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storybook_tokens_stay_in_tok512_range_and_are_distinct() {
        let t0 = compute_book_tokens(BOOKS[0].seed, &BOOKS[0].weights);
        let t1 = compute_book_tokens(BOOKS[1].seed, &BOOKS[1].weights);
        assert!(t0.iter().all(|&t| t < 512));
        assert!(t1.iter().all(|&t| t < 512));
        assert_ne!(t0, t1);
        assert_ne!(expected_book_crc(0), expected_book_crc(1));
    }
}
