//! Singing Telegram (#169): two CPUs write and sing one small song.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24) reusing the <= 4 KiB ARAM Option A formant-wave SPC700 engine.
//!
//! Controller-only flow verified on both Snes9x 1.63 and Mesen-S (`telegram-check`):
//! - Enter recipient name ("SAM") + select occasion ("NEW HOME") strictly via pad
//! - SPC700 vamps while 65816 expands 4-line verse + syllable-aligned sung melody
//! - Sings telegram with brass karaoke progression
//! - Mid-song B cancel clears audio to silence immediately
//! - X replays exact telegram without retyping (including after cold battery SRAM boot)
//! - Version-mismatched and corrupt SRAM payloads are rejected fail-closed.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles, signal_voice, speech_fe};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-SINGING-TELEGRAM\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x5447; // "TG"
const SRAM_32K: usize = 32 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_START: u16 = 1 << 3;
const BTN_UP: u16 = 1 << 4;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

// WRAM status addresses in examples/singing_telegram/telegram.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_MODE: usize = 0x0201;
const W_BOARD_KIND: usize = 0x0202;
const W_COLD_SIG: usize = 0x0204;
const W_OCCASION: usize = 0x0207;
const W_NAME_LEN: usize = 0x0208;
const W_STREAM_LEN: usize = 0x020a;
const W_KARAOKE_IX: usize = 0x0210;
const W_VAMP_DONE: usize = 0x0212;
const W_CANCELLED: usize = 0x0213;
const W_REPLAY_CNT: usize = 0x0214;
const W_SRAM_OK: usize = 0x0215;
const W_SRAM_ERR: usize = 0x0216;
const W_VERSE_CRC: usize = 0x021c;
const W_NAME_BUF: usize = 0x0240;
const W_VERSE_BUF: usize = 0x0300;

