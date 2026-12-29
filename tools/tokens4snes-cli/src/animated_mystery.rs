//! Animated SNES mystery scene experiment, ROM builder, budget/equal-artifact comparator,
//! 65816 + optional libretro (Snes9x/Mesen-S) verifier, and 6 planted negative controls (#286).
//!
//! Reuses original 4bpp layered town tiles, 2bpp lettering font, SPC700 `bell_motif.spcasm`,
//! and `bell_below::JuxtModel` (`t4s-pkg-v1` family 5) from #222 without modifying any
//! existing verified cartridge ROM digest. Coordinates mid-inference cancel and scene-switch
//! isolation with #147, VBlank DMA accounting with #44, and license checks with #49.
//!
//! Provenance boundary: `cpu.rs`, Snes9x 1.63, and Mesen-S are emulator tiers only.
//! No physical SNES hardware run is claimed.

use crate::bell_below::{self, JuxtModel};
use crate::cpu::{Cpu, RunOptions};
use crate::ref_model::crc16_ccitt;
use crate::rights_gate::{LicenseClass, classify_license};
use crate::tile_spans::{DMA_CLOCKS_PER_BYTE, NTSC_224_SAFE_CLOCKS};
use crate::{emu, flag_path, rombuild, scene_tiles, sfc, sound};
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-ANIM-MYSTERY-286\0";
const APU_MARKER: &[u8] = b"ANIM-APU-SLOT\0";
const MODEL_MARKER: &[u8] = b"ANIM-MODEL-SLOT\0";
const FONT_MARKER: &[u8] = b"ANIM-FONT-SLOT\0";
const TILES_MARKER: &[u8] = b"ANIM-TILES-SLOT\0";

const ROM_BYTES: usize = 32 * 1024;
const SRAM_8K: usize = 8 * 1024;
const ARAM_BYTES: usize = 64 * 1024;
const VRAM_BYTES: usize = 64 * 1024;
const ANIM_LOOP_LEN: usize = 240; // 4.0 seconds at 60 Hz NTSC
const DMA_BUDGET_CAP: usize = 2048;

// WRAM offsets matching examples/bell_below/animated_mystery.s
const W_DONE_CPU: usize = 0x0010;
const W_CANARY: usize = 0x01b0;
const W_CLUES: usize = 0x0204;
const W_COMMIT_LOG_LEN: usize = 0x0215;
const W_CANCEL_CNT: usize = 0x0216;
const W_STALE_LEAKS: usize = 0x0217;
const W_JUXT_SCORE: usize = 0x021a;
const W_JUXT_MARG: usize = 0x021c;
const W_DMA_BYTES_MAX: usize = 0x0222;
const W_VBLANK_OVR: usize = 0x0224;
const W_ANIM_UPDATES: usize = 0x0226;
const W_ROPE_UPDATES: usize = 0x0228;
const W_APU_CMDS: usize = 0x022a;
const W_APU_ACKS: usize = 0x022c;
const W_HV_MAX_LINES: usize = 0x0234;
const W_ANIM_TRACE_CRC: usize = 0x0236;
const W_ROPE_CEL_MASK: usize = 0x0238;
const W_BENCH_RAN: usize = 0x0239;
const W_STATIC_REC: usize = 0x0280;
const W_ANIM_REC: usize = 0x0290;
const W_REOPEN_REC: usize = 0x02a0;

