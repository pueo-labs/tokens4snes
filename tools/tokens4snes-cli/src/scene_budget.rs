//! Native SNES worst-frame VBlank/scanline budgets, planted oversized queue deferral,
//! and A Good Measure VRAM/OAM/ARAM/WRAM/volatile-reset checks (#44, #41, #43).
use super::{
    ForwardMode, IntTransformer, Language, Path, RadioScript, Scratch, emu, flag_path,
    forward_image, sfc, synthetic_pack,
};
use crate::ref_model::Tokenizer;
use crate::scene_tiles;
use crate::stage::{self, Volunteer};
use crate::tile_spans::{
    self, DMA_CLOCKS_PER_BYTE, NTSC_224_SAFE_CLOCKS, NTSC_224_VBLANK_CLOCKS, SpriteBox, VramRegion,
};

const B_BTN: u16 = 1;
const Y_BTN: u16 = 1 << 1;
const LEFT_DIR: u16 = 1 << 6;
const RIGHT_DIR: u16 = 1 << 7;
const A_BTN: u16 = 1 << 8;
const X_BTN: u16 = 1 << 9;
const SYNTHETIC_DISPATCH: [usize; 5] = [0, 7, 511, 200, 4];

fn word(wram: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([wram[off], wram[off + 1]])
}

/// Master clocks between two NTSC PPU H/V latches inside VBlank (1,364 clocks/line, 4 clocks/dot).
fn hv_clocks(v0: u16, h0: u16, v1: u16, h1: u16) -> Result<(u64, u64), String> {
    if !(225..=261).contains(&v0) || !(v0..=261).contains(&v1) || h0 > 340 || h1 > 340 {
        return Err(format!("latch outside NTSC VBlank: ({v0},{h0})..({v1},{h1})"));
    }
    let start = u64::from(v0) * 1364 + u64::from(h0) * 4;
    let end = u64::from(v1) * 1364 + u64::from(h1) * 4;
    if end < start {
        return Err(format!("negative H/V span: ({v0},{h0})..({v1},{h1})"));
    }
    let span = end - start;
    let deadline = 262u64 * 1364;
    let margin = deadline.saturating_sub(end);
    if span > NTSC_224_VBLANK_CLOCKS || end > 225 * 1364 + NTSC_224_SAFE_CLOCKS {
        return Err(format!(
            "VBlank span {span} clocks (end {v1},{h1}) exceeded safe cutoff"
        ));
    }
    Ok((span, margin))
}

