//! Super TURTLE: a two-route pond and a battery-backed four-visit journal.
use crate::{emu, flag_path, rombuild, scene_tiles, sfc, sound};
use std::{collections::BTreeMap, path::Path};
#[path = "turtle_art.rs"]
mod art;
#[path = "turtle_policy.rs"]
pub(crate) mod policy;
const MARKER: &[u8] = b"POND-DAWN-ASSETS\0";
const RIGHT: u16 = 1 << 7;
const DOWN: u16 = 1 << 5;
const LEFT: u16 = 1 << 6;
const A: u16 = 1 << 8;
const B: u16 = 1;
const START: u16 = 1 << 3;
const SELECT: u16 = 1 << 2;
const R_BTN: u16 = 1 << 11;
const SHELL_PALETTE: [[u16; 3]; 16] = [
    [0, 0, 0],
    [2, 3, 3],
    [6, 8, 6],
    [10, 12, 8],
    [18, 18, 9],
    [27, 24, 12],
    [7, 13, 17],
    [21, 15, 9],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
];
#[path = "turtle_dive.rs"]
pub(crate) mod dive;
pub(crate) fn image(repo: &Path, opts: &[&str]) -> Result<Vec<u8>, String> {
    let mut policy_kind = policy::PondPolicyKind::AuthoredRules;
    let mut defines = Vec::new();
    for &opt in opts {
        match opt {
            "POND_POLICY=authored" => policy_kind = policy::PondPolicyKind::AuthoredRules,
            "POND_POLICY=memory-off" => policy_kind = policy::PondPolicyKind::MemoryOff,
            "POND_POLICY=learned" => policy_kind = policy::PondPolicyKind::LearnedPolicy,
            _ => defines.push(opt),
        }
    }
    let (dive_ram, staging_bytes, asset_bank) = if defines.contains(&"TURTLE_GAME=1") {
        (0xc800, 12800, 0x8f)
    } else {
        (0x2000, 12800, 0)
    };
    let staging = [
        format!("DIVE_RAM={dive_ram}"),
        format!("DIVE_BYTES={staging_bytes}"),
        format!("DIVE_ROM_BANK={asset_bank}"),
    ];
    defines.extend(staging.iter().map(String::as_str));
    let mut rom = rombuild::diagnostic(repo, "examples/turtle/turtle.s", &defines, MARKER)?;
    sound::install(repo, &mut rom)?;
    let apu = rom
        .windows(18)
        .position(|w| w == b"TOKENS4SNES-AUDIO\0")
        .ok_or("missing pond voice")?
        + 18;
    // A gentler original sixteen-sample two-harmonic whistle for the call.
    rom[apu + 272..apu + 281]
        .copy_from_slice(&[0xa3, 0x02, 0x45, 0x66, 0x42, 0x0e, 0xcb, 0xaa, 0xce]);
    let start = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing pond artwork")?
        + MARKER.len();
    let mut at = start;
    for pal in [&art::PALETTES[0], &art::PALETTES[1], &SHELL_PALETTE] {
        for &[r, g, b] in pal {
            rom[at..at + 2].copy_from_slice(&(r | g << 5 | b << 10).to_le_bytes());
            at += 2;
        }
    }
    for route in 0..2 {
        for x in 0..256 {
            rom[at] = art::shore(x, route) as u8;
            at += 1;
        }
    }
    for (first, shape) in [(0, art::SHELL), (2, art::KINGFISHER), (4, art::step())] {
        for (y, row) in shape.iter().enumerate() {
            for (x, &ink) in row.iter().enumerate() {
                if ink == b'.' {
                    continue;
                }
                let tile = (first + y / 8 * 16 + x / 8) * 32;
                for plane in 0..4 {
                    rom[at + tile + plane / 2 * 16 + y % 8 * 2 + plane % 2] |=
                        (((ink - b'0') >> plane) & 1) << (7 - x % 8);
                }
            }
        }
    }
    for (tile_idx, shape) in [(6usize, art::BUBBLE_CLUE), (7, art::FEATHER_CLUE)] {
        let base = at + tile_idx * 32;
        for (y, row) in shape.iter().enumerate() {
            for (x, &ink) in row.iter().enumerate() {
                if ink == b'.' {
                    continue;
                }
                for plane in 0..4 {
                    rom[base + plane / 2 * 16 + y * 2 + plane % 2] |=
                        (((ink - b'0') >> plane) & 1) << (7 - x % 8);
                }
            }
        }
    }
    at += 704;
    let mut chr = Vec::new();
    for glyph in scene_tiles::lettering() {
        let mut packed = [0; 32];
        for y in 0..8 {
            for plane in 0..4 {
                packed[plane / 2 * 16 + 2 * y + plane % 2] = glyph[2 * y];
            }
        }
        chr.extend(packed);
    }
    let mut ids = BTreeMap::new();
    for ty in 0..11 {
        for tx in 0..32 {
            let tile = scene_tiles::tile_id(
                &mut ids,
                &mut chr,
                |x, y| {
                    let phase = (x / 8 * 17 + y / 8 * 11) % 23;
                    if phase < 6 && y % 8 == phase && x % 8 < 3 + phase % 4 {
                        10
                    } else {
                        9
                    }
                },
                tx,
                ty,
            );
            rom[at..at + 2].copy_from_slice(&tile.to_le_bytes());
            at += 2;
        }
    }
    for s in [false, true] {
        let scene = art::pond(s);
        for ty in 0..19 {
            for tx in 0..32 {
                let id =
                    scene_tiles::tile_id(&mut ids, &mut chr, |x, y| scene[y * 256 + x], tx, ty);
                rom[at..at + 2].copy_from_slice(&id.to_le_bytes());
                at += 2;
            }
        }
    }
    if chr.len() > 13824 {
        return Err(format!(
            "pond and lettering exceed tile bank: {}",
            chr.len()
        ));
    }
    rom[at..at + chr.len()].copy_from_slice(&chr);
    dive::install(&mut rom, staging_bytes)?;
    policy::install(&mut rom, policy_kind)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::BoardProfile::Turtle.verify(&rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}
// Weighted 1-px stride walk:
//  - f=30..=334 (305 frames): 1 step on f=30, ease-in 3, then 1 px every 3 frames
//    -> 102 steps, POS = 24 + 102 = 126 on reeds (quiet approach zone 84..133).
//  - f=340 A (quietly spots kingfisher at reeds), f=347 B (discard), f=352 A (re-observe)
//  - f=356..=666 (311 frames): 104 steps -> POS = 126 + 104 = 230 at east log.
//  - f=672 DOWN (select clover), f=675 A (observe log), f=700 START (rest to autumn).
//  - f=708..=1116 (409 frames) holding RIGHT|DOWN|R_BTN (familiar brisk pace:
//    1 px on f=708, ease-in 3, then 1 px every 2 frames -> 204 steps -> POS = 228).
//  - f=1122 A (listen at autumn log), f=1150 SELECT (open journal).
fn route(f: u32) -> u16 {
    match f {
        30..=334 => RIGHT,
        340 => A,
        347 => B,
        352 => A,
        356..=666 => RIGHT,
        672 => DOWN,
        675 => A,
        700 => START,
        708..=1116 => RIGHT | DOWN | R_BTN,
        1122 => A,
        1150 => SELECT,
        _ => 0,
    }
}
fn sprite8_present(picture: &emu::RgbImage, shape: [&[u8; 8]; 8], x: usize, top: usize) -> bool {
    (top.saturating_sub(1)..=top + 2).any(|sy| {
        shape.iter().enumerate().all(|(dy, row)| {
            row.iter().enumerate().all(|(dx, &c)| {
                c == b'.'
                    || picture.rgb[(sy + dy) * 256 + x + dx]
                        .iter()
                        .zip(SHELL_PALETTE[(c - b'0') as usize])
                        .all(|(&v, n)| ((n * 255 / 31) as u8).abs_diff(v) <= 6)
            })
        })
    })
}
fn sprite_present_flip(
    picture: &emu::RgbImage,
    shape: [&[u8; 16]; 16],
    x: usize,
    top: usize,
    flip_x: bool,
) -> bool {
    (top.saturating_sub(1)..=top + 2).any(|sy| {
        shape.iter().enumerate().all(|(dy, row)| {
            row.iter().enumerate().all(|(dx, &c)| {
                let px = if flip_x { 15 - dx } else { dx };
                c == b'.'
                    || picture.rgb[(sy + dy) * 256 + x + px]
                        .iter()
                        .zip(SHELL_PALETTE[(c - b'0') as usize])
                        .all(|(&v, n)| ((n * 255 / 31) as u8).abs_diff(v) <= 6)
            })
        })
    })
}
fn sprite_present(picture: &emu::RgbImage, shape: [&[u8; 16]; 16], x: usize, top: usize) -> bool {
    sprite_present_flip(picture, shape, x, top, false)
}
pub(crate) fn right_facing_turtle(picture: &emu::RgbImage, pos: usize, route: usize) -> bool {
    (8..=248).contains(&pos)
        && [art::SHELL, art::step()]
            .into_iter()
            .any(|pose| sprite_present(picture, pose, pos - 8, art::shore(pos, route) - 12))
}
fn verify_pixels(
    picture: &emu::RgbImage,
    season: usize,
    pos: usize,
    route: usize,
    bird_at_willow: bool,
    clue: u8,
) -> Result<(), String> {
    verify_pixels_facing(picture, season, pos, route, bird_at_willow, clue, false)
}
fn verify_pixels_facing(
    picture: &emu::RgbImage,
    season: usize,
    pos: usize,
    route: usize,
    bird_at_willow: bool,
    clue: u8,
    flip_x: bool,
) -> Result<(), String> {
    let scene = art::pond(season == 1);
    let top = art::shore(pos, route) - 12;
    let (bx, by): (usize, usize) = if bird_at_willow { (207, 79) } else { (136, 55) };
    let clue_box = match clue {
        1 => Some((126usize, 86usize, art::BUBBLE_CLUE)),
        2 => Some((140usize, 88usize, art::FEATHER_CLUE)),
        3 => Some((202usize, 102usize, art::BUBBLE_CLUE)),
        _ => None,
    };
    let color = |rgb: &[u8; 3], c: [u16; 3]| {
        rgb.iter()
            .zip(c)
            .all(|(&v, n)| ((n * 255 / 31) as u8).abs_diff(v) <= 6)
    };
    // Sprite Y is one scanline below the OAM coordinate. Both cores crop
    // their visible raster against the same BG vertical offset.
    for (i, &cell) in scene.iter().enumerate() {
        let x = i % 256;
        let y = i / 256;
        if (pos - 8..pos + 8).contains(&x) && (top.saturating_sub(2)..top + 19).contains(&y) {
            continue;
        }
        if (bx..bx + 16).contains(&x) && (by.saturating_sub(1)..by + 18).contains(&y) {
            continue;
        }
        if let Some((cx, cy, _)) = clue_box
            && (cx..cx + 8).contains(&x)
            && (cy.saturating_sub(1)..cy + 11).contains(&y)
        {
            continue;
        }
        let pixel = &picture.rgb[i];
        if cell == 0 {
            if ![9, 10]
                .iter()
                .any(|&c| color(pixel, art::PALETTES[season][c]))
            {
                return Err(format!("pond water at {x},{y} is {pixel:?}"));
            }
        } else if !color(pixel, art::PALETTES[season][cell as usize]) {
            return Err(format!("wrong pond color {cell} at {x},{y}, got {pixel:?}"));
        }
    }
    let shell_ok = sprite_present_flip(picture, art::SHELL, pos - 8, top, flip_x);
    if !sprite_present(picture, art::KINGFISHER, bx, by) {
        return Err(format!("kingfisher missing at ({bx},{by})"));
    }
    if let Some((cx, cy, shape)) = clue_box
        && !sprite8_present(picture, shape, cx, cy)
    {
        return Err(format!("visual clue {clue} missing at ({cx},{cy})"));
    }
    if !shell_ok {
        return Err(format!("missing turtle at {pos},{top}"));
    }
    Ok(())
}
pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    let stock = args.iter().any(|a| a == "--model-on");
    let fixture = args.iter().any(|a| a == "--fixture-model");
    if stock && fixture {
        return Err("choose one TURTLE model source".into());
    }
    if args.iter().any(|a| {
        a == "--model-sha256" || (!stock && matches!(a.as_str(), "--model" | "--tokenizer"))
    }) {
        return Err("TURTLE accepts pinned model and tokenizer paths with --model-on".into());
    }
    if stock || fixture {
        return crate::projection::turtle_live::run(repo, args, bench);
    }
    let mut opts = Vec::new();
    let policy_opt = crate::flag_value(args, "--policy").map(|p| format!("POND_POLICY={p}"));
    if let Some(ref p) = policy_opt {
        if !matches!(
            p.as_str(),
            "POND_POLICY=authored" | "POND_POLICY=memory-off" | "POND_POLICY=learned"
        ) {
            return Err("TURTLE --policy expects authored, memory-off or learned".into());
        }
        opts.push(p.as_str());
    }
    let rom = image(repo, &opts)?;
    let hash = sfc::sha256_hex(&rom);
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/turtle.sfc"));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?
        }
        return Ok(format!("Super TURTLE, 32 KiB battery LoROM {hash}"));
    }
    let core = flag_path(args, "--core").ok_or("turtle needs --core")?;
    let mut gait = [false; 2];
    let mut first_water = Vec::new();
    emu::drive_pad_checkpoints(
        &core,
        &rom,
        route,
        &[89, 101, 343, 349, 354],
        0xa0,
        |view| {
            let f = view.frames;
            let frame = view.frame.as_ref().ok_or("missing pond checkpoint frame")?;
            let p = emu::crop_black(frame);
            if matches!(f, 89 | 101) {
                // Weighted stride: f=30 moves +1 (25), cooldown 3 -> f=34 (26), then every 3 frames.
                // At f=89: steps = 1 + (89-31)/3 = 20 -> x = 44 (STEPS=20, 20&4=4 -> step pose).
                // At f=101: steps = 1 + (101-31)/3 = 24 -> x = 48 (STEPS=24, 24&4=0 -> shell pose).
                let x = if f == 89 { 44 } else { 48 };
                let top = art::shore(x, 0) - 12;
                for (i, pose) in [art::SHELL, art::step()].into_iter().enumerate() {
                    gait[i] |= sprite_present(&p, pose, x - 8, top);
                }
                return Ok(());
            }
            let line = match f {
                343 | 354 => "KINGFISHER WATCHES THE REEDS",
                349 => "THE UNSAVED LINE FLOATS AWAY",
                _ => unreachable!(),
            };
            scene_tiles::verify_caption(&p, 20, "SUPER TURTLE   SPRING DAWN")?;
            scene_tiles::verify_caption(&p, 22, line)?;
            verify_pixels(&p, 0, 126, 0, false, 1)?;
            if matches!(f, 343 | 354) {
                let water: Vec<_> = (81..118)
                    .flat_map(|y| p.rgb[y * 256 + 80..y * 256 + 177].iter().copied())
                    .collect();
                if f == 343 {
                    first_water = water;
                    if let Some(path) = flag_path(args, "--capture") {
                        scene_tiles::publish_capture(&p, &path)?;
                    }
                } else if first_water
                    .iter()
                    .zip(water)
                    .filter(|(a, b)| **a != *b)
                    .count()
                    < 12
                {
                    return Err("pond ripples stood still between resting frames".into());
                }
            }
            Ok(())
        },
    )?;
    if gait != [true, true] {
        return Err(format!("walking poses differed: {gait:?}"));
    }
    const AUDIO_PREFIX: u32 = 640;
    let (run, audio) = emu::drive_audio_window(
        &core,
        &rom,
        AUDIO_PREFIX,
        1175 - AUDIO_PREFIX,
        route,
        &[682, 1131, 1160],
    )?;
    let ram = run.wram_prefix(0xa0)?;
    if (ram[0x40], ram[0x42], ram[0x48], ram[0x46], ram[0x50]) != (228, 1, 1, 5, 4) {
        return Err(format!("pond visits disagreed: {:02x?}", &ram[0x40..0x70]));
    }
    for (f, frame) in &audio.views {
        let (s, x, r, line, bird_willow, clue) = match f {
            682 => (0, 230, 0, "FROM THE REEDS TO THE LOG", false, 1),
            1131 => (1, 228, 1, "LAST TIME THROUGH THE REEDS", false, 1),
            1160 => (1, 228, 1, "FROM THE REEDS TO THE LOG", false, 1),
            _ => unreachable!(),
        };
        let p = emu::crop_black(frame);
        scene_tiles::verify_caption(
            &p,
            20,
            if s == 0 {
                "SUPER TURTLE   SPRING DAWN"
            } else {
                "SUPER TURTLE   AUTUMN DAWN"
            },
        )?;
        scene_tiles::verify_caption(&p, 22, line)?;
        verify_pixels(&p, s, x, r, bird_willow, clue)?;
        if *f == 1131
            && let Some(path) = flag_path(args, "--return-capture")
        {
            scene_tiles::publish_capture(&p, &path)?;
        }
    }
    let off = AUDIO_PREFIX as usize;
    let evidence = sound::verify_windows(
        &audio,
        &[
            (650 - off, 670 - off, 0),
            (678 - off, 683 - off, 500),
            (687 - off, 692 - off, 750),
            (1080 - off, 1095 - off, 0),
            (1125 - off, 1130 - off, 750),
            (1135 - off, 1139 - off, 500),
        ],
    )?;
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&audio, &path)?;
    }
    let encounter = verify_encounter_and_policies(repo, &core, &rom)?;
    let trace = image(repo, &["TRACE_STORES=1"])?;
    battery(&core, &rom, &trace)?;
    dive::check(repo, &core, &rom, args)?;
    Ok(format!(
        "Super TURTLE {hash}. Weighted stride, directional Listen, {encounter} Both paths reached the same log, discarded observation stayed out of the journal, four-page journal recovered at each store. Willow dive, drift, both returns and Mode 1 arithmetic probe passed. Two-note calls: {evidence}"
    ))
}

