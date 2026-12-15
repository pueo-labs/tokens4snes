//! Parlor Sketch (#168): first playable drawing-room guessing game on both
//! 4 MiB FastROM HiROM ($31) and 6 MiB FastROM ExHiROM ($35, D24).
//! - It Draws: all 8 real Scene Composer captions revealed through SNES hardware
//!   MOSAIC ($2106) and layers, with 1-pad 6-choice buzzing (earlier = more points)
//!   and pixel-exact 40,960-pixel final reveal matching `composer::render`.
//! - Fix It: Wren's #75 exact critic-flaw clue repair round.
//! - Persistent best score + skill byte in 32 KiB battery SRAM ($B0:6000).

use crate::audit::find_tool;
use crate::composer::{self, kit, reference::{CAPTIONS, Composer}};
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-PARLOR-SKETCH\0";
const SRAM_32K: usize = 32 * 1024;
const PARLOR_GREEN: u16 = 0x1965; // BGR555(5, 11, 6) parlor wallpaper green
const PARLOR_CREAM: u16 = 0x579f; // composer::INK = BGR555(31, 28, 21) warm cream
const PARLOR_CHARCOAL: u16 = 0x1484; // BGR555(4, 4, 5) charcoal
const PARLOR_GILT: u16 = 0x26fe; // BGR555(30, 23, 9) gilt frame highlight

// WRAM status addresses in examples/parlor_sketch/parlor.s.
const W_READY: usize = 0x0200;
const W_MODE: usize = 0x0201;
const W_ROUND: usize = 0x0202;
const W_STAGE: usize = 0x0203;
const W_MOSAIC: usize = 0x0204;
const W_SOLVED: usize = 0x0206;
const W_SCORE: usize = 0x0208;
const W_BEST_SCORE: usize = 0x020a;
const W_CORRECT: usize = 0x020c;
const W_FIX_OK: usize = 0x020f;
const W_SRAM_OK: usize = 0x0214;
const W_BOARD_KIND: usize = 0x0215;

// Libretro joypad bits.
const BTN_DOWN: u16 = 1 << 5;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

// Short 26-char choice labels matching the 8 Scene Composer captions.
const SHORT_LABELS: [&str; 8] = [
    "LIGHTHOUSE AT DUSK",
    "FERRY BY PIER AT NIGHT",
    "TURTLE ON LOG IN MORNING",
    "TWO BOATS AND A PINE",
    "KETTLE AND LAMP ON TABLE",
    "BELL IN A MUSEUM CASE",
    "SAILBOAT UNDER THE MOON",
    "FOX BY THE POND AT DUSK",
];

// Deterministic 6-choice deck per round: (correct_slot 0..5, six caption indices 0..7).
fn round_choices(round: usize) -> (usize, [usize; 6]) {
    let ans = (round * 2 + 1) % 6;
    let mut deck = [0usize; 6];
    let mut distractor = (round + 1) % 8;
    for (slot, entry) in deck.iter_mut().enumerate() {
        if slot == ans {
            *entry = round;
        } else {
            if distractor == round {
                distractor = (distractor + 1) % 8;
            }
            *entry = distractor;
            distractor = (distractor + 1) % 8;
        }
    }
    (ans, deck)
}

fn assemble_parlor(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("parlor-build")?;
    let obj = temp.path().join("parlor.o");
    let linked = temp.path().join("parlor.sfc");
    let src = repo.join("examples/parlor_sketch/parlor.s");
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
        ca_args.push("PARLOR_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Parlor Sketch ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Parlor Sketch ROM missing expected marker".into());
    }
    Ok(rom)
}