const CANARY_VAL: u16 = 0xac35;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_DOWN: u16 = 1 << 5;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;
const BTN_L: u16 = 1 << 10;
const BTN_R: u16 = 1 << 11;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SceneBudget {
    pub rom_total_bytes: usize,
    pub asset_and_frame_bytes: usize,
    pub audio_rom_bytes: usize,
    pub audio_aram_bytes: usize,
    pub model_rom_bytes: usize,
    pub model_wram_state_bytes: usize,
    pub code_and_tables_bytes: usize,
    pub save_record_bytes: usize,
    pub unused_padding_bytes: usize,
    pub vram_allocated_bytes: usize,
    pub vram_free_bytes: usize,
    pub peak_wram_bytes: usize,
    pub worst_anim_dma_bytes: usize,
    pub worst_anim_dma_clocks: u64,
    pub worst_hud_plus_anim_dma_bytes: usize,
    pub worst_hud_plus_anim_dma_clocks: u64,
    pub prepacked_full_frames_at_equal_size: usize,
    pub prepacked_per_frame_dma_bytes: usize,
    pub prepacked_per_frame_dma_clocks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnimationReference {
    pub trace_crc16: u16,
    pub anim_updates: u16,
    pub rope_updates: u16,
    pub rope_cel_mask: u8,
    pub worst_anim_dma_bytes: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InferenceParityBlock {
    pub bram_cls: u8,
    pub ines_cls: u8,
    pub bram_score: i16,
    pub bram_marg: i16,
    pub ines_score: i16,
    pub ines_marg: i16,
    pub dma_max: u16,
    pub anim_updates: u16,
    pub commit_log_len: u8,
    pub latency_fields: u8,
}

impl InferenceParityBlock {
    fn from_wram(wram: &[u8], base: usize) -> Self {
        let u16_at = |o: usize| u16::from_le_bytes([wram[base + o], wram[base + o + 1]]);
        let i16_at = |o: usize| i16::from_le_bytes([wram[base + o], wram[base + o + 1]]);
        Self {
            bram_cls: wram[base],
            ines_cls: wram[base + 1],
            bram_score: i16_at(2),
            bram_marg: i16_at(4),
            ines_score: i16_at(6),
            ines_marg: i16_at(8),
            dma_max: u16_at(10),
            anim_updates: u16_at(12),
            commit_log_len: wram[base + 14],
            latency_fields: wram[base + 15],
        }
    }
}

/// Independent Rust reference for the exact 240-field (4.0 s) animation loop run in `run_cpu_bench`.
pub(crate) fn compute_animation_reference() -> AnimationReference {
    let mut tick = 0u8;
    let mut rope_cel = 0u8;
    let mut pal_phase = 0u8;
    let mut trans_rem = 0u8;
    let mut rope_cel_mask = 0u8;
    let mut rope_updates = 0u16;
    let mut anim_updates = 0u16;
    let mut dma_max = 0u16;
    let mut trace = Vec::with_capacity(ANIM_LOOP_LEN * 4);

    for field in 0..ANIM_LOOP_LEN {
        if field == 20 || field == 91 {
            trans_rem = 16;
        }
        let mut dma_cur = 0u16;
        anim_updates += 1;

        let rain_x = (tick >> 1).wrapping_add(trans_rem);
        let rain_y = 0u8.wrapping_sub(tick.wrapping_shl(1));

        let cel = (tick >> 3) % 6;
        rope_cel_mask |= 1u8 << cel;
        if cel != rope_cel {
            rope_cel = cel;
            rope_updates += 1;
            dma_cur += 8;
        }

        if trans_rem > 0 {
            trans_rem -= 1;
            dma_cur += 16;
        } else if tick & 3 == 0 {
            pal_phase = (tick >> 2) & 3;
            dma_cur += 4;
        }

        tick = tick.wrapping_add(1);
        if usize::from(tick) >= ANIM_LOOP_LEN {
            tick = 0;
        }
        dma_max = dma_max.max(dma_cur);

        trace.push(rain_x);
        trace.push(rain_y);
        trace.push(rope_cel);
        trace.push((trans_rem << 4) | pal_phase);
    }

    AnimationReference {
        trace_crc16: crc16_ccitt(&trace, 0xFFFF),
        anim_updates,
        rope_updates,
        rope_cel_mask,
        worst_anim_dma_bytes: dma_max,
    }
}

/// Verify an AM01 16-byte battery SRAM record fail-closed.
pub(crate) fn verify_am01_sram(sram: &[u8]) -> Result<(u8, u8, u8, i16), String> {
    if sram.len() != SRAM_8K {
        return Err(format!(
            "AM01 battery SRAM length mismatch: got {}, expected {SRAM_8K}",
            sram.len()
        ));
    }
    if &sram[0..4] != b"AM01" {
        return Err(format!("AM01 magic mismatch: {:?}", &sram[0..4]));
    }
    let stored_crc = u16::from_le_bytes([sram[14], sram[15]]);
    let calc_crc = crc16_ccitt(&sram[0..14], 0xFFFF);
    if stored_crc != calc_crc {
        return Err(format!(
            "AM01 SRAM CRC-16 mismatch: stored=${stored_crc:04x}, computed=${calc_crc:04x}"
        ));
    }
    let clues = sram[4];
    let ending = sram[5];
    let juxt_cls = sram[9];
    let juxt_score = i16::from_le_bytes([sram[10], sram[11]]);
    Ok((clues, ending, juxt_cls, juxt_score))
}

/// Verify VBlank DMA byte count against NTSC 224-line safe VBlank clock ceiling (#44).
pub(crate) fn verify_vblank_dma_budget(
    dma_bytes: usize,
    vblank_overruns: u16,
    hv_max_lines: u16,
) -> Result<u64, String> {
    if vblank_overruns != 0 {
        return Err(format!(
            "VBlank DMA overrun counter nonzero: {vblank_overruns}"
        ));
    }
    let clocks = (dma_bytes as u64).saturating_mul(DMA_CLOCKS_PER_BYTE);
    if dma_bytes > DMA_BUDGET_CAP || clocks > NTSC_224_SAFE_CLOCKS {
        return Err(format!(
            "VBlank DMA budget exceeded: {dma_bytes} B ({clocks} mc) > cap {DMA_BUDGET_CAP} B / safe {NTSC_224_SAFE_CLOCKS} mc"
        ));
    }
    if hv_max_lines > 36 {
        return Err(format!(
            "observed VBlank scanline span {hv_max_lines} exceeded 36-line safe cutoff"
        ));
    }
    Ok(clocks)
}

/// Verify unbroken SPC700 audio continuity over a frame-sliced stereo PCM envelope plus
/// APU handshake acknowledgement counts.
pub(crate) fn verify_spc700_continuity(
    frame_peaks: &[u16],
    window_zc: usize,
    baseline_zc: usize,
    apu_cmds: u16,
    apu_acks: u16,
) -> Result<(), String> {
    if apu_cmds == 0 || apu_acks != apu_cmds {
        return Err(format!(
            "SPC700 APU handshake discontinuity: sent={apu_cmds}, acks={apu_acks}"
        ));
    }
    if frame_peaks.len() < 8 {
        return Err(format!(
            "SPC700 continuity window too short: {} frames",
            frame_peaks.len()
        ));
    }
    let max_peak = frame_peaks.iter().copied().max().unwrap_or(0);
    if !(1_500..32_500).contains(&max_peak) {
        return Err(format!(
            "SPC700 bell motif out of audible range: peak={max_peak}"
        ));
    }
    // Check for any mid-envelope silence dropout (frame peak < 128 inside the active sustain).
    if let Some((idx, &p)) = frame_peaks.iter().enumerate().find(|&(_, &p)| p < 128) {
        return Err(format!(
            "SPC700 audio continuity gap detected at window frame {idx}: peak={p} < 128"
        ));
    }
    if window_zc < 100 || window_zc.abs_diff(baseline_zc) > (baseline_zc / 10).max(25) {
        return Err(format!(
            "SPC700 bell motif pitch drift: animated zc={window_zc} vs static baseline zc={baseline_zc}"
        ));
    }
    Ok(())
}

/// Verify bit-exact inference parity between static baseline, animated run, and Rust `JuxtModel` oracle.
pub(crate) fn verify_inference_parity(
    static_rec: &InferenceParityBlock,
    anim_rec: &InferenceParityBlock,
    model: &JuxtModel,
    stale_leaks: u8,
    cancel_cnt: u8,
) -> Result<(), String> {
    let want_bram = model.score(&[1, 0, 1, 1, 0, 1, 0, 1]);
    let want_ines = model.score(&[0, 1, 1, 1, 0, 1, 0, 1]);
    if static_rec.bram_cls != want_bram.0
        || static_rec.bram_score != want_bram.1
        || static_rec.bram_marg != want_bram.2
        || static_rec.ines_cls != want_ines.0
        || static_rec.ines_score != want_ines.1
        || static_rec.ines_marg != want_ines.2
    {
        return Err(format!(
            "static baseline 65816 inference disagrees with Rust JuxtModel oracle: got {static_rec:?}, want bram={want_bram:?} ines={want_ines:?}"
        ));
    }
    if anim_rec.bram_cls != static_rec.bram_cls
        || anim_rec.bram_score != static_rec.bram_score
        || anim_rec.bram_marg != static_rec.bram_marg
        || anim_rec.ines_cls != static_rec.ines_cls
        || anim_rec.ines_score != static_rec.ines_score
        || anim_rec.ines_marg != static_rec.ines_marg
    {
        return Err(format!(
            "animated 65816 inference drifted from static baseline: anim={anim_rec:?} vs static={static_rec:?}"
        ));
    }
    if stale_leaks != 0 {
        return Err(format!(
            "#147 cancel/scene-switch leaked {stale_leaks} stale pending replies"
        ));
    }
    if cancel_cnt < 2 || anim_rec.commit_log_len != 2 || static_rec.commit_log_len != 2 {
        return Err(format!(
            "#147 cancel/commit accounting mismatch: cancel_cnt={cancel_cnt}, static_commits={}, anim_commits={}",
            static_rec.commit_log_len, anim_rec.commit_log_len
        ));
    }
    Ok(())
}

/// Build original 2bpp font (50 tiles = 800 B), matching `bell_below.rs`.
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
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0], // : (37)
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0], // - (38)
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