/// Verify the connected scared-flight -> trail -> return-visit -> underwater arc,
/// plus the matched-endpoint policy comparison (authored rules vs memory-off vs learned).
fn verify_encounter_and_policies(
    repo: &Path,
    core: &Path,
    authored_rom: &[u8],
) -> Result<String, String> {
    // Route A (Scare -> feather trail -> scared dive -> settle at willow -> calm dive):
    // Walk straight from x=24 to x=136 on upper reed path without stopping to listen:
    // 112 steps -> 30..=364 (335 frames) reaches x=136 and flushes kingfisher at x=134.
    // Then step left to x=120 (16 steps -> 372..=420), press A at 425 to inspect feather trail.
    // Then walk to willow x=204 (84 steps -> 435..=687), press X at 712 to dive while scared.
    // Surface with B at 722, press A at 732 to settle kingfisher at willow, press X at 760 to dive calm!
    const X_BTN: u16 = 1 << 9;
    let scare_and_return = |f: u32| match f {
        30..=364 => RIGHT,
        372..=420 => LEFT,
        425 => A,
        435..=687 => RIGHT,
        712 => X_BTN,
        722 => B,
        732 => A,
        760 => X_BTN,
        _ => 0,
    };
    emu::drive_pad_checkpoints(
        core,
        authored_rom,
        scare_and_return,
        &[368, 430, 718, 738, 766, 772],
        0xa0,
        |view| {
            let f = view.frames;
            if f == 772 {
                let w = view.wram_prefix(0xa0)?;
                if w[0x96] != 1 || w[0x97] != 3 || w[0x98] != 3 || w[0x99] != 3 || (w[0x9e] & 3) != 3 {
                    return Err(format!(
                        "encounter return state wrong: loc={:02x}/{:02x} cause={:02x}/{:02x} fish={:02x}",
                        w[0x96], w[0x97], w[0x98], w[0x99], w[0x9e]
                    ));
                }
                return Ok(());
            }
            let frame = view.frame.as_ref().ok_or("missing encounter checkpoint frame")?;
            let p = emu::crop_black(frame);
            match f {
                368 => {
                    scene_tiles::verify_caption(&p, 22, "WINGS FLASHED TO THE WILLOW")?;
                    verify_pixels(&p, 0, 136, 0, true, 2)?;
                }
                430 => {
                    scene_tiles::verify_caption(&p, 22, "BLUE FEATHER AND BUBBLES")?;
                    verify_pixels_facing(&p, 0, 120, 0, true, 2, true)?;
                }
                718 => {
                    scene_tiles::verify_caption(&p, 22, "MINNOWS HIDE UNDER THE ROOTS")?;
                }
                738 => {
                    scene_tiles::verify_caption(&p, 22, "IT STAYS  BUBBLES BY THE LOG")?;
                    verify_pixels(&p, 0, 204, 0, true, 3)?;
                }
                766 => {
                    scene_tiles::verify_caption(&p, 22, "SHELTER FOUND  MINNOWS CALM")?;
                }
                _ => unreachable!(),
            }
            Ok(())
        },
    )?;

    // Matched-endpoint policy comparison across authored, memory-off, and learned builds:
    // Both visitors end idle at x=126 on the upper bank with no active shadow (bird calmed/settled).
    // Quiet visitor: stops at x=126 and presses A at f=340 (CALM=1, RUSH=0 -> prior_calm_memory=true).
    // Rushed visitor: rushes past x=134 (scaring bird at f=359 -> RUSH=1), waits through calm recovery
    // (BIRD_TIMER=960 at f=1319 so the bird settles and no shadow remains), steps back to x=126,
    // and presses A at f=1380 (CALM=0, RUSH=1 -> prior_calm_memory=false).
    let quiet_route = |f: u32| match f {
        30..=334 => RIGHT,
        340 => A,
        _ => 0,
    };
    let rushed_route = |f: u32| match f {
        30..=364 => RIGHT,
        1340..=1368 => LEFT, // 10 steps left from 136 -> 126
        1380 => A,
        _ => 0,
    };
    let memory_off_rom = image(repo, &["POND_POLICY=memory-off"])?;
    let learned_rom = image(repo, &["POND_POLICY=learned"])?;
    for (label, rom, expect_quiet, expect_rushed) in [
        ("authored", authored_rom, 0u8, 1u8),
        ("memory-off", memory_off_rom.as_slice(), 1u8, 1u8),
        ("learned", learned_rom.as_slice(), 0u8, 1u8),
    ] {
        let q = emu::drive_pad(core, rom, None, 352, quiet_route)?;
        let r = emu::drive_pad(core, rom, None, 1392, rushed_route)?;
        let qw = q.wram_prefix(0xa0)?;
        let rw = r.wram_prefix(0xa0)?;
        if qw[0x40] != 126
            || rw[0x40] != 126
            || qw[0x42] != 0
            || rw[0x42] != 0
            || qw[0x94] != 0
            || rw[0x94] != 0
            || qw[0x97] == 2
            || rw[0x97] == 2
        {
            return Err(format!(
                "{label} matched endpoint mismatch: quiet=(pos={},route={},stride={},mood={}), rushed=(pos={},route={},stride={},mood={})",
                qw[0x40], qw[0x42], qw[0x94], qw[0x97], rw[0x40], rw[0x42], rw[0x94], rw[0x97]
            ));
        }
        let q_fish = qw[0x9e] & 3;
        let r_fish = rw[0x9e] & 3;
        if (q_fish, r_fish) != (expect_quiet, expect_rushed) {
            return Err(format!(
                "{label} policy mismatch at x=126: expected ({expect_quiet},{expect_rushed}), got ({q_fish},{r_fish})"
            ));
        }
    }
    Ok("scare-trail-return underwater arc and 3-policy matched-endpoint check passed.".into())
}
// The first two native saves from the walk below. For the second visit,
// interrupt the next write immediately after invalidating slot zero.
pub(crate) fn pond_batteries() -> [Vec<u8>; 2] {
    let mut first = vec![0xff; 2048];
    first[..12].copy_from_slice(&[0x54, 1, 1, 1, 0, 0, 0, 254, 254, 255, 255, 255]);
    let mut second = first.clone();
    second[0] = 0;
    second[16..28].copy_from_slice(&[0x54, 1, 2, 3, 1, 0, 0, 253, 252, 254, 255, 255]);
    [first, second]
}