struct OccasionSpec {
    title: &'static str,
    lines: [&'static str; 4],
    prefix_phones: &'static [(u8, u8, u8)], // (phone_id, dur_ticks, f0_idx)
    suffix_phones: &'static [(u8, u8, u8)],
}

// 6 original Apache-2.0 occasions with '*' name slot and Option A sung phone+melody targets.
const OCCASIONS: [OccasionSpec; 6] = [
    OccasionSpec {
        title: "BIRTHDAY",
        lines: [
            "HAPPY BIRTHDAY DEAR *",
            "ALL THE BELLS RING CLEAR",
            "MAKE A WISH ON THE CAKE",
            "TO A BRIGHT NEW YEAR",
        ],
        prefix_phones: &[
            (speech_fe::P_HH, 4, 24),
            (speech_fe::P_AE, 6, 24),
            (speech_fe::P_P, 4, 28),
            (speech_fe::P_IY, 6, 28),
        ],
        suffix_phones: &[
            (speech_fe::P_L, 4, 32),
            (speech_fe::P_AA, 8, 36),
            (speech_fe::P_N, 6, 32),
            (speech_fe::P_IY, 8, 28),
        ],
    },
    OccasionSpec {
        title: "NEW HOME",
        lines: [
            "WARM NEW HOME TO *",
            "LAMP LIT BY THE DOOR",
            "GOOD TEA ON THE TABLE",
            "PEACE UPON YOUR FLOOR",
        ],
        prefix_phones: &[
            (speech_fe::P_W, 4, 24),
            (speech_fe::P_AO, 6, 28),
            (speech_fe::P_M, 5, 28),
            (speech_fe::P_N, 4, 32),
            (speech_fe::P_UW, 6, 32),
        ],
        suffix_phones: &[
            (speech_fe::P_HH, 4, 36),
            (speech_fe::P_AO, 8, 32),
            (speech_fe::P_M, 6, 28),
            (speech_fe::P_IY, 8, 24),
        ],
    },
    OccasionSpec {
        title: "THANK YOU",
        lines: [
            "MANY THANKS TO *",
            "KIND IN WORD AND DEED",
            "YOU WERE RIGHT ON TIME",
            "FOR A FRIEND IN NEED",
        ],
        prefix_phones: &[
            (speech_fe::P_M, 4, 24),
            (speech_fe::P_EH, 6, 28),
            (speech_fe::P_N, 4, 30),
            (speech_fe::P_IY, 6, 32),
        ],
        suffix_phones: &[
            (speech_fe::P_S, 4, 32),
            (speech_fe::P_AA, 8, 28),
            (speech_fe::P_UW, 8, 24),
        ],
    },
    OccasionSpec {
        title: "BON VOYAGE",
        lines: [
            "FAIR WINDS NOW TO *",
            "SAIL THE HARBOR WIDE",
            "MAY THE LIGHTHOUSE SHINE",
            "ON THE MORNING TIDE",
        ],
        prefix_phones: &[
            (speech_fe::P_F, 4, 24),
            (speech_fe::P_EH, 6, 28),
            (speech_fe::P_R, 5, 32),
        ],
        suffix_phones: &[
            (speech_fe::P_S, 4, 36),
            (speech_fe::P_EH, 8, 32),
            (speech_fe::P_L, 6, 28),
        ],
    },
    OccasionSpec {
        title: "GOOD LUCK",
        lines: [
            "BEST OF LUCK TO *",
            "STEP UP TO THE STAGE",
            "YOU HAVE DONE THE WORK",
            "TURN A GOLDEN PAGE",
        ],
        prefix_phones: &[
            (speech_fe::P_P, 4, 24),
            (speech_fe::P_EH, 6, 28),
            (speech_fe::P_S, 4, 32),
            (speech_fe::P_T, 4, 32),
        ],
        suffix_phones: &[
            (speech_fe::P_L, 4, 36),
            (speech_fe::P_AH, 8, 32),
            (speech_fe::P_K, 4, 28),
        ],
    },
    OccasionSpec {
        title: "HELLO",
        lines: [
            "BRIGHT HELLO TO *",
            "SENT ACROSS THE WIRE",
            "KEEP A STEADY HEART",
            "BY THE EVENING FIRE",
        ],
        prefix_phones: &[
            (speech_fe::P_HH, 4, 24),
            (speech_fe::P_EH, 6, 28),
            (speech_fe::P_L, 4, 32),
            (speech_fe::P_AO, 6, 36),
        ],
        suffix_phones: &[
            (speech_fe::P_W, 4, 32),
            (speech_fe::P_AA, 8, 28),
            (speech_fe::P_R, 6, 24),
        ],
    },
];

/// Compact 26-letter phonetic singing table `[phone_id, dur_ticks]` at cold bank `+$0700`.
fn letter_singing_lut() -> [[u8; 2]; 26] {
    use speech_fe::*;
    [
        [P_AE, 8], // A
        [P_P, 4],  // B
        [P_K, 4],  // C
        [P_T, 4],  // D
        [P_IY, 8], // E
        [P_F, 5],  // F
        [P_K, 4],  // G
        [P_HH, 5], // H
        [P_IH, 8], // I
        [P_SH, 5], // J
        [P_K, 4],  // K
        [P_L, 6],  // L
        [P_M, 6],  // M
        [P_N, 6],  // N
        [P_AO, 8], // O
        [P_P, 4],  // P
        [P_K, 4],  // Q
        [P_R, 6],  // R
        [P_S, 5],  // S
        [P_T, 4],  // T
        [P_UW, 8], // U
        [P_F, 5],  // V
        [P_W, 6],  // W
        [P_S, 5],  // X
        [P_Y, 6],  // Y
        [P_S, 5],  // Z
    ]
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
    let syms: [[u8; 8]; 5] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0],
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0],
        [0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0],
        [0x20, 0xa8, 0x70, 0xf8, 0x70, 0xa8, 0x20, 0],
        [0x00, 0x00, 0x00, 0x30, 0x30, 0x00, 0x00, 0],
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

