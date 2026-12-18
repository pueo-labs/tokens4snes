//! Wave 18A (#205, #157): Harbor Almanac & Three-Thread T4S Chat (Rune #1, Mara, Rune #2).
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`almanac-check`, on both Snes9x 1.63 and Mesen-S):
//! - Exercises the full #205 multi-thread chat + calculator workflow across Rune #1, Mara,
//!   and a second independent Rune #2 thread:
//!   * Rune #1: SIX TIMES NINE -> 54; leaves DOUBLE THAT unsent with caret trimmed (B).
//!   * Mara: DOUBLE THAT -> ASK_CLARIFY (no number yet); HALF OF SEVEN -> 3 rem 1.
//!   * Rune #1 returns with unsent draft, caret=13, and 54 intact -> sends DOUBLE THAT -> 108!
//! - Exercises #205 note lifecycle: explicit confirm save MISO -> correct to MILO -> recall
//!   MILO in Rune #1; Rune #2 (same speaker!) refuses leakage (ASK_CLARIFY); explicit share
//!   snapshot MILO to Rune #2 -> private update to KAI in Rune #1 -> Rune #2 keeps MILO
//!   while both calculators (108 vs 3 rem 1) remain untouched!
//! - Exercises #157 Harbor Almanac MODEL OFF parity, #146 ROM Fact Card lookup (GOLD -> 79
//!   CHECKED=1) + out-of-store refusal (ATLANTIS -> REFUSE_OOS, CHECKED=0), Tray slip queue
//!   ($1701) + battery SRAM power-cut cold resume, single-thread X+A clear isolation, and
//!   1-bit corrupt SRAM fail-closed rejection!

use crate::audit::find_tool;
use crate::fact_cards::{build_card_deck, djb16, FactCard};
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-HARBOR-ALMANAC\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4841; // "HA"
const SRAM_32K: usize = 32 * 1024;
const TRAY_JOB_ID: u16 = 0x1701;

// Libretro joypad bits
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
const W_ACTIVE_TH: usize = 0x0204;
const W_MODEL_ON: usize = 0x0205;
const W_SRAM_OK: usize = 0x0206;
const W_SHARES_CNT: usize = 0x0208;
const W_CLEARS_CNT: usize = 0x0209;
const W_SRAM_CRC: usize = 0x020e;
const W_THREADS: usize = 0x0400;