pub(crate) fn battery(core: &Path, rom: &[u8], trace: &[u8]) -> Result<(), String> {
    for (tag, offset) in [(0xa7, 0), (0xd5, 1024), (0xd6, 0)] {
        // Protect even a damaged journal if its committed header survived.
        let mut foreign = vec![0xff; 2048];
        foreign[offset..offset + 2].copy_from_slice(&[tag, 1]);
        let before = foreign.clone();
        let run = emu::drive_battery(
            core,
            rom,
            65,
            |f| match f {
                30 => A,
                40 | 52 => START,
                _ => 0,
            },
            &mut foreign,
        )?;
        let w = run.wram_prefix(0x50)?;
        if before != foreign || w[0x46] != 1 || w[0x48] != 0 {
            return Err(format!("TURTLE rested over foreign journal {tag:x}"));
        }
        let screen = emu::crop_black(run.frame.as_ref().ok_or("missing pond warning")?);
        scene_tiles::verify_caption(&screen, 24, "OTHER GAME SAVE   B UNDO")?;
    }
    let mut save = vec![255; 2048];
    let chord = emu::drive_battery(
        core,
        rom,
        65,
        |f| match f {
            30 => A,
            39..=42 => RIGHT,
            43 => RIGHT | START,
            44..=48 => START,
            54 => START | B,
            _ => 0,
        },
        &mut save,
    )?;
    if save.iter().any(|&b| b != 255) || chord.wram_prefix(0x50)?[0x46] != 0 {
        return Err("TURTLE saved a chord or ignored undo".into());
    }
    let mut prior = [0u8; 4];
    for (day, note) in [(1u8, 1u8), (2, 3), (3, 2), (4, 1), (5, 3)] {
        let walk = |f| match f {
            30..=135 if note != 1 => RIGHT | if note == 3 { DOWN } else { 0 },
            145 => A,
            155 => START,
            _ => 0,
        };
        let before = save.clone();
        let result = emu::drive_battery(core, rom, 170, walk, &mut save)?;
        if day <= 2 {
            let mut fixture = pond_batteries()[usize::from(day - 1)].clone();
            fixture[0] = 0x54;
            if save != fixture {
                return Err(format!("pond exchange fixture differs from native day {day}"));
            }
        }
        let mut current = prior;
        current.rotate_right(1);
        current[0] = note;
        let state = result.wram_prefix(0x70)?;
        if state[0x48] != day || state[0x50..0x54] != current {
            return Err(format!("missing journal day {day}"));
        }
        if day <= 3 {
            let mut observed = before.clone();
            let log = emu::drive_battery(core, trace, 170, walk, &mut observed)?;
            let w = log.wram_prefix(0x71a)?;
            if save != observed || w[0x64] != 26 {
                return Err("journal trace differs from ordinary stores".into());
            }
            let mut cut = before;
            for (i, write) in w[0x700..0x71a].as_chunks::<2>().0.iter().enumerate() {
                cut[write[0] as usize] = write[1];
                let mut mount = cut.clone();
                let read = emu::drive_battery(core, rom, 28, |_| 0, &mut mount)?;
                let w = read.wram_prefix(0x56)?;
                let (rev, entries) = if i == 12 {
                    (day, current)
                } else {
                    (day - 1, prior)
                };
                if mount != cut || w[0x48] != rev || w[0x50..0x54] != entries {
                    return Err(format!("day {day} torn after write {}", i + 1));
                }
            }
        }
        prior = current;
    }
    // With five visits the four remaining notes are clover, willow,
    // reeds and clover. Hold through a wrap and roll into both shoulders.
    const L: u16 = 1 << 10;
    const R: u16 = 1 << 11;
    let browse = |f| match f {
        30 => A,
        38 | 100 => SELECT,
        46..=56 | 92 => L,
        57..=60 => L | R,
        66 | 74 | 82 => R,
        _ => 0,
    };
    for (end, index, label, text) in [
        (43, 0, "PAGE ONE    L NEWER R OLDER", "CLOVER LINED THE LOW PATH"),
        (63, 3, "PAGE FOUR   L NEWER R OLDER", "CLOVER LINED THE LOW PATH"),
        (71, 0, "PAGE ONE    L NEWER R OLDER", "CLOVER LINED THE LOW PATH"),
        (79, 1, "PAGE TWO    L NEWER R OLDER", "A WILLOW BRUSHED THE BANK"),
        (87, 2, "PAGE THREE  L NEWER R OLDER", "WIND BENT THE REEDS"),
        (97, 1, "PAGE TWO    L NEWER R OLDER", "A WILLOW BRUSHED THE BANK"),
        (106, 2, "PAGE THREE  L NEWER R OLDER", "WIND BENT THE REEDS"),
    ] {
        let mut mounted = save.clone();
        let run = emu::drive_battery(core, rom, end, browse, &mut mounted)?;
        let w = run.wram_prefix(0x70)?;
        if mounted != save || w[0x46] != 1 || w[0x6a] != index {
            return Err(format!("journal navigation lost the draft or page at {end}"));
        }
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing journal page")?);
        scene_tiles::verify_caption(&view, 22, text)?;
        scene_tiles::verify_caption(&view, 26, label)?;
    }
    let mut mount = save.clone();
    let discard = emu::drive_battery(
        core,
        rom,
        80,
        |f| match f {
            30 => A,
            35 => B,
            43 => START,
            50 | 58 => SELECT,
            61..=72 => LEFT,
            _ => 0,
        },
        &mut mount,
    )?;
    if mount != save || discard.wram_prefix(0x70)?[0x6a] != 1 {
        return Err("discarded observation reached save or journal page did not turn".into());
    }
    // A damaged newest record must fall back to the previous whole visit.
    let mut damaged = save.clone();
    damaged[3] ^= 1;
    let fallback = emu::drive_battery(core, rom, 28, |_| 0, &mut damaged)?;
    if fallback.wram_prefix(0x54)?[0x48] != 4 {
        return Err("damaged newest visit masked its intact predecessor".into());
    }
    // Day zero follows day 255. Both record inverses remain valid.
    let mut wrapped = save;
    wrapped[2] = 255;
    wrapped[7] = 0;
    wrapped[18] = 0;
    wrapped[23] = 255;
    let newest = emu::drive_battery(core, rom, 28, |_| 0, &mut wrapped)?;
    let w = newest.wram_prefix(0x58)?;
    if w[0x48] != 0 || w[0x56] != 16 || w[0x50..0x54] != wrapped[19..23] {
        return Err("wrapped day zero did not follow day 255".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// EPOCH zero means the audio driver never answered, and the call path
    /// skips a zero epoch. Every advance must step over zero on a wrap.
    #[test]
    fn audio_epoch_advances_skip_zero() {
        let source = include_str!("../../../examples/turtle/turtle.s");
        let wildlife = include_str!("../../../examples/turtle/wildlife.inc");
        for (name, text) in [("turtle.s", source), ("wildlife.inc", wildlife)] {
            assert!(
                !text.contains("inc a:EPOCH"),
                "a bare increment in {name} can wrap EPOCH to zero"
            );
        }
        let advance = "    lda a:EPOCH\n    inc a\n    bne :+\n    inc a\n:\n    sta a:EPOCH\n";
        assert_eq!(wildlife.matches(advance).count(), 1);
    }
}