fn assemble_telegram(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("telegram-build")?;
    let obj = temp.path().join("telegram.o");
    let linked = temp.path().join("telegram.sfc");
    let src = repo.join("examples/singing_telegram/telegram.s");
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
        ca_args.push("TELEGRAM_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Singing Telegram ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Singing Telegram ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Singing Telegram ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let (apu, _) = signal_voice::build_apu_bank(repo)?;
    let font = build_font_2bpp();
    let mut rom = assemble_telegram(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Singing Telegram ROM len {} != {expected}", rom.len()));
    }

    // $C1:0000: Option A formant voice bank (<= 4 KiB ARAM)
    let apu_off = 0x01_0000usize;
    rom[apu_off..apu_off + 2].copy_from_slice(&(apu.len() as u16).to_le_bytes());
    rom[apu_off + 2..apu_off + 2 + apu.len()].copy_from_slice(&apu);

    // $C2:0000: 2bpp telegraph font
    let font_off = 0x02_0000usize;
    rom[font_off..font_off + font.len()].copy_from_slice(&font);

    // Cold archive at $C3:0000 (HiROM 4M) or upper SlowROM $41:0000 (ExHiROM 6M)
    let cold_off = if exhirom { 0x41_0000usize } else { 0x03_0000usize };
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());
    for (oi, occ) in OCCASIONS.iter().enumerate() {
        let base = cold_off + 0x0010 + oi * 256;
        let tb = occ.title.as_bytes();
        rom[base..base + tb.len().min(15)].copy_from_slice(&tb[..tb.len().min(15)]);
        for (li, &line) in occ.lines.iter().enumerate() {
            let lb = line.as_bytes();
            let loff = base + 16 + li * 32;
            rom[loff..loff + lb.len().min(31)].copy_from_slice(&lb[..lb.len().min(31)]);
        }
        rom[base + 144] = occ.prefix_phones.len() as u8;
        rom[base + 145] = occ.suffix_phones.len() as u8;
        for (pi, &(pid, dur, f0)) in occ.prefix_phones.iter().enumerate() {
            rom[base + 146 + pi * 3..base + 146 + pi * 3 + 3].copy_from_slice(&[pid, dur, f0]);
        }
        for (pi, &(pid, dur, f0)) in occ.suffix_phones.iter().enumerate() {
            rom[base + 194 + pi * 3..base + 194 + pi * 3 + 3].copy_from_slice(&[pid, dur, f0]);
        }
    }
    let lut = letter_singing_lut();
    for (i, pair) in lut.iter().enumerate() {
        rom[cold_off + 0x0700 + i * 2..cold_off + 0x0700 + i * 2 + 2].copy_from_slice(pair);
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
        "built {} ({}, {}, 6 occasions, Option A formant singing)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn frame_peak(audio: &emu::AudioTrace, frame_1based: usize) -> u16 {
    if frame_1based == 0 || frame_1based > audio.ends.len() {
        return 0;
    }
    let lo = if frame_1based == 1 {
        0
    } else {
        audio.ends[frame_1based - 2]
    };
    let hi = audio.ends[frame_1based - 1];
    audio.samples[lo..hi]
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0)
}