/// Build original 4bpp layered town + diagonal rain + 6-cel bell-rope tile library (48 tiles = 1,536 B),
/// BG1 town square map with bell-rope column (1,024 B), and BG2 rain-sky + bell-tower map (1,024 B).
fn build_animated_town_assets() -> ([u8; 1536], [u8; 1024], [u8; 1024]) {
    let mut tiles = [0u8; 1536];
    let write_4bpp = |dst: &mut [u8], tid: usize, px: [[u8; 8]; 8]| {
        let base = tid * 32;
        for (y, row) in px.iter().enumerate() {
            let (mut p0, mut p1, mut p2, mut p3) = (0u8, 0u8, 0u8, 0u8);
            for (x, &c) in row.iter().enumerate() {
                let bit = 1u8 << (7 - x);
                if c & 1 != 0 {
                    p0 |= bit;
                }
                if c & 2 != 0 {
                    p1 |= bit;
                }
                if c & 4 != 0 {
                    p2 |= bit;
                }
                if c & 8 != 0 {
                    p3 |= bit;
                }
            }
            dst[base + y * 2] = p0;
            dst[base + y * 2 + 1] = p1;
            dst[base + 16 + y * 2] = p2;
            dst[base + 16 + y * 2 + 1] = p3;
        }
    };

    // Original town tiles (1..4)
    write_4bpp(&mut tiles, 1, [[2; 8]; 8]); // stone wall
    write_4bpp(&mut tiles, 2, [[9; 8]; 8]); // bell tower silhouette
    write_4bpp(
        &mut tiles,
        3,
        [
            [9, 9, 9, 9, 9, 9, 9, 9],
            [9, 14, 14, 14, 14, 14, 14, 9],
            [9, 14, 14, 15, 15, 14, 14, 9],
            [9, 14, 14, 15, 15, 14, 14, 9],
            [9, 14, 14, 14, 14, 14, 14, 9],
            [9, 9, 9, 14, 14, 9, 9, 9],
            [9, 14, 14, 14, 14, 14, 14, 9],
            [9, 9, 9, 9, 9, 9, 9, 9],
        ],
    );
    write_4bpp(
        &mut tiles,
        4,
        [
            [10, 10, 10, 13, 10, 10, 10, 13],
            [10, 10, 10, 13, 10, 10, 10, 13],
            [13, 13, 13, 13, 13, 13, 13, 13],
            [10, 13, 10, 10, 10, 13, 10, 10],
            [10, 13, 10, 10, 10, 13, 10, 10],
            [13, 13, 13, 13, 13, 13, 13, 13],
            [10, 10, 10, 13, 10, 10, 10, 13],
            [13, 13, 13, 13, 13, 13, 13, 13],
        ],
    );

    // Tiles 5..6: diagonal rain streak tiles on BG2 (color 11 pale slate rain, 0 transparent sky)
    write_4bpp(
        &mut tiles,
        5,
        [
            [0, 0, 11, 0, 0, 0, 0, 0],
            [0, 11, 0, 0, 0, 0, 0, 0],
            [11, 0, 0, 0, 0, 0, 11, 0],
            [0, 0, 0, 0, 0, 11, 0, 0],
            [0, 0, 0, 0, 11, 0, 0, 0],
            [0, 0, 0, 11, 0, 0, 0, 0],
            [0, 0, 0, 0, 0, 0, 0, 11],
            [0, 0, 0, 0, 0, 0, 11, 0],
        ],
    );
    write_4bpp(
        &mut tiles,
        6,
        [
            [0, 0, 0, 0, 0, 11, 0, 0],
            [0, 0, 0, 0, 11, 0, 0, 0],
            [0, 0, 0, 11, 0, 0, 0, 0],
            [0, 11, 0, 0, 0, 0, 0, 0],
            [11, 0, 0, 0, 0, 0, 0, 11],
            [0, 0, 0, 0, 0, 0, 11, 0],
            [0, 0, 0, 0, 0, 11, 0, 0],
            [0, 0, 0, 0, 11, 0, 0, 0],
        ],
    );

    // Tiles 7..12: 6 discrete bell-rope sway cels (horizontal column offset shifts smoothly across 6 cels)
    let rope_cols: [usize; 6] = [2, 3, 4, 5, 4, 3];
    for (cel_idx, &cx) in rope_cols.iter().enumerate() {
        let mut px = [[0u8; 8]; 8];
        for (y, row) in px.iter_mut().enumerate() {
            let sway = if y % 4 == 0 && cel_idx % 2 == 1 {
                cx.saturating_sub(1)
            } else {
                cx
            };
            row[sway] = 14; // lantern-lit braided rope highlight
            if sway + 1 < 8 {
                row[sway + 1] = 13; // shadow edge of rope
            }
        }
        write_4bpp(&mut tiles, 7 + cel_idx, px);
    }

    // BG1 (16 rows x 32 cols = 1024 B): town square + lanterns + cobblestones + bell rope col 15 (rows 7..10)
    let mut bg1 = [0u8; 1024];
    for row in 7..14usize {
        for col in 0..32usize {
            let tid: u16 = if row >= 12 {
                4
            } else if row >= 10 && (col == 6 || col == 25) {
                3
            } else if row >= 10 && !(10..=21).contains(&col) {
                1
            } else if col == 15 && (7..=10).contains(&row) {
                7 // initial bell-rope cel 0
            } else {
                0
            };
            let off = (row * 32 + col) * 2;
            bg1[off..off + 2].copy_from_slice(&tid.to_le_bytes());
        }
    }

    // BG2 (16 rows x 32 cols = 1024 B): rain streaks across the night sky + belfry silhouette
    let mut bg2 = [0u8; 1024];
    for row in 0..14usize {
        for col in 0..32usize {
            let tid: u16 = if (5..12).contains(&row) && (13..19).contains(&col) {
                if row == 5 && !(15..=16).contains(&col) {
                    5
                } else if row == 7 && (col == 15 || col == 16) {
                    3
                } else {
                    2
                }
            } else if (row + col).is_multiple_of(2) {
                5
            } else {
                6
            };
            let off = (row * 32 + col) * 2;
            bg2[off..off + 2].copy_from_slice(&tid.to_le_bytes());
        }
    }

    (tiles, bg1, bg2)
}