/// #44: The Vanishing Act 1,728-byte act-change transition with bell + adjacent pad edge,
/// plus planted oversized cosmetic queue deferral and next-scene fresh update.
fn check_vanishing_act_busy_transition(repo: &Path, core: &Path) -> Result<String, String> {
    let normal_rom = stage::image(repo, Volunteer::Learned)?;
    let overload_rom = stage::image_with_flags(repo, Volunteer::Learned, &["STAGE_OVERLOAD_QUEUE"])?;
    sfc::preflight(&overload_rom)?;

    // 12: Right+Y (bell cue -> gaze=1, bell rings), 20: Left+B (act 0->1 reveal = 1,728B DMA),
    // 22: Right (adjacent edge into act 1 -> light 10B hand update).
    let pad = |f: u32| match f {
        12..=15 => RIGHT_DIR | Y_BTN,
        20 => LEFT_DIR | B_BTN,
        22 => RIGHT_DIR,
        _ => 0,
    };

    // Measure normal shipped ROM at field 22 (2 fields after reveal input at 20 -> visible check)
    // and field 26 (after adjacent Right edge).
    let mut normal_act_hv = None;
    let mut normal_final_rgb = None;
    emu::drive_pad_checkpoints(core, &normal_rom, pad, &[22, 26], 0x98, |run| {
        let w = run.wram_prefix(0x98)?;
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing stage frame")?);
        if run.frames == 22 {
            let bytes = word(w, 0x60);
            if w[0x40] != 1 || w[0x4a] != 3 || bytes != 1728 {
                return Err(format!(
                    "vanishing act busy transition mismatch at f=22: act={} msg={} bytes={bytes}",
                    w[0x40], w[0x4a]
                ));
            }
            let (h0, v0, h1, v1) = (word(w, 0x64), word(w, 0x66), word(w, 0x68), word(w, 0x6a));
            let (clocks, margin) = hv_clocks(v0, h0, v1, h1)?;
            normal_act_hv = Some((v0, h0, v1, h1, clocks, margin));
            scene_tiles::verify_caption(&view, 18, "THE LOST GLOVE   RIGHT TABLE")?;
            scene_tiles::verify_caption(&view, 20, "THE HAND WAS QUICKER")?;
        } else if run.frames == 26 {
            if w[0x40] != 1 || w[0x42] != 1 {
                return Err(format!(
                    "vanishing act missed adjacent Right edge: act={} wing={}",
                    w[0x40], w[0x42]
                ));
            }
            scene_tiles::verify_caption(&view, 22, "YOUR HAND   RIGHT")?;
            normal_final_rgb = Some(view.rgb);
        }
        Ok(())
    })?;
    let (v0, h0, v1, h1, clocks, margin) = normal_act_hv.ok_or("missing normal act H/V")?;
    let normal_rgb = normal_final_rgb.ok_or("missing normal final frame")?;

    // Planted oversized local test queue: oversized 5,632B cosmetic must defer on the 1,728B act
    // change before any missed pad edge, torn scene or stale reveal, then accept a fresh 256B
    // cosmetic update on Act 1's light hand move while matching the final visible framebuffer.
    let mut overload_report = None;
    emu::drive_pad_checkpoints(core, &overload_rom, pad, &[22, 26], 0x98, |run| {
        let w = run.wram_prefix(0x98)?;
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing overload frame")?);
        let deferred = word(w, 0x92);
        let runs = word(w, 0x94);
        let epoch = word(w, 0x96);
        let (oh0, ov0, oh1, ov1) = (word(w, 0x64), word(w, 0x66), word(w, 0x68), word(w, 0x6a));
        let (oclocks, omargin) = hv_clocks(ov0, oh0, ov1, oh1)?;
        if run.frames == 22 {
            if w[0x40] != 1 || deferred == 0 || runs != 0 {
                return Err(format!(
                    "overload act transition failed to defer cosmetic: act={} deferred={deferred} runs={runs}",
                    w[0x40]
                ));
            }
            scene_tiles::verify_caption(&view, 18, "THE LOST GLOVE   RIGHT TABLE")?;
            scene_tiles::verify_caption(&view, 20, "THE HAND WAS QUICKER")?;
        } else if run.frames == 26 {
            if w[0x40] != 1 || w[0x42] != 1 || deferred == 0 || runs == 0 || epoch != 1 {
                return Err(format!(
                    "overload next-scene fresh update failed: act={} wing={} deferred={deferred} runs={runs} epoch={epoch}",
                    w[0x40], w[0x42]
                ));
            }
            if view.rgb != normal_rgb {
                return Err("overload final visible framebuffer differed from shipped stage".into());
            }
            overload_report = Some((deferred, runs, ov0, oh0, ov1, oh1, oclocks, omargin));
        }
        Ok(())
    })?;
    let (deferred, runs, ov0, oh0, ov1, oh1, oclocks, omargin) =
        overload_report.ok_or("missing overload report")?;
    let ideal_dma = 1728u64 * DMA_CLOCKS_PER_BYTE;
    Ok(format!(
        "Vanishing Act (ROM {}): 1,728B act+bell+pad {v0},{h0}..{v1},{h1} ({clocks} mc vs {ideal_dma} ideal DMA, margin {margin} mc, 2-field ack); overload deferred={deferred} next_scene_runs={runs} {ov0},{oh0}..{ov1},{oh1} ({oclocks} mc, margin {omargin} mc)",
        &sfc::sha256_hex(&normal_rom)[..12]
    ))
}