fn check_telegram_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<(u16, u16), String> {
    // 1. Controller-only entry of "SAM" + Occasion 1 ("NEW HOME"):
    //    Starts at 'A' (0). 18 RIGHTs -> 'S' (18), A -> add 'S';
    //    8 RIGHTs -> 'A' (0), A -> add 'A';
    //    12 RIGHTs -> 'M' (12), A -> add 'M';
    //    UP -> occasion 1 ("NEW HOME"); START -> vamp, compose, save SRAM, and sing!
    //    Wait through singing, then press X to replay without retyping!
    let mut seq = Vec::new();
    seq.extend(std::iter::repeat_n(BTN_RIGHT, 18));
    seq.push(BTN_A); // 'S'
    seq.extend(std::iter::repeat_n(BTN_RIGHT, 8));
    seq.push(BTN_A); // 'A'
    seq.extend(std::iter::repeat_n(BTN_RIGHT, 12));
    seq.push(BTN_A); // 'M'
    seq.push(BTN_UP); // occasion 1 ("NEW HOME")
    seq.push(BTN_START); // vamp + compose + save + sing!

    let press_at = |f: u32| -> u16 {
        // Leave 20 frames for IPL boot; fire each key on 3-frame stride (20, 23, 26...)
        if f >= 20 && (f - 20).is_multiple_of(3) {
            let idx = ((f - 20) / 3) as usize;
            if idx < seq.len() {
                return seq[idx];
            }
        }
        // Frame 235: press X to replay exact telegram without retyping!
        if f == 235 {
            return BTN_X;
        }
        0
    };
    let (run1, audio1) = emu::drive_audio_views(core, rom, 290, press_at, &[])?;
    let w1 = run1.wram_prefix(0x0400)?;
    let canary = u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]);
    let cold = u16::from_le_bytes([w1[W_COLD_SIG], w1[W_COLD_SIG + 1]]);
    let verse_crc = u16::from_le_bytes([w1[W_VERSE_CRC], w1[W_VERSE_CRC + 1]]);
    let stream_len = u16::from_le_bytes([w1[W_STREAM_LEN], w1[W_STREAM_LEN + 1]]);
    let karaoke = u16::from_le_bytes([w1[W_KARAOKE_IX], w1[W_KARAOKE_IX + 1]]);
    let line0 = std::str::from_utf8(&w1[W_VERSE_BUF..W_VERSE_BUF + 20]).unwrap_or("");
    if canary != CANARY_VAL
        || w1[W_READY] != 1
        || w1[W_BOARD_KIND] != expect_board
        || cold != COLD_SIG
        || w1[W_NAME_LEN] != 3
        || &w1[W_NAME_BUF..W_NAME_BUF + 3] != b"SAM"
        || w1[W_OCCASION] != 1
        || w1[W_VAMP_DONE] != 1
        || w1[W_REPLAY_CNT] != 1
        || stream_len != 12
        || karaoke == 0
        || line0 != "WARM NEW HOME TO SAM"
    {
        return Err(format!(
            "Telegram {expect_board}M play failed: ready={} board={} cold=${cold:04x} name={:?} occ={} vamp={} rep={} slen={stream_len} kar={karaoke} line0={line0:?}",
            w1[W_READY],
            w1[W_BOARD_KIND],
            &w1[W_NAME_BUF..W_NAME_BUF + 3],
            w1[W_OCCASION],
            w1[W_VAMP_DONE],
            w1[W_REPLAY_CNT]
        ));
    }
    let peak = audio1
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    if !(1_500..32_500).contains(&peak) {
        return Err(format!("Telegram {expect_board}M audio peak {peak} out of range"));
    }

    // 2. Mid-song B-cancel drill: compose "SAM" + START, then press B mid-song -> dead silence!
    let start_f = 20 + (seq.len() as u32 - 1) * 3;
    let cancel_f = start_f + 16;
    let (run_can, audio_can) = emu::drive_audio_views(
        core,
        rom,
        cancel_f + 50,
        |f| {
            if f == cancel_f {
                return BTN_B;
            }
            if f >= 20 && (f - 20).is_multiple_of(3) {
                let idx = ((f - 20) / 3) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        },
        &[],
    )?;
    let wc_run = run_can.wram_prefix(0x0220)?;
    let pre_peak = (start_f as usize..cancel_f as usize)
        .map(|f| frame_peak(&audio_can, f))
        .max()
        .unwrap_or(0);
    let post_peak = (cancel_f as usize + 6..=cancel_f as usize + 45)
        .map(|f| frame_peak(&audio_can, f))
        .max()
        .unwrap_or(0);
    if wc_run[W_CANCELLED] != 1 || wc_run[W_MODE] != 3 || pre_peak < 1_000 || post_peak > 32 {
        return Err(format!(
            "Telegram {expect_board}M B-cancel failed: can={} mode={} pre={pre_peak} post={post_peak}",
            wc_run[W_CANCELLED], wc_run[W_MODE]
        ));
    }

    // 3. Battery SRAM save + cold-boot X replay without retyping -> exact verse CRC match!
    let mut sram = vec![0xffu8; SRAM_32K];
    let _ = emu::drive_battery(core, rom, start_f + 20, press_at, &mut sram)?;
    let mut sram_cold = sram.clone();
    let run2 = emu::drive_battery(
        core,
        rom,
        60,
        |f| if f == 24 { BTN_X } else { 0 },
        &mut sram_cold,
    )?;
    let w2 = run2.wram_prefix(0x0320)?;
    let crc2 = u16::from_le_bytes([w2[W_VERSE_CRC], w2[W_VERSE_CRC + 1]]);
    if w2[W_SRAM_OK] != 1
        || w2[W_SRAM_ERR] != 0
        || &w2[W_NAME_BUF..W_NAME_BUF + 3] != b"SAM"
        || w2[W_OCCASION] != 1
        || crc2 != verse_crc
        || w2[W_REPLAY_CNT] != 1
    {
        return Err(format!(
            "Telegram {expect_board}M cold-boot X replay failed: sram_ok={} err={} crc2=${crc2:04x} want ${verse_crc:04x}",
            w2[W_SRAM_OK], w2[W_SRAM_ERR]
        ));
    }

    // 4. Version-mismatch & corrupt SRAM fail-closed negative controls!
    let mut bad_ver = sram.clone();
    bad_ver[4] = 99;
    let r_bad = emu::drive_battery(core, rom, 24, |_| 0, &mut bad_ver)?;
    let wb = r_bad.wram_prefix(0x0220)?;
    if wb[W_SRAM_OK] != 0 || wb[W_SRAM_ERR] != 1 {
        return Err(format!(
            "Telegram {expect_board}M failed to reject version-99 SRAM: ok={} err={}",
            wb[W_SRAM_OK], wb[W_SRAM_ERR]
        ));
    }
    let mut bad_crc = sram;
    bad_crc[8] ^= 0x01;
    let r_crc = emu::drive_battery(core, rom, 24, |_| 0, &mut bad_crc)?;
    let wc = r_crc.wram_prefix(0x0220)?;
    if wc[W_SRAM_OK] != 0 || wc[W_SRAM_ERR] != 1 {
        return Err(format!(
            "Telegram {expect_board}M failed to reject 1-bit corrupt SRAM: ok={} err={}",
            wc[W_SRAM_OK], wc[W_SRAM_ERR]
        ));
    }

    Ok((verse_crc, peak))
}

/// Dual-core check `telegram-check --core <libretro.so>`: verifies Singing Telegram (#169)
/// on both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("telegram-check requires --core <libretro.so>")?;
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let (crc_4m, peak_4m) = check_telegram_board(&core, &rom_4m, 4)?;
    let (crc_6m, peak_6m) = check_telegram_board(&core, &rom_6m, 6)?;
    if crc_4m != crc_6m {
        return Err(format!(
            "Singing Telegram 4M (${crc_4m:04x}) vs 6M (${crc_6m:04x}) verse CRC diverged"
        ));
    }
    Ok(format!(
        "telegram-check 4M:{} 6M:{} OK (pad SAM + NEW HOME, vamp+sing+karaoke, verse CRC ${crc_4m:04x}, peak={peak_4m}/{peak_6m}, B-cancel silent, X cold-boot replay exact, bad-ver/CRC rejected)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telegram_cold_tables_and_occasions_are_well_formed() {
        assert_eq!(OCCASIONS.len(), 6);
        for occ in &OCCASIONS {
            assert!(occ.lines[0].contains('*'));
            assert!(!occ.prefix_phones.is_empty());
            assert!(!occ.suffix_phones.is_empty());
        }
        assert_eq!(letter_singing_lut().len(), 26);
    }
}