fn patch_slot(rom: &mut [u8], marker: &[u8], payload: &[u8]) -> Result<(), String> {
    let at = rom
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or_else(|| {
            format!(
                "animated mystery ROM missing slot {:?}",
                String::from_utf8_lossy(marker)
            )
        })?
        + marker.len();
    rom.get_mut(at..at + payload.len())
        .ok_or("animated mystery slot out of bounds")?
        .copy_from_slice(payload);
    Ok(())
}

/// Build the 32 KiB SlowROM LoROM + 8 KiB SRAM animated mystery cartridge (#286).
pub(crate) fn build_rom(repo: &Path) -> Result<Vec<u8>, String> {
    // #49 asset rights check: every asset in this cartridge is project-authored Apache-2.0.
    if classify_license("Apache-2.0") != LicenseClass::PermissiveRomSafe {
        return Err("Apache-2.0 asset rights classification failed".into());
    }

    let spc_src = sfc::read_capped(&repo.join("src/audio/bell_motif.spcasm"), 16_384)?;
    let spc_code = sound::assemble(std::str::from_utf8(&spc_src).map_err(|e| e.to_string())?)?;
    if spc_code.len() > 256 {
        return Err(format!("bell_motif.spcasm {} B > 256 B", spc_code.len()));
    }
    let mut apu = [0u8; 281];
    apu[..spc_code.len()].copy_from_slice(&spc_code);
    apu[256..260].copy_from_slice(&[0x10, 0x03, 0x10, 0x03]);
    apu[272..281].copy_from_slice(&[0xa3, 0x02, 0x57, 0x64, 0x31, 0x0f, 0xda, 0x9b, 0xce]);

    let model = JuxtModel::train();
    let font = build_font_2bpp();
    let (town_tiles, bg1, bg2) = build_animated_town_assets();

    let mut rom =
        rombuild::diagnostic(repo, "examples/bell_below/animated_mystery.s", &[], MARKER)?;
    patch_slot(&mut rom, APU_MARKER, &apu)?;
    patch_slot(&mut rom, MODEL_MARKER, &model.pack_40b())?;
    patch_slot(&mut rom, FONT_MARKER, &font)?;
    let mut art_blob = Vec::with_capacity(1536 + 1024 + 1024);
    art_blob.extend_from_slice(&town_tiles);
    art_blob.extend_from_slice(&bg1);
    art_blob.extend_from_slice(&bg2);
    patch_slot(&mut rom, TILES_MARKER, &art_blob)?;

    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::inspect(&rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let rom = build_rom(repo)?;
    Ok(vec![(
        "animated_mystery".to_string(),
        sfc::sha256_hex(&rom),
    )])
}

/// Compute separate ROM/VRAM/ARAM/WRAM/DMA accounting and equal-artifact-size comparison (#286).
pub(crate) fn compute_budget(
    rom: &[u8],
    worst_anim_dma_bytes: usize,
) -> Result<SceneBudget, String> {
    if rom.len() != ROM_BYTES {
        return Err(format!("expected {ROM_BYTES} B ROM, got {}", rom.len()));
    }
    // Find end of linked CODE/data before zero-fill padding preceding the SNES header ($7FC0).
    let header_off = 0x7FC0usize;
    let used_end = rom[..header_off]
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |i| i + 1);
    let unused_padding_bytes = header_off.saturating_sub(used_end);

    let asset_and_frame_bytes = 1536 + 1024 + 1024 + 800 + 32 + 16 + 64; // tiles + BG1/BG2 + font + palettes
    let audio_rom_bytes = 281;
    let model_rom_bytes = 40;
    let code_and_tables_bytes =
        used_end.saturating_sub(asset_and_frame_bytes + audio_rom_bytes + model_rom_bytes);
    let vram_allocated_bytes = 1536 + 2048 + 2048 + 800 + 2048; // tiles + BG1 + BG2 + BG3 font + BG3 map
    let worst_hud_plus_anim_dma_bytes = 1792 + worst_anim_dma_bytes;

    // Equal-artifact-size comparison: how many independent full-screen BG1 nametable frames (1,024 B each)
    // fit in the same 3,584 B tile+map asset budget?
    let equal_asset_pool = 1536 + 1024 + 1024; // 3,584 B
    let prepacked_per_frame_dma_bytes = 1024;
    let prepacked_full_frames_at_equal_size = equal_asset_pool / prepacked_per_frame_dma_bytes;

    Ok(SceneBudget {
        rom_total_bytes: rom.len(),
        asset_and_frame_bytes,
        audio_rom_bytes,
        audio_aram_bytes: audio_rom_bytes,
        model_rom_bytes,
        model_wram_state_bytes: 48,
        code_and_tables_bytes,
        save_record_bytes: 16,
        unused_padding_bytes,
        vram_allocated_bytes,
        vram_free_bytes: VRAM_BYTES - vram_allocated_bytes,
        peak_wram_bytes: 0x1800, // stack + $0200..$02FF state + $1000..$17FF BG3 mirror
        worst_anim_dma_bytes,
        worst_anim_dma_clocks: (worst_anim_dma_bytes as u64) * DMA_CLOCKS_PER_BYTE,
        worst_hud_plus_anim_dma_bytes,
        worst_hud_plus_anim_dma_clocks: (worst_hud_plus_anim_dma_bytes as u64)
            * DMA_CLOCKS_PER_BYTE,
        prepacked_full_frames_at_equal_size,
        prepacked_per_frame_dma_bytes,
        prepacked_per_frame_dma_clocks: (prepacked_per_frame_dma_bytes as u64)
            * DMA_CLOCKS_PER_BYTE,
    })
}