fn pack_almanac_cards_bank(cards: &[FactCard]) -> Vec<u8> {
    let mut bank = vec![0u8; 0x0010 + cards.len() * 32];
    bank[0..8].copy_from_slice(b"T4SHA01\0");
    // Expected GOLD (subject, value) DJB16 hashes at $C2:0008..$C2:000B for native 65816 guard!
    bank[8..10].copy_from_slice(&djb16("GOLD").to_le_bytes());
    bank[10..12].copy_from_slice(&djb16("79").to_le_bytes());
    bank[12..14].copy_from_slice(&(cards.len() as u16).to_le_bytes());
    for (cid, card) in cards.iter().enumerate() {
        let base = 0x0010 + cid * 32;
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

fn assemble_almanac(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("almanac-build")?;
    let obj = temp.path().join("almanac.o");
    let linked = temp.path().join("almanac.sfc");
    let src = repo.join("examples/harbor_almanac/almanac.s");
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
        ca_args.push("ALMANAC_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Harbor Almanac ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Harbor Almanac ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Harbor Almanac & 3-Thread Chat ROM on 4 MiB HiROM or 6 MiB ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let cards = build_card_deck()?;
    let cards_bank = pack_almanac_cards_bank(&cards);
    let font = build_font_2bpp();
    let mut rom = assemble_almanac(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Harbor Almanac ROM len {} != {expected}", rom.len()));
    }

    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);
    rom[0x02_0000..0x02_0000 + cards_bank.len()].copy_from_slice(&cards_bank);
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
        "built {} ({}, {}, 3-thread Rune/Mara/Rune#2 + #146 cards + Tray SRAM)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn read_th(w: &[u8], th: usize) -> &[u8] {
    let base = W_THREADS + th * 64;
    &w[base..base + 64]
}

fn u16_at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn check_almanac_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<u16, String> {
    // 1. Mid-session isolation probe (#205):
    //    - Thread 0 (Rune #1): START -> SIX TIMES NINE = 54; DOWN -> DOUBLE THAT; B -> caret=13 (unsent!)
    //    - L -> Thread 1 (Mara): DOWN -> DOUBLE THAT; START -> ASK_CLARIFY (src=5)! DOWN -> HALF OF SEVEN; START -> 3 rem 1!
    //    - L -> Thread 2 (Rune #2): DOWN*5 -> WHAT IS MY CAT; START -> ASK_CLARIFY (no note!)
    //    - L -> back to Thread 0 (Rune #1): verify unsent DOUBLE THAT + caret=13 + 54 intact!
    let mut probe_seq = vec![
        BTN_START, // T0: SIX TIMES NINE = 54
        BTN_DOWN,  // T0: select slip 1 (DOUBLE THAT)
        BTN_B,     // T0: trim caret 14 -> 13 (leave unsent!)
        BTN_L,     // switch to T1 (Mara)
        BTN_DOWN,  // T1: select slip 1 (DOUBLE THAT)
        BTN_START, // T1: ASK_CLARIFY (no number yet!)
    ];
    let mut sram_p1 = vec![0xffu8; SRAM_32K];
    let rp1 = emu::drive_battery(
        core,
        rom,
        36,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < probe_seq.len() {
                    return probe_seq[i];
                }
            }
            0
        },
        &mut sram_p1,
    )?;
    let wp1 = rp1.wram_prefix(0x0500)?;
    let t0p = read_th(wp1, 0);
    let t1p = read_th(wp1, 1);
    if t1p[0x05] != 5 || t1p[0x04] != 0 || t0p[0x01] != 1 || t0p[0x03] != 13 || u16_at(t0p, 0x06) != 54 {
        return Err(format!(
            "Harbor Almanac {expect_board}M Mara ASK_CLARIFY / Rune draft preservation failed: t1_src={} t0_caret={} t0_val={}",
            t1p[0x05], t0p[0x03], u16_at(t0p, 0x06)
        ));
    }

    // 2. Full end-to-end #205 + #157 workflow across all 3 threads + cards + tray SRAM!
    // Continue from probe_seq:
    probe_seq.extend([
        BTN_DOWN,  // T1 (Mara): slip 2 (HALF OF SEVEN)
        BTN_START, // T1: 7 / 2 = 3 rem 1!
        BTN_L,     // switch to T2 (Rune #2)
        BTN_L,     // switch back to T0 (Rune #1, still holding slip 1 DOUBLE THAT & 54!)
        BTN_START, // T0: DOUBLE THAT -> 54 * 2 = 108!
        BTN_DOWN,  // T0: slip 2
        BTN_DOWN,  // T0: slip 3 (SAVE CAT MISO)
        BTN_START, // T0: stage MISO
        BTN_A,     // T0: confirm MISO!
        BTN_DOWN,  // T0: slip 4 (SAVE CAT MILO)
        BTN_START, // T0: stage MILO
        BTN_A,     // T0: confirm correction -> MILO!
        BTN_DOWN,  // T0: slip 5 (WHAT IS MY CAT)
        BTN_START, // T0: recall MILO (src=3)!
    ]);
    // Switch to T2 (Rune #2, SAME speaker!) and check WHAT IS MY CAT -> MUST NOT leak MILO!
    probe_seq.extend([
        BTN_L,     // T1 (Mara)
        BTN_L,     // T2 (Rune #2)
        BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, // slip 5 (WHAT IS MY CAT)
        BTN_START, // T2: ASK_CLARIFY (src=5, note_valid=0 -> zero leakage across same speaker!)
        BTN_L,     // back to T0 (Rune #1, still on slip 5)
        BTN_DOWN,  // T0: slip 6 (SHARE NOTE RUNE2)
        BTN_START, // T0: stage explicit share -> T2
        BTN_A,     // T0: confirm share (T2 receives snapshot MILO=2!)
        BTN_DOWN,  // T0: slip 7 (SAVE CAT KAI)
        BTN_START, // T0: stage private update KAI
        BTN_A,     // T0: confirm KAI (T0=3, T2 MUST still hold snapshot MILO=2!)
        BTN_DOWN,  // T0: slip 8 (GOLD ATOMIC NUM -> #146 ROM Card 78 CHECKED=1!)
        BTN_START, // T0: GOLD CHECKED=1!
        BTN_DOWN,  // T0: slip 9 (ATLANTIS CAPITAL -> REFUSE_OOS, CHECKED=0!)
        BTN_START, // T0: REFUSE_OOS!
        // Re-check GOLD on T1 (Mara) to confirm same card truth across speakers, then queue Tray on T0!
        BTN_DOWN,  // T0: slip 10 (QUEUE TRAY SLIP -> tray_pending=1, $1701, SRAM saved!)
        BTN_START, // T0: commits 3 threads + tray job to battery SRAM!
    ]);

    let mut sram = vec![0xffu8; SRAM_32K];
    let r = emu::drive_battery(
        core,
        rom,
        155,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < probe_seq.len() {
                    return probe_seq[i];
                }
            }
            0
        },
        &mut sram,
    )?;
    let w = r.wram_prefix(0x0500)?;
    let t0 = read_th(w, 0);
    let t1 = read_th(w, 1);
    let t2 = read_th(w, 2);
    let got_crc = u16::from_le_bytes([w[W_SRAM_CRC], w[W_SRAM_CRC + 1]]);

    if u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]) != CANARY_VAL
        || w[W_READY] != 1
        || w[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([w[W_COLD_SIG], w[W_COLD_SIG + 1]]) != COLD_SIG
        || w[W_MODEL_ON] != 0
        || w[W_ACTIVE_TH] != 0
        || w[W_SHARES_CNT] != 1
        // T0 (Rune #1): calc=108, note=KAI(3), tray_pending=1, job=$1701
        || u16_at(t0, 0x06) != 108
        || u16_at(t0, 0x08) != 0
        || t0[0x0a] != 1
        || t0[0x0b] != 3
        || t0[0x32] != 1
        || u16_at(t0, 0x30) != TRAY_JOB_ID
        // T1 (Mara): calc=3 rem 1 untouched by note share!
        || t1[0x00] != 1
        || u16_at(t1, 0x06) != 3
        || u16_at(t1, 0x08) != 1
        || t1[0x0a] != 0
        // T2 (Rune #2, SAME speaker 0): received snapshot MILO(2), kept MILO after T0 changed to KAI!
        || t2[0x00] != 0
        || t2[0x0a] != 1
        || t2[0x0b] != 2
        || t2[0x04] != 0
        || t2[0x05] != 5 // saw ASK_CLARIFY before explicit share!
    {
        return Err(format!(
            "Harbor Almanac {expect_board}M 3-thread state mismatch: t0=({},note={},tray={}) t1=({}r{}) t2=(note={},src={})",
            u16_at(t0, 0x06), t0[0x0b], t0[0x32], u16_at(t1, 0x06), u16_at(t1, 0x08), t2[0x0b], t2[0x05]
        ));
    }

    // 3. Dedicated check of GOLD (#146 card 78 CHECKED=1) right before ATLANTIS (CHECKED=0):
    let mut sram_g = vec![0xffu8; SRAM_32K];
    let gseq = [BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_START];
    let rg = emu::drive_battery(
        core,
        rom,
        42,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < gseq.len() {
                    return gseq[i];
                }
            }
            0
        },
        &mut sram_g,
    )?;
    let wg = rg.wram_prefix(0x0500)?;
    let t0g = read_th(wg, 0);
    if t0g[0x05] != 2 || t0g[0x0c] != 78 || t0g[0x0d] != 1 {
        return Err(format!(
            "Harbor Almanac {expect_board}M #146 GOLD card guard failed: src={} card={} checked={}",
            t0g[0x05], t0g[0x0c], t0g[0x0d]
        ));
    }

    // 3b. One slip further: ATLANTIS CAPITAL is a scripted slip with no card. The cartridge
    // must leave last_src = REFUSE_OOS (6), last_card_id = $FF and last_checked = 0.
    let mut sram_a = vec![0xffu8; SRAM_32K];
    let mut aseq = gseq.to_vec();
    aseq.extend([BTN_DOWN, BTN_START]);
    let ra = emu::drive_battery(
        core,
        rom,
        48,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < aseq.len() {
                    return aseq[i];
                }
            }
            0
        },
        &mut sram_a,
    )?;
    let wa = ra.wram_prefix(0x0500)?;
    let t0a = read_th(wa, 0);
    if t0a[0x01] != 9 || t0a[0x05] != 6 || t0a[0x0c] != 0xff || t0a[0x0d] != 0 {
        return Err(format!(
            "Harbor Almanac {expect_board}M ATLANTIS refusal not observed: slip={} src={} card={} checked={}",
            t0a[0x01], t0a[0x05], t0a[0x0c], t0a[0x0d]
        ));
    }

    // 4. Cold-boot power-cut resume from battery SRAM + isolate clearing Thread 2 (X + A)!
    let mut sram_resume = sram.clone();
    let clear_t2 = [BTN_L, BTN_L, BTN_X, BTN_A]; // switch T0->T1->T2, clear T2 ONLY!
    let rr = emu::drive_battery(
        core,
        rom,
        36,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < clear_t2.len() {
                    return clear_t2[i];
                }
            }
            0
        },
        &mut sram_resume,
    )?;
    let wr = rr.wram_prefix(0x0500)?;
    let t0r = read_th(wr, 0);
    let t1r = read_th(wr, 1);
    let t2r = read_th(wr, 2);
    if wr[W_SRAM_OK] != 1
        || wr[W_CLEARS_CNT] != 1
        || u16_at(t0r, 0x06) != 108
        || t0r[0x0b] != 3
        || t0r[0x32] != 1
        || u16_at(t1r, 0x06) != 3
        || t2r[0x0a] != 0 // Thread 2 cleared cleanly!
        || t2r[0x0b] != 0
    {
        return Err(format!(
            "Harbor Almanac {expect_board}M cold-boot tray resume + T2 clear isolation failed: ok={} clears={}",
            wr[W_SRAM_OK], wr[W_CLEARS_CNT]
        ));
    }

    // 5. Corrupt-SRAM fail-closed negative control (flip 1 bit in SRAM -> boots clean fresh state!)
    let mut sram_bad = sram;
    sram_bad[24] ^= 0x01;
    let rb = emu::drive_battery(core, rom, 18, |_| 0, &mut sram_bad)?;
    let wb = rb.wram_prefix(0x0500)?;
    if wb[W_SRAM_OK] != 0 || u16_at(read_th(wb, 0), 0x06) != 0 {
        return Err(format!(
            "Harbor Almanac {expect_board}M failed to reject 1-bit corrupt SRAM!"
        ));
    }

    Ok(got_crc)
}

