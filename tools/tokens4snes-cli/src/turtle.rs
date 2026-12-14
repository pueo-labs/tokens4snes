//! Super TURTLE: a two-route pond and a battery-backed four-visit journal.
use crate::{emu, flag_path, rombuild, scene_tiles, sfc, sound};
use std::{collections::BTreeMap, path::Path};
#[path = "turtle_art.rs"]
mod art;
const MARKER: &[u8] = b"POND-DAWN-ASSETS\0";
const RIGHT: u16 = 1 << 7;
const DOWN: u16 = 1 << 5;
const LEFT: u16 = 1 << 6;
const A: u16 = 1 << 8;
const B: u16 = 1;
const START: u16 = 1 << 3;
const SELECT: u16 = 1 << 2;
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
    let mut defines = opts.to_vec();
    let (dive_ram, staging_bytes, asset_bank) = if opts.contains(&"TURTLE_GAME=1") {
        (0xc800, 12800, 0x8f)
    } else {
        (0x2000, 16384, 0)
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
    if chr.len() > 14336 {
        return Err(format!(
            "pond and lettering exceed tile bank: {}",
            chr.len()
        ));
    }
    rom[at..at + chr.len()].copy_from_slice(&chr);
    dive::install(&mut rom, staging_bytes)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::BoardProfile::Turtle.verify(&rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}
fn route(f: u32) -> u16 {
    match f {
        30..=131 => RIGHT,
        135 => A,
        142 => B,
        147 => A,
        150..=253 => RIGHT,
        258 => DOWN, // Choose the next route while still at the common log.
        260 => A,
        285 => START,
        292..=495 => RIGHT | DOWN,
        502 => A,
        530 => SELECT,
        _ => 0,
    }
}
fn sprite_present(picture: &emu::RgbImage, shape: [&[u8; 16]; 16], x: usize, top: usize) -> bool {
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
) -> Result<(), String> {
    let scene = art::pond(season == 1);
    let top = art::shore(pos, route) - 12;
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
        if season == 1 && (207..223).contains(&x) && (78..97).contains(&y) {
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
    let shell_ok = sprite_present(picture, art::SHELL, pos - 8, top);
    if season == 1 && !sprite_present(picture, art::KINGFISHER, 207, 79) {
        return Err("kingfisher did not return to the willow".into());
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
    let rom = image(repo, &[])?;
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
    let (run, audio) = emu::drive_audio_views(
        &core,
        &rom,
        555,
        route,
        &[89, 97, 138, 144, 149, 267, 511, 540],
    )?;
    let ram = run.wram_prefix(0x70)?;
    if (ram[0x40], ram[0x42], ram[0x48], ram[0x46], ram[0x50]) != (228, 1, 1, 5, 4) {
        return Err(format!("pond visits disagreed: {:02x?}", &ram[0x40..0x70]));
    }
    let mut gait = [false; 2];
    let mut first_water = Vec::new();
    for (f, frame) in &audio.views {
        if matches!(f, 89 | 97) {
            let x = if *f == 89 { 84 } else { 92 };
            let top = art::shore(x, 0) - 12;
            let picture = emu::crop_black(frame);
            for (i, pose) in [art::SHELL, art::step()].into_iter().enumerate() {
                gait[i] |= sprite_present(&picture, pose, x - 8, top);
            }
            continue;
        }
        let (s, x, r, line) = match f {
            138 | 149 => (0, 126, 0, "WIND BENT THE REEDS"),
            144 => (0, 126, 0, "THE UNSAVED LINE FLOATS AWAY"),
            267 => (0, 230, 0, "FROM THE REEDS TO THE LOG"),
            511 => (1, 228, 1, "LAST TIME THROUGH THE REEDS"),
            540 => (1, 228, 1, "FROM THE REEDS TO THE LOG"),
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
        verify_pixels(&p, s, x, r)?;
        if matches!(f, 138 | 149) {
            let water: Vec<_> = (81..118)
                .flat_map(|y| p.rgb[y * 256 + 80..y * 256 + 177].iter().copied())
                .collect();
            if *f == 138 {
                first_water = water;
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
        let name = match f {
            138 => Some("--capture"),
            511 => Some("--return-capture"),
            _ => None,
        };
        if let Some(path) = name.and_then(|n| flag_path(args, n)) {
            scene_tiles::publish_capture(&p, &path)?;
        }
    }
    if gait != [true, true] {
        return Err(format!("walking poses differed: {gait:?}"));
    }
    let evidence = sound::verify_windows(
        &audio,
        &[
            (90, 110, 0),
            (263, 268, 500),
            (272, 277, 750),
            (480, 492, 0),
            (505, 510, 750),
            (515, 519, 500),
        ],
    )?;
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&audio, &path)?;
    }
    let trace = image(repo, &["TRACE_STORES=1"])?;
    battery(&core, &rom, &trace)?;
    dive::check(repo, &core, &rom, args)?;
    Ok(format!(
        "Super TURTLE {hash}. Both paths reached the same log, discarded observation stayed out of the journal, four-page journal recovered at each store. Willow dive, drift, both returns and Mode 1 arithmetic probe passed. Two-note calls: {evidence}"
    ))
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
            30..=80 if note != 1 => RIGHT | if note == 3 { DOWN } else { 0 },
            90 => A,
            100 => START,
            _ => 0,
        };
        let before = save.clone();
        let result = emu::drive_battery(core, rom, 115, walk, &mut save)?;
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
            let log = emu::drive_battery(core, trace, 115, walk, &mut observed)?;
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
        assert!(
            !source.contains("inc a:EPOCH"),
            "a bare increment can wrap EPOCH to zero"
        );
        let advance = "    lda a:EPOCH\n    inc a\n    bne :+\n    inc a\n:\n    sta a:EPOCH\n";
        assert_eq!(source.matches(advance).count(), 2);
    }
}