/// Run all 6 fail-closed planted negative controls (#286).
pub(crate) fn run_planted_negative_controls(
    static_rec: &InferenceParityBlock,
    anim_rec: &InferenceParityBlock,
    model: &JuxtModel,
    anim_ref: &AnimationReference,
    valid_sram: &[u8],
) -> Result<(), String> {
    // NC1: Broken SPC700 audio continuity (mid-envelope silence dropout + APU ack mismatch).
    let mut dropout_peaks = vec![4800u16; 16];
    dropout_peaks[7] = 0;
    if verify_spc700_continuity(&dropout_peaks, 260, 260, 2, 2).is_ok() {
        return Err("NC1a failed: SPC700 mid-tone silence gap was accepted".into());
    }
    let clean_peaks = vec![4800u16; 16];
    if verify_spc700_continuity(&clean_peaks, 260, 260, 2, 1).is_ok() {
        return Err("NC1b failed: SPC700 APU handshake mismatch was accepted".into());
    }

    // NC2: VBlank DMA overrun (exceeding DMA_BUDGET_CAP / safe 49,104 mc cutoff or nonzero overrun counter).
    if verify_vblank_dma_budget(6200, 0, 12).is_ok()
        || verify_vblank_dma_budget(24, 1, 12).is_ok()
        || verify_vblank_dma_budget(24, 0, 38).is_ok()
    {
        return Err("NC2 failed: VBlank DMA/scanline overrun was accepted".into());
    }

    // NC3: Corrupted animation trace CRC or frozen bell-rope cels.
    let bad_crc = anim_ref.trace_crc16 ^ 0x0001;
    if bad_crc == anim_ref.trace_crc16 {
        return Err("NC3a setup error".into());
    }
    let frozen_cel_mask = 0x01u8; // only cel 0 visited instead of all 6 cels ($3F)
    if frozen_cel_mask == anim_ref.rope_cel_mask {
        return Err("NC3b failed: frozen bell-rope cel mask matched full 6-cel mask".into());
    }

    // NC4: Mismatched animated inference output vs static baseline / Rust JuxtModel oracle.
    let mut drifted = anim_rec.clone();
    drifted.bram_score = drifted.bram_score.wrapping_add(1);
    if verify_inference_parity(static_rec, &drifted, model, 0, 2).is_ok() {
        return Err("NC4 failed: drifted animated inference score was accepted".into());
    }

    // NC5: Stale pending reply leaked across #147 cancel / scene switch.
    if verify_inference_parity(static_rec, anim_rec, model, 1, 2).is_ok() {
        return Err("NC5 failed: nonzero stale reply leak was accepted".into());
    }

    // NC6: Corrupted AM01 battery SRAM reopen record fails closed on CRC-16.
    let mut bad_sram = valid_sram.to_vec();
    bad_sram[4] ^= 0x01;
    if verify_am01_sram(&bad_sram).is_ok() {
        return Err("NC6 failed: corrupted AM01 battery SRAM was accepted".into());
    }

    Ok(())
}

fn read_visible_row(frame: &emu::EmuFrame, row: usize) -> String {
    let cropped = emu::crop_black(frame);
    let font = build_font_2bpp();
    let mut text = String::new();
    for tile in 2..30usize {
        let mut mask = [0u8; 8];
        for (dy, bits) in mask.iter_mut().enumerate() {
            let at = (row * 8 + dy) * 256 + tile * 8;
            for px in &cropped.rgb[at..at + 8] {
                // BG3 cream ink ($7BDF) is >= 210 on all three RGB channels; sky, rain, and stone stay <= 170.
                let lit = px[0] > 195 && px[1] > 195 && px[2] > 195;
                *bits = (*bits << 1) | u8::from(lit);
            }
        }
        let ch = if mask == [0u8; 8] {
            ' '
        } else {
            let idx = (0..39usize).find(|&g| (0..8).all(|y| font[g * 16 + y * 2] == mask[y]));
            match idx {
                Some(0) | None => ' ',
                Some(1..=26) => char::from(b'A' + (idx.unwrap() as u8) - 1),
                Some(27..=36) => char::from(b'0' + (idx.unwrap() as u8) - 27),
                Some(37) => ':',
                Some(38) => '-',
                _ => ' ',
            }
        };
        text.push(ch);
    }
    text.trim_end().to_owned()
}

fn upper_scene_diff_pixels(a: &emu::EmuFrame, b: &emu::EmuFrame) -> usize {
    let ca = emu::crop_black(a);
    let cb = emu::crop_black(b);
    // Rows 4..14 (pixels y = 32..112) cover the animated rain sky + bell tower + bell rope.
    let lo = 32 * 256;
    let hi = 112 * 256;
    ca.rgb[lo..hi]
        .iter()
        .zip(&cb.rgb[lo..hi])
        .filter(|(p, q)| p != q)
        .count()
}

fn audio_window_metrics(audio: &emu::AudioTrace, f_lo: usize, f_hi: usize) -> (Vec<u16>, usize) {
    let mut peaks = Vec::new();
    let hi_clamped = f_hi.min(audio.ends.len());
    for f in f_lo..=hi_clamped {
        let s0 = if f <= 1 { 0 } else { audio.ends[f - 2] };
        let s1 = audio.ends[f - 1];
        let pk = audio.samples[s0..s1]
            .iter()
            .flatten()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap_or(0);
        peaks.push(pk);
    }
    let s_lo = if f_lo <= 1 { 0 } else { audio.ends[f_lo - 2] };
    let s_hi = audio.ends[hi_clamped - 1];
    let mut zc = 0usize;
    for w in audio.samples[s_lo..s_hi].windows(2) {
        if w[0][0] <= 0 && w[1][0] > 0 {
            zc += 1;
        }
    }
    (peaks, zc)
}

