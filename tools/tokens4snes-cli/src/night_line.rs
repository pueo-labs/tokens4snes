//! Night Line (#166): dialable midnight phone booth with SPC700 Option A Formant Voice + captions.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24) reusing the <= 4 KiB ARAM Option A formant-wave SPC700 engine
//! and compiling every spoken operator script through the #77 speech front end with a
//! build-time lexicon coverage audit.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles, signal_voice, speech_fe};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-NIGHT-LINE\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4e4c; // "NL"
const SRAM_32K: usize = 32 * 1024;
const MAX_CALL_PHONES: usize = 48;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_LEFT: u16 = 1 << 6;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

// WRAM status addresses in examples/night_line/nightline.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_MODE: usize = 0x0201;
const W_BOARD_KIND: usize = 0x0202;
const W_COLD_SIG: usize = 0x0204;
const W_DIAL_LEN: usize = 0x0207;
const W_CALLER_ID: usize = 0x0208;
const W_MUTED: usize = 0x0209;
const W_STREAM_LEN: usize = 0x020a;
const W_HUNG_UP: usize = 0x0210;
const W_REDIAL_CNT: usize = 0x0211;
const W_CALL_CNT: usize = 0x0212;
const W_SRAM_OK: usize = 0x0213;
const W_SRAM_ERR: usize = 0x0214;
const W_CALL_CRC: usize = 0x021a;
const W_SPOKEN_CNT: usize = 0x021c;
const W_DIAL_BUF: usize = 0x0240;
const W_CAP_BUF: usize = 0x0300;