/// #44: Cape Orion (Super Midnight Signal) live inference + 58-byte caption DMA +
/// lighthouse beam/gull sweep + concurrent flash-challenge pad edges.
fn check_cape_orion_live_budget(repo: &Path, core: &Path) -> Result<String, String> {
    let temp = Scratch::new("cape-budget")?;
    let pack = synthetic_pack(temp.path())?;
    let prompt = [1, 31, 257, 400];
    let generated = 4usize;
    let model_sha = sfc::sha256_hex(&pack.image);
    let mut model = IntTransformer::load(temp.path())?;
    let mut expected_ids = Vec::new();
    let mut next = 1usize;
    for pos in 0..prompt.len() + generated - 1 {
        let logits = model.forward(prompt.get(pos).copied().unwrap_or(next), pos);
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        if pos >= prompt.len() - 1 {
            expected_ids.push(next as u16);
        }
    }
    let prefix_cache = model.pack_prefix_kv(prompt.len())?;
    let blob = crate::prefix::scene_blob(&prompt, prefix_cache, &model_sha)?;
    let tok = Tokenizer {
        vocab: vec![b"the sea.".to_vec(); 512],
        scores: vec![1.0; 512],
    };
    let script = RadioScript {
        cold_prefix: false,
        repo,
        tokenizer: &tok,
        language: Language::English,
        cutoffs: &["CAPE_HV_TRACE"],
    };
    let rom = forward_image(
        repo,
        temp.path(),
        &pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Resident {
            positions: (prompt.len() + generated - 1) as u16,
            prompt: &prompt,
            blob: &blob,
            model_sha: &model_sha,
            night: Some(script),
        },
    )?;
    sfc::preflight(&rom)?;

    // First pass finds the exact field where the first streaming caption DMA lands.
    let base_pad = |f: u32| match f {
        16..=19 | 28..=31 => A_BTN,
        44..=47 => X_BTN,
        _ => 0,
    };
    let first_dma = emu::drive_pad(core, &rom, Some((0x3810, 1)), 4_000, base_pad)?;
    let dma_field = first_dma.frames;
    if first_dma.wram_prefix(0x3812)?[0x3810] == 0 {
        return Err("Cape Orion produced no caption DMA".into());
    }

    // Second pass fires concurrent flash-challenge Y presses RIGHT ON the caption DMA
    // VBlank field (and surrounding fields), combining beam sweep + auto-pad + flash lamp
    // tile write + 58-byte channel-1 caption DMA in the same VBlank window.
    let pad = |f: u32| {
        if (16..=19).contains(&f) || (28..=31).contains(&f) {
            A_BTN
        } else if (44..=47).contains(&f) {
            X_BTN
        } else if f == dma_field.saturating_sub(1)
            || f == dma_field
            || f == 90
            || f == 120
            || f == 150
        {
            Y_BTN
        } else {
            0
        }
    };
    let run = emu::drive_pad(core, &rom, Some((0x3304, 2)), 12_000, pad)?;
    let w = run.wram_prefix(0x3830)?;
    if w[0x3304] != 2 {
        return Err(format!(
            "Cape Orion live budget did not finish: voice={} at f={}",
            w[0x3304], run.frames
        ));
    }
    let air_count = usize::from(word(w, 0x33c8));
    if air_count != expected_ids.len() {
        return Err(format!(
            "Cape Orion generated {air_count} IDs, expected {}",
            expected_ids.len()
        ));
    }
    for (i, &want) in expected_ids.iter().enumerate() {
        let got = word(w, 0x33d0 + 2 * i);
        if got != want {
            return Err(format!("Cape Orion token {i}: got {got}, want {want}"));
        }
    }
    let dma_count = word(w, 0x3810);
    let (dv0, dh0, dv1, dh1) = (
        word(w, 0x3812),
        word(w, 0x3814),
        word(w, 0x3816),
        word(w, 0x3818),
    );
    let dma_overruns = word(w, 0x381e);
    if dma_count == 0 || dma_overruns != 0 {
        return Err(format!(
            "Cape Orion trace anomaly: dma_count={dma_count} dma_overruns={dma_overruns}"
        ));
    }
    // Check both the combined NMI+setup+DMA finish from VBlank line 225 and the isolated 58B DMA span.
    let (total_mc, total_margin) = hv_clocks(225, 0, dv1, dh1)?;
    let (dma_mc, _) = hv_clocks(dv0, dh0, dv1, dh1)?;
    let ideal_58 = 58u64 * DMA_CLOCKS_PER_BYTE;
    Ok(format!(
        "Cape Orion live (ROM {}, f={}, 1st DMA f={dma_field}): combined NMI+beam+flash+58B DMA({dma_count}) worst 225,0..{dv1},{dh1} ({total_mc} mc, margin {total_margin} mc); isolated DMA {dv0},{dh0}..{dv1},{dh1} ({dma_mc} mc vs {ideal_58} ideal, overruns=0)",
        &sfc::sha256_hex(&rom)[..12],
        run.frames
    ))
}