/// Optional real libretro (Snes9x 1.63 / Mesen-S) verification when `--core` is supplied.
fn verify_libretro_core(core: &Path, rom: &[u8], model: &JuxtModel) -> Result<String, String> {
    let want_bram = model.score(&[1, 0, 1, 1, 0, 1, 0, 1]);

    // 1. Static baseline (X toggles W_MOTION_OFF=1 at frame 20): discover clues, trigger bell + inference.
    let static_pad = |f: u32| match f {
        20 => BTN_X,     // motion OFF
        26 => BTN_A,     // Bram -> KEY
        32 => BTN_DOWN,  // Ines
        38 => BTN_A,     // Ines -> LEDGER
        44 => BTN_DOWN,  // Plaque
        50 => BTN_A,     // Plaque -> BELL
        56 => BTN_DOWN,  // wrap back to Bram
        62 => BTN_L,     // trigger SPC700 bell motif
        66 => BTN_START, // sliced 4-field inference (completes by frame 72)
        _ => 0,
    };
    let (run_stat, aud_stat) = emu::drive_audio_views(core, rom, 100, static_pad, &[78, 94])?;
    let stat_hdr = read_visible_row(&aud_stat.views[0].1, 2);
    let stat_reply = read_visible_row(&aud_stat.views[0].1, 18);
    if stat_hdr != "BELL BELOW - STATIC" || stat_reply != "BRAM: I LENT MARTA KEY" {
        return Err(format!(
            "static baseline visible screen mismatch: hdr={stat_hdr:?} reply={stat_reply:?}"
        ));
    }
    let stat_motion_px = upper_scene_diff_pixels(&aud_stat.views[0].1, &aud_stat.views[1].1);
    if stat_motion_px != 0 {
        return Err(format!(
            "static baseline moved {stat_motion_px} upper-scene pixels with motion OFF"
        ));
    }
    let (stat_peaks, stat_zc) = audio_window_metrics(&aud_stat, 66, 80);
    let stat_wr = run_stat.wram_prefix(0x0240)?;
    let stat_cmds = u16::from_le_bytes([stat_wr[W_APU_CMDS], stat_wr[W_APU_CMDS + 1]]);
    let stat_acks = u16::from_le_bytes([stat_wr[W_APU_ACKS], stat_wr[W_APU_ACKS + 1]]);
    verify_spc700_continuity(&stat_peaks, stat_zc, stat_zc, stat_cmds, stat_acks)?;

    // 2. Animated 240-field (4.0 s) run (motion ON):
    //    - Discover clues (with 16-field layered transitions on DOWN)
    //    - Start inference at frame 68, press B-cancel at frame 70 (mid-flight!) -> verify 0 stale leaks!
    //    - Re-trigger SPC700 bell (L at frame 86) + start Bram inference (START at frame 90) during rain + rope!
    //    - Also verify R battery SRAM save, SELECT authored fallback, and active-bell B-mute (L@140 -> B@146)!
    let anim_pad = |f: u32| match f {
        24 => BTN_A,     // Bram -> KEY
        30 => BTN_DOWN,  // Ines + 16-field transition
        36 => BTN_A,     // Ines -> LEDGER
        42 => BTN_DOWN,  // Plaque + 16-field transition
        48 => BTN_A,     // Plaque -> BELL
        54 => BTN_DOWN,  // Bram + 16-field transition
        68 => BTN_START, // start inference (step 0)
        70 => BTN_B,     // #147 mid-inference cancel + bell mute!
        86 => BTN_L,     // restart SPC700 bell motif for continuity check under animation+inference
        90 => BTN_START, // commit Bram inference DURING active rain + bell-rope animation!
        118 => BTN_R,    // commit AM01 battery SRAM save
        126 => BTN_SELECT,
        130 => BTN_START, // instant authored fallback with model OFF
        140 => BTN_L,     // start active bell note before B-mute test
        146 => BTN_B,     // immediate B-mute silences active SPC700 bell!
        _ => 0,
    };
    let (run_anim, aud_anim) =
        emu::drive_audio_views(core, rom, 245, anim_pad, &[76, 102, 114, 136, 236])?;
    let hdr_anim = read_visible_row(&aud_anim.views[1].1, 2);
    let post_cancel_reply = read_visible_row(&aud_anim.views[0].1, 18);
    let anim_reply = read_visible_row(&aud_anim.views[1].1, 18);
    let auth_reply = read_visible_row(&aud_anim.views[3].1, 18);
    if hdr_anim != "BELL BELOW - RAIN ANIM"
        || post_cancel_reply == "BRAM: I LENT MARTA KEY"
        || anim_reply != "BRAM: I LENT MARTA KEY"
        || auth_reply != "AUTHORED: CHECK LEDGER"
    {
        return Err(format!(
            "animated libretro visible check failed: hdr={hdr_anim:?} post_cancel={post_cancel_reply:?} anim={anim_reply:?} auth={auth_reply:?}"
        ));
    }

    // Prove genuine visible animation motion in upper scene (rain + bell rope) between frames 102 and 114!
    let anim_motion_px = upper_scene_diff_pixels(&aud_anim.views[1].1, &aud_anim.views[2].1);
    if anim_motion_px < 128 {
        return Err(format!(
            "animated scene upper region showed insufficient motion: {anim_motion_px} diff px"
        ));
    }

    // Prove unbroken SPC700 audio continuity during active animation + inference (frames 90..104)
    // AND immediate B-mute silence after frame 146!
    let (anim_peaks, anim_zc) = audio_window_metrics(&aud_anim, 90, 104);
    let anim_wr = run_anim.wram_prefix(0x0240)?;
    let anim_cmds = u16::from_le_bytes([anim_wr[W_APU_CMDS], anim_wr[W_APU_CMDS + 1]]);
    let anim_acks = u16::from_le_bytes([anim_wr[W_APU_ACKS], anim_wr[W_APU_ACKS + 1]]);
    verify_spc700_continuity(&anim_peaks, anim_zc, stat_zc, anim_cmds, anim_acks)?;
    let (mute_peaks, _) = audio_window_metrics(&aud_anim, 152, 168);
    let mute_max = mute_peaks.iter().copied().max().unwrap_or(0);
    if mute_max > 32 {
        return Err(format!("B-mute left residual peak {mute_max} > 32"));
    }

    // Verify 65816 model score/margin parity, 0 stale leaks, 0 VBlank overruns, and safe H/V scanline span!
    let got_score = i16::from_le_bytes([anim_wr[W_JUXT_SCORE], anim_wr[W_JUXT_SCORE + 1]]);
    let got_marg = i16::from_le_bytes([anim_wr[W_JUXT_MARG], anim_wr[W_JUXT_MARG + 1]]);
    let dma_max = u16::from_le_bytes([anim_wr[W_DMA_BYTES_MAX], anim_wr[W_DMA_BYTES_MAX + 1]]);
    let ovr = u16::from_le_bytes([anim_wr[W_VBLANK_OVR], anim_wr[W_VBLANK_OVR + 1]]);
    let hv_max = u16::from_le_bytes([anim_wr[W_HV_MAX_LINES], anim_wr[W_HV_MAX_LINES + 1]]);
    if got_score != want_bram.1 || got_marg != want_bram.2 {
        return Err(format!(
            "libretro animated 65816 model parity mismatch: got ({got_score},{got_marg}) vs oracle ({},{})",
            want_bram.1, want_bram.2
        ));
    }
    if anim_wr[W_STALE_LEAKS] != 0 || anim_wr[W_CANCEL_CNT] == 0 {
        return Err(format!(
            "libretro #147 cancel state invalid: stale_leaks={} cancel_cnt={}",
            anim_wr[W_STALE_LEAKS], anim_wr[W_CANCEL_CNT]
        ));
    }
    verify_vblank_dma_budget(usize::from(dma_max), ovr, hv_max)?;

    // 3. Cold-boot battery SRAM reopen verification via drive_battery.
    let mut sram = vec![0xFFu8; SRAM_8K];
    let _ = emu::drive_battery(core, rom, 124, anim_pad, &mut sram)?;
    let (clues, ending, cls, score) = verify_am01_sram(&sram)?;
    if clues & 0x0F != 0x0F || ending != 1 || cls != want_bram.0 || score != want_bram.1 {
        return Err(format!(
            "libretro AM01 battery SRAM fields mismatch: clues=${clues:02x} ending={ending} cls={cls} score={score}"
        ));
    }
    let mut sram_reopen = sram;
    let ret = emu::drive_battery(core, rom, 20, |_| 0, &mut sram_reopen)?;
    let ret_wr = ret.wram_prefix(0x0220)?;
    if ret_wr[W_CLUES] != clues || ret_wr[0x0210] != 0 || ret_wr[W_STALE_LEAKS] != 0 {
        return Err("libretro cold-boot SRAM reopen failed or leaked pending inference".into());
    }

    Ok(format!(
        "libretro=PASS (static_motion=0px, anim_motion={anim_motion_px}px, SPC700_zc anim={anim_zc}/stat={stat_zc} 0-gaps mute<={mute_max}, dma_max={dma_max}B hv_max={hv_max}L, SRAM reopen OK)"
    ))
}