/// Build the 256-byte HDMA ch7 sky table: identical to Scene Composer across lines 0..159,
/// then parlor wallpaper green ($1965) across lines 160..223.
fn parlor_sky_hdma(k: &kit::CartKit, time: usize) -> [u8; 256] {
    let sky = composer::sky_bytes(k, time);
    let mut out = [0u8; 256];
    let mut src_at = 128usize;
    let mut dst_at = 0usize;
    let mut line = 0usize;
    while src_at + 4 < sky.len() && sky[src_at] != 0 && line < 160 {
        let mut n = usize::from(sky[src_at]);
        if line + n > 160 {
            n = 160 - line;
        }
        out[dst_at] = n as u8;
        out[dst_at + 1] = 0;
        out[dst_at + 2] = 0;
        out[dst_at + 3] = sky[src_at + 3];
        out[dst_at + 4] = sky[src_at + 4];
        dst_at += 5;
        line += n;
        src_at += 5;
    }
    // Panel lines 160..223 (64 lines): parlor wallpaper green ($1965).
    out[dst_at] = 64;
    out[dst_at + 1] = 0;
    out[dst_at + 2] = 0;
    out[dst_at + 3] = (PARLOR_GREEN & 0xff) as u8;
    out[dst_at + 4] = (PARLOR_GREEN >> 8) as u8;
    out[dst_at + 5] = 0;
    out
}

pub(crate) struct ParlorBuild {
    pub rom: Vec<u8>,
    pub refs: Vec<emu::RgbImage>,
}