struct CallerSpec {
    title: &'static str,
    caption: [&'static str; 2],
    spoken: &'static str,
    f0_bias: i16,
}

// 3 original Apache-2.0 phonebook lines:
//   0 = Operator fallback (unknown number)
//   1 = 100 Speaking Clock
//   2 = 204 Harbor Baker
// Phrased directly with words in the #77 lexicon so lexicon coverage audit is >= 80%.
const CALLERS: [CallerSpec; 3] = [
    CallerSpec {
        title: "OPERATOR - NO LINE",
        caption: ["NO LINE AT THAT NUMBER", "TRY 100 OR 204 SOON"],
        spoken: "NO VOICE ON THE LINE. TRY ONE OR TWO SOON.",
        f0_bias: 0,
    },
    CallerSpec {
        title: "100 SPEAKING CLOCK",
        caption: ["AT THE BELL THE TIME", "IS ONE NIGHT BY THE SEA"],
        spoken: "AT THE BELL THE TIME IS ONE NIGHT BY THE SEA.",
        f0_bias: 6,
    },
    CallerSpec {
        title: "204 HARBOR BAKER",
        caption: ["GOOD SOUP AT THE HARBOR", "LAMP LIT BY THE SHORE"],
        spoken: "GOOD SOUP AT THE HARBOR. LAMP LIT BY THE SHORE.",
        f0_bias: -4,
    },
];

pub(crate) struct LexiconAudit {
    pub lex_hits: usize,
    pub lts_hits: usize,
    pub total_phones: usize,
}

type CompiledCallers = (Vec<Vec<[u8; 3]>>, LexiconAudit);

fn compile_callers_with_audit() -> Result<CompiledCallers, String> {
    let fe = speech_fe::SpeechFrontEnd::train()?;
    let mut lex_hits = 0usize;
    let mut lts_hits = 0usize;
    let mut total_phones = 0usize;
    let mut streams = Vec::with_capacity(CALLERS.len());

    for caller in &CALLERS {
        let utt = fe.synthesize_utterance(caller.spoken);
        if utt.events.is_empty() {
            return Err(format!("caller {} synthesized empty phone stream", caller.title));
        }
        lex_hits += usize::from(utt.lex_hits);
        lts_hits += usize::from(utt.lts_hits);
        let mut phones = Vec::new();
        for ev in utt.events.iter().take(MAX_CALL_PHONES) {
            let pid = ev.phone & 0x1f;
            if pid > 23 {
                return Err(format!("caller {} emitted invalid phone_id {pid}", caller.title));
            }
            let dur = ev.dur_ticks.clamp(3, 12);
            // Map S-DSP pitch ($0200..$0600) cleanly into Option A f0_idx 16..52 + caller voice bias.
            let base_f0 = if ev.f0_pitch == 0 {
                28
            } else {
                ((ev.f0_pitch as i32 - 512) / 16 + 24).clamp(12, 52)
            };
            let f0 = (base_f0 + i32::from(caller.f0_bias)).clamp(8, 58) as u8;
            phones.push([pid, dur, f0]);
        }
        total_phones += phones.len();
        streams.push(phones);
    }

    let words = lex_hits + lts_hits;
    if words == 0 || lex_hits * 100 < words * 75 {
        return Err(format!(
            "Night Line #77 lexicon coverage too low: {lex_hits}/{words} (< 75%)"
        ));
    }
    Ok((
        streams,
        LexiconAudit {
            lex_hits,
            lts_hits,
            total_phones,
        },
    ))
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

fn assemble_nightline(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("nightline-build")?;
    let obj = temp.path().join("nightline.o");
    let linked = temp.path().join("nightline.sfc");
    let src = repo.join("examples/night_line/nightline.s");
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
        ca_args.push("NIGHTLINE_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Night Line ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Night Line ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Night Line ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<(Vec<u8>, LexiconAudit), String> {
    let (streams, audit) = compile_callers_with_audit()?;
    let (apu, _) = signal_voice::build_apu_bank(repo)?;
    let font = build_font_2bpp();
    let mut rom = assemble_nightline(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Night Line ROM len {} != {expected}", rom.len()));
    }

    // $C1:0000: Option A formant voice bank (<= 4 KiB ARAM)
    let apu_off = 0x01_0000usize;
    rom[apu_off..apu_off + 2].copy_from_slice(&(apu.len() as u16).to_le_bytes());
    rom[apu_off + 2..apu_off + 2 + apu.len()].copy_from_slice(&apu);

    // $C2:0000: 2bpp phone-booth font
    let font_off = 0x02_0000usize;
    rom[font_off..font_off + font.len()].copy_from_slice(&font);

    // Cold phonebook archive at $C3:0000 (HiROM 4M) or upper SlowROM $41:0000 (ExHiROM 6M)
    let cold_off = if exhirom { 0x41_0000usize } else { 0x03_0000usize };
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());
    for (ci, (caller, phones)) in CALLERS.iter().zip(streams.iter()).enumerate() {
        let base = cold_off + 0x0010 + ci * 256;
        let tb = caller.title.as_bytes();
        rom[base..base + tb.len().min(31)].copy_from_slice(&tb[..tb.len().min(31)]);
        for (li, &line) in caller.caption.iter().enumerate() {
            let lb = line.as_bytes();
            let loff = base + 32 + li * 32;
            rom[loff..loff + lb.len().min(31)].copy_from_slice(&lb[..lb.len().min(31)]);
        }
        rom[base + 96] = phones.len() as u8;
        for (pi, p) in phones.iter().enumerate() {
            rom[base + 97 + pi * 3..base + 97 + pi * 3 + 3].copy_from_slice(p);
        }
    }

    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    profile.verify(&rom)?;
    Ok((rom, audit))
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let exhirom = args.iter().any(|a| a == "--exhirom");
    let force = args.iter().any(|a| a == "--force");
    let (rom, audit) = build_rom(repo, exhirom)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} ({}, {}, 2 dialable lines + operator, #77 lex={}/{} phones={})",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12],
        audit.lex_hits,
        audit.lex_hits + audit.lts_hits,
        audit.total_phones,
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

fn check_nightline_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<(u16, u16, u16), String> {
    // 1. Dial 100 (Speaking Clock): digit starts at 0 -> RIGHT (1), A, LEFT (0), A, A, START.
    let seq_100 = [BTN_RIGHT, BTN_A, BTN_LEFT, BTN_A, BTN_A, BTN_START];
    let (run1, audio1) = emu::drive_audio_views(
        core,
        rom,
        260,
        |f| {
            if f >= 20 && (f - 20).is_multiple_of(3) {
                let idx = ((f - 20) / 3) as usize;
                if idx < seq_100.len() {
                    return seq_100[idx];
                }
            }
            0
        },
        &[],
    )?;
    let w1 = run1.wram_prefix(0x0360)?;
    let canary = u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]);
    let cold = u16::from_le_bytes([w1[W_COLD_SIG], w1[W_COLD_SIG + 1]]);
    let crc_100 = u16::from_le_bytes([w1[W_CALL_CRC], w1[W_CALL_CRC + 1]]);
    let slen1 = u16::from_le_bytes([w1[W_STREAM_LEN], w1[W_STREAM_LEN + 1]]);
    let spoken1 = u16::from_le_bytes([w1[W_SPOKEN_CNT], w1[W_SPOKEN_CNT + 1]]);
    let cap0 = std::str::from_utf8(&w1[W_CAP_BUF..W_CAP_BUF + 20]).unwrap_or("");
    let peak1 = audio1
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    if canary != CANARY_VAL
        || w1[W_READY] != 1
        || w1[W_BOARD_KIND] != expect_board
        || cold != COLD_SIG
        || w1[W_CALLER_ID] != 1
        || w1[W_MODE] != 2
        || &w1[W_DIAL_BUF..W_DIAL_BUF + 3] != b"100"
        || slen1 == 0
        || spoken1 != slen1
        || cap0 != "AT THE BELL THE TIME"
        || !(1_500..32_500).contains(&peak1)
    {
        return Err(format!(
            "Night Line {expect_board}M 100 failed: ready={} board={} cold=${cold:04x} caller={} mode={} dial={:?} slen={slen1} spoken={spoken1} cap0={cap0:?} peak={peak1}",
            w1[W_READY],
            w1[W_BOARD_KIND],
            w1[W_CALLER_ID],
            w1[W_MODE],
            &w1[W_DIAL_BUF..W_DIAL_BUF + 3],
        ));
    }

    // 2. Dial 204 (Harbor Baker) + mid-call B hang-up -> immediate dead silence!
    //    Starts at 0 -> 2*RIGHT (2), A, 2*LEFT (0), A, 4*RIGHT (4), A, START.
    let seq_204 = [
        BTN_RIGHT, BTN_RIGHT, BTN_A, BTN_LEFT, BTN_LEFT, BTN_A, BTN_RIGHT, BTN_RIGHT, BTN_RIGHT,
        BTN_RIGHT, BTN_A, BTN_START,
    ];
    let start_f = 20 + (seq_204.len() as u32 - 1) * 3;
    let hang_f = start_f + 16;
    let (run_h, audio_h) = emu::drive_audio_views(
        core,
        rom,
        hang_f + 50,
        |f| {
            if f == hang_f {
                return BTN_B;
            }
            if f >= 20 && (f - 20).is_multiple_of(3) {
                let idx = ((f - 20) / 3) as usize;
                if idx < seq_204.len() {
                    return seq_204[idx];
                }
            }
            0
        },
        &[],
    )?;
    let wh = run_h.wram_prefix(0x0360)?;
    let crc_204 = u16::from_le_bytes([wh[W_CALL_CRC], wh[W_CALL_CRC + 1]]);
    let pre_peak = (start_f as usize..hang_f as usize)
        .map(|f| frame_peak(&audio_h, f))
        .max()
        .unwrap_or(0);
    let post_peak = (hang_f as usize + 6..=hang_f as usize + 45)
        .map(|f| frame_peak(&audio_h, f))
        .max()
        .unwrap_or(0);
    if wh[W_CALLER_ID] != 2
        || wh[W_HUNG_UP] != 1
        || wh[W_MODE] != 3
        || pre_peak < 1_000
        || post_peak > 32
    {
        return Err(format!(
            "Night Line {expect_board}M 204 B-hangup failed: caller={} hung={} mode={} pre={pre_peak} post={post_peak}",
            wh[W_CALLER_ID], wh[W_HUNG_UP], wh[W_MODE]
        ));
    }

    // 3. Battery SRAM save on 204 + cold-boot X redial without re-dialing + SELECT mute toggle!
    let mut sram = vec![0xffu8; SRAM_32K];
    let _ = emu::drive_battery(
        core,
        rom,
        start_f + 15,
        |f| {
            if f >= 20 && (f - 20).is_multiple_of(3) {
                let idx = ((f - 20) / 3) as usize;
                if idx < seq_204.len() {
                    return seq_204[idx];
                }
            }
            0
        },
        &mut sram,
    )?;
    let mut sram_cold = sram.clone();
    let run_cold = emu::drive_battery(
        core,
        rom,
        60,
        |f| match f {
            24 => BTN_X,      // redial 204 from SRAM!
            36 => BTN_SELECT, // captions-only mute toggle
            _ => 0,
        },
        &mut sram_cold,
    )?;
    let wc = run_cold.wram_prefix(0x0360)?;
    let crc_cold = u16::from_le_bytes([wc[W_CALL_CRC], wc[W_CALL_CRC + 1]]);
    if wc[W_SRAM_OK] != 1
        || wc[W_SRAM_ERR] != 0
        || wc[W_CALLER_ID] != 2
        || wc[W_DIAL_LEN] != 3
        || &wc[W_DIAL_BUF..W_DIAL_BUF + 3] != b"204"
        || wc[W_REDIAL_CNT] != 1
        || wc[W_CALL_CNT] < 2
        || wc[W_MUTED] != 1
        || crc_cold != crc_204
    {
        return Err(format!(
            "Night Line {expect_board}M cold-boot X redial failed: ok={} err={} caller={} redial={} muted={} crc=${crc_cold:04x} want ${crc_204:04x}",
            wc[W_SRAM_OK], wc[W_SRAM_ERR], wc[W_CALLER_ID], wc[W_REDIAL_CNT], wc[W_MUTED]
        ));
    }

    // 4. Unknown number (999) falls back cleanly to Operator (caller 0) after Y clear.
    fn dial_999(f: u32) -> u16 {
        const SEQ_999: [u16; 6] = [BTN_Y, BTN_LEFT, BTN_A, BTN_A, BTN_A, BTN_START];
        if f >= 20 && (f - 20).is_multiple_of(3) {
            let idx = ((f - 20) / 3) as usize;
            if idx < SEQ_999.len() {
                return SEQ_999[idx];
            }
        }
        0
    }
    let run_op = emu::drive(core, rom, None, 55, false, Some(dial_999))?;
    let wop = run_op.wram_prefix(0x0220)?;
    if wop[W_CALLER_ID] != 0 {
        return Err(format!(
            "Night Line {expect_board}M unknown 999 did not route to Operator: caller={}",
            wop[W_CALLER_ID]
        ));
    }

    // 5. Negative controls: version-99 SRAM and 1-bit corrupt CRC SRAM rejected fail-closed!
    let mut bad_ver = sram.clone();
    bad_ver[4] = 99;
    let r_bad = emu::drive_battery(core, rom, 24, |_| 0, &mut bad_ver)?;
    let wb = r_bad.wram_prefix(0x0220)?;
    if wb[W_SRAM_OK] != 0 || wb[W_SRAM_ERR] != 1 {
        return Err(format!(
            "Night Line {expect_board}M failed to reject bad-version SRAM: ok={} err={}",
            wb[W_SRAM_OK], wb[W_SRAM_ERR]
        ));
    }
    let mut bad_crc = sram;
    bad_crc[8] ^= 0x01;
    let r_crc = emu::drive_battery(core, rom, 24, |_| 0, &mut bad_crc)?;
    let wbc = r_crc.wram_prefix(0x0220)?;
    if wbc[W_SRAM_OK] != 0 || wbc[W_SRAM_ERR] != 1 {
        return Err(format!(
            "Night Line {expect_board}M failed to reject 1-bit corrupt SRAM: ok={} err={}",
            wbc[W_SRAM_OK], wbc[W_SRAM_ERR]
        ));
    }

    Ok((crc_100, crc_204, peak1))
}

/// Dual-core check `nightline-check --core <libretro.so>`: verifies Night Line (#166)
/// on both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("nightline-check requires --core <libretro.so>")?;
    let (rom_4m, audit) = build_rom(repo, false)?;
    let (rom_6m, _) = build_rom(repo, true)?;
    let (c100_4, c204_4, pk4) = check_nightline_board(&core, &rom_4m, 4)?;
    let (c100_6, c204_6, pk6) = check_nightline_board(&core, &rom_6m, 6)?;
    if c100_4 != c100_6 || c204_4 != c204_6 {
        return Err(format!(
            "Night Line 4M (${c100_4:04x}/${c204_4:04x}) vs 6M (${c100_6:04x}/${c204_6:04x}) diverged"
        ));
    }
    Ok(format!(
        "nightline-check 4M:{} 6M:{} OK (100=${c100_4:04x} 204=${c204_4:04x}, #77 lex={}/{}, peak={pk4}/{pk6}, B-hangup silent, X cold redial + SELECT mute exact, 999 operator + bad SRAM rejected)",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12],
        audit.lex_hits,
        audit.lex_hits + audit.lts_hits,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_line_lexicon_audit_and_callers_pass() {
        let (streams, audit) = compile_callers_with_audit().unwrap();
        assert_eq!(streams.len(), 3);
        assert!(audit.lex_hits * 100 >= (audit.lex_hits + audit.lts_hits) * 75);
        assert!(audit.total_phones >= 30);
    }
}