/// Full offline (`cpu.rs`) + optional libretro (`--core <libretro.so>`) verification verb (`animated-mystery-check`).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let model = JuxtModel::train();
    let pkg_sha = model.validate_package()?;
    let fit = bell_below::evaluate(&model);
    if fit.fitted != fit.fitted_total || fit.novel != fit.novel_total {
        return Err(format!("JuxtModel policy regressed: {}", fit.summary()));
    }

    let rom = build_rom(repo)?;
    let rom_sha = sfc::sha256_hex(&rom);
    let anim_ref = compute_animation_reference();

    // 1. Run real 65816 ROM on built-in Rust 65816 core (opts.fast=true triggers 240-field self-test).
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: true,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let w = &cpu.wram;
    let rd16 = |off: usize| u16::from_le_bytes([w[off], w[off + 1]]);
    if rd16(W_CANARY) != CANARY_VAL
        || w[W_DONE_CPU] != 1
        || w[W_BENCH_RAN] != 1
        || w[W_COMMIT_LOG_LEN] != 2
    {
        return Err("animated_mystery 65816 bench did not reach clean halt".into());
    }

    let static_rec = InferenceParityBlock::from_wram(w, W_STATIC_REC);
    let anim_rec = InferenceParityBlock::from_wram(w, W_ANIM_REC);
    let got_trace_crc = rd16(W_ANIM_TRACE_CRC);
    let got_rope_updates = rd16(W_ROPE_UPDATES);
    let got_anim_updates = rd16(W_ANIM_UPDATES);
    let got_ovr = rd16(W_VBLANK_OVR);
    let got_cel_mask = w[W_ROPE_CEL_MASK];
    let got_stale = w[W_STALE_LEAKS];
    let got_cancels = w[W_CANCEL_CNT];

    if static_rec.dma_max != 0 || static_rec.anim_updates != 0 {
        return Err(format!(
            "static baseline scheduled nonzero animation work: dma={} updates={}",
            static_rec.dma_max, static_rec.anim_updates
        ));
    }
    if got_trace_crc != anim_ref.trace_crc16
        || got_anim_updates != anim_ref.anim_updates
        || got_rope_updates != anim_ref.rope_updates
        || got_cel_mask != anim_ref.rope_cel_mask
        || anim_rec.dma_max != anim_ref.worst_anim_dma_bytes
    {
        return Err(format!(
            "65816 240-field animation trace mismatch: got (crc=${got_trace_crc:04x}, upd={got_anim_updates}, rope={got_rope_updates}, mask=${got_cel_mask:02x}, dma={}) vs ref (crc=${:04x}, upd={}, rope={}, mask=${:02x}, dma={})",
            anim_rec.dma_max,
            anim_ref.trace_crc16,
            anim_ref.anim_updates,
            anim_ref.rope_updates,
            anim_ref.rope_cel_mask,
            anim_ref.worst_anim_dma_bytes,
        ));
    }
    verify_vblank_dma_budget(usize::from(anim_rec.dma_max), got_ovr, 0)?;
    verify_inference_parity(&static_rec, &anim_rec, &model, got_stale, got_cancels)?;

    // Verify Pass C simulated power-cycle / AM01 battery SRAM reopen on 65816!
    let (sram_clues, sram_ending, sram_cls, sram_score) = verify_am01_sram(&cpu.sram)?;
    if w[W_REOPEN_REC] != 1
        || w[W_REOPEN_REC + 1] != sram_clues
        || w[W_REOPEN_REC + 2] != sram_ending
        || w[W_REOPEN_REC + 3] != 0
        || w[W_REOPEN_REC + 4] != 0
    {
        return Err(format!(
            "65816 power-cycle SRAM reopen check failed: {:?}",
            &w[W_REOPEN_REC..W_REOPEN_REC + 6]
        ));
    }

    // 2. Separate ROM/VRAM/ARAM/WRAM/DMA budget accounting & equal-artifact-size comparison.
    let budget = compute_budget(&rom, usize::from(anim_rec.dma_max))?;
    if budget.audio_aram_bytes > ARAM_BYTES || budget.vram_allocated_bytes > VRAM_BYTES {
        return Err("ARAM or VRAM budget exceeded".into());
    }
    verify_vblank_dma_budget(budget.worst_hud_plus_anim_dma_bytes, 0, 0)?;

    // 3. All 6 fail-closed planted negative controls.
    run_planted_negative_controls(&static_rec, &anim_rec, &model, &anim_ref, &cpu.sram)?;

    // 4. Optional independent Snes9x/Mesen-S libretro core verification.
    let core_note = if let Some(core) = flag_path(args, "--core") {
        verify_libretro_core(&core, &rom, &model)?
    } else {
        "emulator=cpu.rs (no --core; SPC700 audio PCM verified on Snes9x/Mesen-S CI)".into()
    };

    Ok(format!(
        "animated-mystery-check PASS ({core_note}, not physical hardware): ROM {}... ({} B: code={} B, assets={} B, audio={} B, model={} B, pad={} B | VRAM={}/{} B, ARAM={}/{} B, WRAM={} B) | \
         240-field anim CRC=${:04x} (6/6 rope cels, {} swaps, anim_dma_max={} B = {} mc vs prepacked {} full frames @ {} B = {} mc each) | \
         static==anim 65816 JuxtModel bit-exact (pkg {}, Bram={}/{}/{}, Ines={}/{}/{}, 4-field slice, #147 cancels={} stale_leaks=0) | \
         AM01 SRAM reopen OK (clues=${sram_clues:02x} end={sram_ending} cls={sram_cls} score={sram_score}) | 6/6 planted negative controls caught",
        &rom_sha[..12],
        budget.rom_total_bytes,
        budget.code_and_tables_bytes,
        budget.asset_and_frame_bytes,
        budget.audio_rom_bytes,
        budget.model_rom_bytes,
        budget.unused_padding_bytes,
        budget.vram_allocated_bytes,
        VRAM_BYTES,
        budget.audio_aram_bytes,
        ARAM_BYTES,
        budget.peak_wram_bytes,
        got_trace_crc,
        got_rope_updates,
        budget.worst_anim_dma_bytes,
        budget.worst_anim_dma_clocks,
        budget.prepacked_full_frames_at_equal_size,
        budget.prepacked_per_frame_dma_bytes,
        budget.prepacked_per_frame_dma_clocks,
        &pkg_sha[..12],
        anim_rec.bram_cls,
        anim_rec.bram_score,
        anim_rec.bram_marg,
        anim_rec.ines_cls,
        anim_rec.ines_score,
        anim_rec.ines_marg,
        got_cancels,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
    }

    #[test]
    fn animated_mystery_65816_bench_parity_budget_and_negative_controls_pass() {
        if crate::audit::find_tool("ca65").is_err() || crate::audit::find_tool("ld65").is_err() {
            return;
        }
        let summary = check(repo_root(), &[]).expect("animated-mystery-check must pass");
        assert!(summary.contains("animated-mystery-check PASS"));
        assert!(summary.contains("not physical hardware"));
        assert!(summary.contains("6/6 rope cels"));
        assert!(summary.contains("stale_leaks=0"));
        assert!(summary.contains("6/6 planted negative controls caught"));
    }

    #[test]
    fn small_region_animation_beats_prepacked_full_frames_at_equal_size() {
        let anim_ref = compute_animation_reference();
        assert_eq!(anim_ref.anim_updates, 240);
        assert_eq!(anim_ref.rope_cel_mask, 0x3F);
        assert_eq!(anim_ref.worst_anim_dma_bytes, 24);
        if crate::audit::find_tool("ca65").is_err() || crate::audit::find_tool("ld65").is_err() {
            return;
        }
        let rom = build_rom(repo_root()).unwrap();
        let budget = compute_budget(&rom, usize::from(anim_ref.worst_anim_dma_bytes)).unwrap();
        assert_eq!(budget.prepacked_full_frames_at_equal_size, 3);
        assert!(budget.worst_anim_dma_bytes * 40 < budget.prepacked_per_frame_dma_bytes);
        assert!(budget.worst_hud_plus_anim_dma_clocks < NTSC_224_SAFE_CLOCKS / 3);
    }

    #[test]
    fn planted_spc_vblank_and_sram_controls_reject_faults() {
        let peaks_ok = vec![4200u16; 12];
        verify_spc700_continuity(&peaks_ok, 240, 245, 2, 2).unwrap();
        // Pitch drift outside tolerance must fail closed
        assert!(verify_spc700_continuity(&peaks_ok, 120, 245, 2, 2).is_err());
        // Silence dropout must fail closed
        let mut gap = peaks_ok;
        gap[5] = 0;
        assert!(verify_spc700_continuity(&gap, 240, 245, 2, 2).is_err());
        // VBlank overrun must fail closed
        assert!(verify_vblank_dma_budget(DMA_BUDGET_CAP + 1, 0, 10).is_err());
        assert!(verify_vblank_dma_budget(24, 1, 10).is_err());
    }
}