/// #41, #43, #44: A Good Measure studio-to-yard VBlank scanline measurement,
/// explicit 64 KiB VRAM / OAM / ARAM / WRAM liveness audit, and dirty-WRAM volatile reset.
fn check_good_measure_budgets(repo: &Path, core: &Path) -> Result<String, String> {
    let shipped = crate::measure::image_with_defines(repo, &[])?;
    let info = sfc::inspect(&shipped)?;
    if info.ram_size_byte != 0 {
        return Err(format!(
            "A Good Measure must remain session-only with 0 SRAM, got ram_size_byte={}",
            info.ram_size_byte
        ));
    }
    // Audit 64 KiB VRAM layout and 12-neighbor backyard OAM scanline peak.
    let vram_bytes = tile_spans::validate_vram_map(&[
        VramRegion { name: "BG1_MAP", byte_start: 0x0000, byte_len: 2048 },
        VramRegion { name: "BG1_TILES", byte_start: 0x2000, byte_len: 676 * 32 },
        VramRegion { name: "OBJ_TILES", byte_start: 0xc000, byte_len: 160 * 32 },
    ])?;
    // 12 neighbors across two backyard rows (worst line has at most 7 neighbors * 2 = 14 slivers,
    // even placing all 12 on one line is 12 sprites / 24 slivers <= 32 / 34).
    let crowd: Vec<SpriteBox> = (0..12)
        .map(|i| SpriteBox { x: 16 + i * 18, y: 112, width: 16, height: 16 })
        .collect();
    let oam_peak = tile_spans::validate_oam_scanlines(&crowd)?;

    let traced = crate::measure::image_with_defines(repo, &["MEASURE_HV_TRACE"])?;
    sfc::preflight(&traced)?;

    // Run cozy unattended from power-on until SHOWN_ROOM ($72) flips to 1 (yard),
    // guaranteeing vblank_work has completed the studio -> yard full-room DMA and latched $0d18..$0d1f.
    let run = emu::drive_pad(core, &traced, Some((0x72, 1)), 2400, |_| 0)?;
    let w = run.wram_prefix(0x0d20)?;
    if w[0x72] != 1 {
        return Err(format!(
            "A Good Measure did not upload yard room within 2400 fields (mode={} shown_room={})",
            w[crate::measure::ram::MODE], w[0x72]
        ));
    }
    let vb_count = word(w, 0x0d08);
    let overruns = word(w, 0x0d0c);
    let (v0, h0, v1, h1) = (
        word(w, 0x0d10),
        word(w, 0x0d12),
        word(w, 0x0d14),
        word(w, 0x0d16),
    );
    let (rv0, rh0, rv1, rh1) = (
        word(w, 0x0d18),
        word(w, 0x0d1a),
        word(w, 0x0d1c),
        word(w, 0x0d1e),
    );
    if vb_count < 500 || overruns != 0 {
        return Err(format!(
            "A Good Measure VBlank trace anomaly: count={vb_count} overruns={overruns}"
        ));
    }
    let (all_mc, all_margin) = hv_clocks(v0, h0, v1, h1)?;
    let (room_mc, room_margin) = hv_clocks(rv0, rh0, rv1, rh1)?;

    // Dirty-WRAM volatile reset check (#43): boot shipped ROM under zero and noisy RAM patterns,
    // confirming all 3,328 bytes of the volatile session arena ($0000..$0d00) match Zero byte-for-byte.
    let saved_power = emu::power_on();
    emu::set_power_on(emu::PowerOn::Zero);
    let zero_boot = emu::drive_pad(core, &shipped, None, 160, |_| 0);
    emu::set_power_on(saved_power);
    let zero_wram = zero_boot?.wram_prefix(crate::measure::ram::END)?.to_vec();
    let recipe_seed = word(&zero_wram, crate::measure::ram::RECIPE + 2);
    if recipe_seed != 0xace1 || word(&zero_wram, 0x86) != 1 || word(&zero_wram, 0x8e) != 0 {
        return Err(format!(
            "A Good Measure clean boot unexpected: recipe_seed={recipe_seed:#06x} book_n={} songs={}",
            word(&zero_wram, 0x86),
            word(&zero_wram, 0x8e)
        ));
    }
    for mode in [emu::PowerOn::Random(1), emu::PowerOn::Random(2)] {
        emu::set_power_on(mode);
        let boot = emu::drive_pad(core, &shipped, None, 160, |_| 0);
        emu::set_power_on(saved_power);
        let bw = boot?.wram_prefix(crate::measure::ram::END)?.to_vec();
        if bw != zero_wram {
            let diff = bw.iter().zip(&zero_wram).position(|(a, b)| a != b).unwrap_or(0);
            return Err(format!(
                "A Good Measure dirty-WRAM boot ({mode:?}) differed from Zero at WRAM {diff:#06x}"
            ));
        }
    }
    Ok(format!(
        "A Good Measure (ROM {}, yard f={}): VBlank({vb_count}, overruns=0) overall {v0},{h0}..{v1},{h1} ({all_mc} mc, margin {all_margin} mc), studio->yard {rv0},{rh0}..{rv1},{rh1} ({room_mc} mc, margin {room_margin} mc); VRAM {vram_bytes}/65536 B, OAM <= {}/{}, SRAM 0B, dirty-WRAM volatile reset clean",
        &sfc::sha256_hex(&shipped)[..12],
        run.frames,
        oam_peak.max_sprites,
        oam_peak.max_slivers
    ))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("scene-budget-check requires --core <libretro>")?;
    let offline = tile_spans::audit_suite()?;
    let stage = check_vanishing_act_busy_transition(repo, &core)?;
    let cape = check_cape_orion_live_budget(repo, &core)?;
    let measure = check_good_measure_budgets(repo, &core)?;
    Ok(format!(
        "scene-budget-check on {}:\n  {offline}\n  {stage}\n  {cape}\n  {measure}",
        core.display()
    ))
}