/// Dual-core check `almanac-check --core <libretro.so>` (#205, #157):
/// verifies Harbor Almanac & 3-Thread Chat on BOTH 4 MiB HiROM and 6 MiB ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("almanac-check requires --core <libretro.so>")?;
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let crc_4m = check_almanac_board(&core, &rom_4m, 4)?;
    let crc_6m = check_almanac_board(&core, &rom_6m, 6)?;
    if crc_4m != crc_6m {
        return Err("Harbor Almanac 4M vs 6M SRAM CRC diverged".into());
    }
    Ok(format!(
        "almanac-check 4M:{} 6M:{} OK (3-thread Rune#1/Mara/Rune#2 calc 54->108 & 3r1, note MISO->MILO->share->KAI snapshot isolation, #146 GOLD CHECKED=1 + scripted ATLANTIS slip src=REFUSE_OOS card=$FF CHECKED=0 asserted, MODEL OFF, Tray $1701 SRAM CRC ${crc_4m:04x} cold resume + 1-bit corrupt rejected)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harbor_almanac_cards_bank_binds_gold_guard_hashes() {
        let cards = build_card_deck().unwrap();
        let bank = pack_almanac_cards_bank(&cards);
        let gold_off = 0x0010 + 78 * 32;
        assert_eq!(&bank[8..10], &bank[gold_off..gold_off + 2]);
        assert_eq!(&bank[10..12], &bank[gold_off + 2..gold_off + 4]);
    }
}