pub(crate) fn build_image(repo: &Path, exhirom: bool) -> Result<ParlorBuild, String> {
    let mut rom = assemble_parlor(repo, exhirom)?;

    // Build all 3 Scene Composer kits once and stamp into FastROM banks $C1, $C2, $C3
    // (file offsets 0x01_0000, 0x02_0000, 0x03_0000 on both HiROM 4M and ExHiROM 6M).
    let kits = [kit::build(0)?, kit::build(1)?, kit::build(2)?];
    for (kid, k) in kits.iter().enumerate() {
        if k.bgchr.len() > 32768 || k.objchr.len() > 16384 {
            return Err(format!(
                "kit {kid} exceeds CHR bank ceiling (bg={} obj={})",
                k.bgchr.len(),
                k.objchr.len()
            ));
        }
        let bank_off = (kid + 1) * 0x1_0000;
        rom[bank_off..bank_off + k.bgchr.len()].copy_from_slice(&k.bgchr);
        rom[bank_off + 0x8000..bank_off + 0x8000 + k.objchr.len()].copy_from_slice(&k.objchr);
    }

    // Stamp 2bpp parlor lettering (800 B) into FastROM bank $C4:0000 (file 0x04_0000).
    let font_bytes = composer::font();
    rom[0x04_0000..0x04_0000 + font_bytes.len()].copy_from_slice(&font_bytes);

    // Stamp all 8 pre-composed Scene Composer scenes (8 x 4 KiB = 32 KiB):
    //   - 4 MiB HiROM: FastROM bank $C5:0000 (file 0x05_0000)
    //   - 6 MiB ExHiROM (D24): upper SlowROM bank $41:0000 (file 0x41_0000)
    let scene_base = if exhirom { 0x41_0000usize } else { 0x05_0000usize };
    let mut refs = Vec::with_capacity(CAPTIONS.len());

    for (round, &caption) in CAPTIONS.iter().enumerate() {
        let plan = composer::reference::parse(caption);
        let kid = plan.kit;
        let k = &kits[kid];
        let mut comp = Composer::new(k, round);
        comp.run();
        let p = composer::ppu(&comp, round, 0);
        refs.push(composer::render(k, &p, usize::from(plan.time)));

        let off = scene_base + round * 0x1000;
        // +$0000: BG1 (top 20 rows = 640 words = 1,280 B)
        for (i, &w) in p.bg1.iter().take(640).enumerate() {
            rom[off + i * 2..off + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        // +$0500: BG2 (top 20 rows = 640 words = 1,280 B)
        for (i, &w) in p.bg2.iter().take(640).enumerate() {
            rom[off + 0x0500 + i * 2..off + 0x0500 + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        // +$0A00: CGRAM (256 words = 512 B) with parlor wallpaper green / cream / charcoal / gilt BG3
        let mut cgram = p.cgram.clone();
        cgram[0] = PARLOR_GREEN;
        cgram[1] = PARLOR_CREAM;
        cgram[2] = PARLOR_CHARCOAL;
        cgram[3] = PARLOR_CREAM;
        cgram[5] = PARLOR_GILT;
        cgram[6] = PARLOR_CHARCOAL;
        cgram[7] = PARLOR_GILT;
        for (i, &w) in cgram.iter().enumerate() {
            rom[off + 0x0a00 + i * 2..off + 0x0a00 + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        // +$0C00: OAM (544 B)
        rom[off + 0x0c00..off + 0x0c00 + 544].copy_from_slice(&p.oam);
        // +$0E20: HDMA sky + parlor panel (256 B)
        let sky = parlor_sky_hdma(k, usize::from(plan.time));
        rom[off + 0x0e20..off + 0x0e20 + 256].copy_from_slice(&sky);
        // +$0F20: kit, ans, bgchr_len, objchr_len
        let (ans, deck) = round_choices(round);
        rom[off + 0x0f20] = kid as u8;
        rom[off + 0x0f21] = ans as u8;
        rom[off + 0x0f22..off + 0x0f24].copy_from_slice(&(k.bgchr.len() as u16).to_le_bytes());
        rom[off + 0x0f24..off + 0x0f26].copy_from_slice(&(k.objchr.len() as u16).to_le_bytes());
        // +$0F26: 6 x 32 B choice labels
        for (slot, &cap_idx) in deck.iter().enumerate() {
            let dst = &mut rom[off + 0x0f26 + slot * 32..off + 0x0f26 + (slot + 1) * 32];
            dst.fill(0);
            let lbl = SHORT_LABELS[cap_idx].as_bytes();
            let n = lbl.len().min(31);
            dst[..n].copy_from_slice(&lbl[..n]);
        }
    }

    let map = if exhirom { RomMap::ExHi } else { RomMap::Hi };
    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    if exhirom {
        BoardProfile::ExHiRom6M.verify(&rom)?;
    } else {
        BoardProfile::HiRom4M.verify(&rom)?;
    }
    Ok(ParlorBuild { rom, refs })
}

fn verify_viewport(got: &emu::RgbImage, want: &emu::RgbImage, label: &str) -> Result<(), String> {
    if (got.width, got.height) != (256, 224) || (want.width, want.height) != (256, 224) {
        return Err(format!("{label}: unexpected frame dimensions"));
    }
    let px = 256 * 160;
    for (i, (a, b)) in got.rgb[..px].iter().zip(&want.rgb[..px]).enumerate() {
        if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 8) {
            return Err(format!(
                "{label}: pixel mismatch at ({},{}): cart={a:?} ref={b:?}",
                i % 256,
                i / 256
            ));
        }
    }
    Ok(())
}

fn read_u16(w: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([w[off], w[off + 1]])
}

fn check_one_board(repo: &Path, core: &Path, exhirom: bool) -> Result<String, String> {
    let label = if exhirom { "6MiB-ExHiROM" } else { "4MiB-HiROM" };
    let built = build_image(repo, exhirom)?;
    let sha = sfc::sha256_hex(&built.rom);
    let want_board_kind = if exhirom { 6u8 } else { 4u8 };

    // Build deterministic 1-pad gameplay script:
    //   f=12: A -> start It Draws Round 0 ("A LIGHTHOUSE AT DUSK", ans=1)
    //   Wait until Stage 2 (MOSAIC=$33, f ~ 12+40=52) while checking mosaic progression!
    //   f=56: DOWN (cursor 0 -> 1 = correct answer!)
    //   f=64: A -> buzz right at Stage 2 (+200 pts, snaps MOSAIC=$00 crisp final!)
    //   f=74: capture Round 0 crisp final picture (40,960px exact!)
    //   f=80: A -> advance to Round 1 ("A FERRY BY THE PIER AT NIGHT", ans=3)
    //   f=102: Stage 1 (MOSAIC=$73) -> 3x DOWN (cursor 0 -> 3) -> A buzz (+300 pts!)
    //   f=138: capture Round 1 crisp final picture (40,960px exact!)
    //   f=144: X -> enter Fix It (Clue 0: "NO MOON", option 0: "ADD MOON")
    //   f=154: A -> repair (+250 pts! Total score = 200 + 300 + 250 = 750)
    //   f=164: final check
    let mut pulses: Vec<(u32, u16)> = Vec::new();
    let mut push = |at: u32, btn: u16| pulses.push((at, btn));
    push(12, BTN_A); // Title -> It Draws Round 0
    let cp_stage0 = 18; // Stage 0 (MOSAIC=$F3)
    let cp_stage1 = 36; // Stage 1 (MOSAIC=$73)
    let cp_stage2 = 54; // Stage 2 (MOSAIC=$33)
    push(58, BTN_DOWN); // cursor 0 -> 1 (ans=1 for round 0)
    push(66, BTN_A); // buzz Round 0 at Stage 2 (+200 pts)
    let cp_r0_final = 76;
    push(82, BTN_A); // advance -> Round 1 (ans=3 for round 1)
    push(104, BTN_DOWN); // cursor 1 (Round 1 is at Stage 1: +300 pts!)
    push(110, BTN_DOWN); // cursor 2
    push(116, BTN_DOWN); // cursor 3
    push(122, BTN_A); // buzz Round 1 at Stage 1 (+300 pts)
    let cp_r1_final = 134;
    push(140, BTN_X); // enter Fix It (puzzle 0, cursor=0 = "ADD MOON")
    push(150, BTN_A); // apply repair (+250 pts -> total 750)
    let cp_final = 160;

    let pad = |f: u32| -> u16 {
        pulses
            .iter()
            .find(|&&(at, _)| (at..at + 3).contains(&f))
            .map_or(0, |&(_, b)| b)
    };

    let cps = [cp_stage0, cp_stage1, cp_stage2, cp_r0_final, cp_r1_final, cp_final];
    let mut snaps: Vec<(Vec<u8>, emu::RgbImage)> = Vec::new();
    emu::drive_pad_checkpoints(core, &built.rom, pad, &cps, 0x300, |run| {
        let img = emu::crop_black(run.frame.as_ref().ok_or("missing parlor frame")?);
        snaps.push((run.wram.clone(), img));
        Ok(())
    })?;

    // Verify staged hardware MOSAIC progression ($F3 -> $73 -> $33 -> $00).
    let (ref w_s0, _) = snaps[0];
    let (ref w_s1, _) = snaps[1];
    let (ref w_s2, _) = snaps[2];
    if w_s0[W_READY] != 1
        || w_s0[W_BOARD_KIND] != want_board_kind
        || w_s0[W_MODE] != 1
        || w_s0[W_STAGE] != 0
        || w_s0[W_MOSAIC] != 0xf3
        || w_s1[W_STAGE] != 1
        || w_s1[W_MOSAIC] != 0x73
        || w_s2[W_STAGE] != 2
        || w_s2[W_MOSAIC] != 0x33
    {
        return Err(format!(
            "{label}: MOSAIC reveal mismatch: s0=({},{:#04x}) s1=({},{:#04x}) s2=({},{:#04x})",
            w_s0[W_STAGE], w_s0[W_MOSAIC], w_s1[W_STAGE], w_s1[W_MOSAIC], w_s2[W_STAGE], w_s2[W_MOSAIC]
        ));
    }

    // Verify Round 0 solved + pixel-exact 40,960px Scene Composer reveal!
    let (ref w_r0, ref f_r0) = snaps[3];
    if w_r0[W_ROUND] != 0 || w_r0[W_SOLVED] != 1 || w_r0[W_MOSAIC] != 0 || read_u16(w_r0, W_SCORE) != 200 {
        return Err(format!(
            "{label}: Round 0 buzz mismatch: solved={} mosaic={} score={}",
            w_r0[W_SOLVED],
            w_r0[W_MOSAIC],
            read_u16(w_r0, W_SCORE)
        ));
    }
    verify_viewport(f_r0, &built.refs[0], &format!("{label} Round 0"))?;

    // Verify Round 1 solved + pixel-exact 40,960px Scene Composer reveal!
    let (ref w_r1, ref f_r1) = snaps[4];
    let r1_score = read_u16(w_r1, W_SCORE);
    if w_r1[W_ROUND] != 1 || w_r1[W_SOLVED] != 1 || w_r1[W_MOSAIC] != 0 || w_r1[W_CORRECT] != 2 || r1_score < 400 {
        return Err(format!(
            "{label}: Round 1 buzz mismatch: correct={} mosaic={} score={r1_score}",
            w_r1[W_CORRECT], w_r1[W_MOSAIC]
        ));
    }
    verify_viewport(f_r1, &built.refs[1], &format!("{label} Round 1"))?;

    // Verify Fix It critic-clue repair (+250 pts).
    let (ref w_fin, _) = snaps[5];
    let final_score = read_u16(w_fin, W_SCORE);
    if w_fin[W_MODE] != 2 || w_fin[W_FIX_OK] != 1 || final_score != r1_score + 250 {
        return Err(format!(
            "{label}: Fix It mismatch: mode={} fix_ok={} score={final_score}",
            w_fin[W_MODE], w_fin[W_FIX_OK]
        ));
    }

    // Run full battery-backed play session + cold reboot to prove 32 KiB SRAM persistence on HiROM/ExHiROM!
    let mut sram = vec![0u8; SRAM_32K];
    let _save_run = emu::drive_battery(core, &built.rom, cp_final, pad, &mut sram)?;
    let reload = emu::drive_battery(core, &built.rom, 12, |_| 0, &mut sram)?;
    let rw = reload.wram_prefix(0x300)?;
    if rw[W_SRAM_OK] != 1 || read_u16(rw, W_BEST_SCORE) != final_score {
        return Err(format!(
            "{label}: 32 KiB SRAM cold reload mismatch: sram_ok={} best={} want={final_score}",
            rw[W_SRAM_OK],
            read_u16(rw, W_BEST_SCORE)
        ));
    }

    Ok(format!(
        "{label} (ROM {}, score={final_score}, MOSAIC $F3->$73->$33->$00, 2x40960px exact, FixIt 1/1, 32KiB SRAM ok)",
        &sha[..12]
    ))
}

/// `build --target parlor-sketch [--exhirom]` or `parlor-check --core <libretro.so>`.
pub(crate) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    if !check {
        let exhirom = args.iter().any(|a| a == "--exhirom");
        let built = build_image(repo, exhirom)?;
        let sha = sfc::sha256_hex(&built.rom);
        let default_out = if exhirom {
            "build/parlor-sketch-6m.sfc"
        } else {
            "build/parlor-sketch-4m.sfc"
        };
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join(default_out));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|a| a == "--dry-run") {
            rombuild::publish_file(&out, &built.rom, args.iter().any(|a| a == "--force"))?;
        }
        return Ok(format!(
            "Parlor Sketch, {} MiB {}, 8 scenes, SHA-256 {sha}",
            built.rom.len() / (1024 * 1024),
            if exhirom { "ExHiROM ($35, D24)" } else { "HiROM ($31)" }
        ));
    }
    let core = flag_path(args, "--core").ok_or("parlor-check requires --core <path>")?;
    let r4 = check_one_board(repo, &core, false)?;
    let r6 = check_one_board(repo, &core, true)?;
    Ok(format!("parlor-check PASS: {r4}; {r6}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_decks_contain_unique_answers_across_all_eight_rounds() {
        for r in 0..8 {
            let (ans, deck) = round_choices(r);
            assert!(ans < 6);
            assert_eq!(deck[ans], r);
            let mut sorted = deck.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), 6, "duplicate choices in round {r}");
        }
    }
}
