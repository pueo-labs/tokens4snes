//! Original Mode 1 scene data for the Cape Orion night watch.
pub(crate) mod receipt;

use crate::{
    rombuild,
    scene_tiles::{lettering, publish_capture, tile_id, verify_caption},
    sfc,
};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language { English, Japanese }

impl Language {
    pub(crate) fn parse(args: &[String]) -> Result<Self,String> {
        match args.iter().position(|s| s == "--language") {
            None => Ok(Self::English),
            Some(i) => match args.get(i+1).map(String::as_str) {
                Some("en") => Ok(Self::English),
                Some("ja") => Ok(Self::Japanese),
                _ => Err("--language requires en or ja".into()),
            }
        }
    }

    pub(crate) fn check(self, frame: &crate::emu::RgbImage, row: usize, text: &str) -> Result<(),String> {
        match self {
            Self::English => verify_caption(frame,row,text),
            Self::Japanese => crate::night_ja::verify(frame,row,text),
        }
    }
}

const MARKER: &[u8] = b"TOKENS4SNES-MIDNIGHT\0";
const WIDTH: usize = 256;
const HEIGHT: usize = 128;

// Five-bit RGB values. The distant headland, lamp and reflected light use
// separate ramps so the player can read the silhouette at native resolution.
const PALETTE: [[u16; 3]; 16] = [
    [2, 3, 7],
    [3, 5, 10],
    [4, 7, 13],
    [6, 9, 15],
    [9, 12, 17],
    [15, 15, 19],
    [20, 18, 20],
    [3, 6, 10],
    [5, 10, 13],
    [8, 14, 16],
    [2, 4, 6],
    [8, 8, 11],
    [13, 12, 13],
    [18, 16, 16],
    [25, 20, 13],
    [30, 26, 17],
];

struct Shore {
    pixels: Vec<u8>,
}

impl Shore {
    fn dot(&mut self, x: i32, y: i32, color: u8) {
        if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
            self.pixels[y as usize * WIDTH + x as usize] = color;
        }
    }

    fn span(&mut self, left: i32, right: i32, y: i32, color: u8) {
        for x in left..=right {
            self.dot(x, y, color);
        }
    }

    fn paint() -> Self {
        let mut sky = Self {
            pixels: vec![0; WIDTH * HEIGHT],
        };
        for y in 0..128 {
            let color = match y {
                0..=19 => 1,
                20..=42 => 2,
                43..=59 => 3,
                60..=71 => 4,
                72..=75 => 5,
                76..=85 => 9,
                86..=102 => 8,
                _ => 7,
            };
            sky.span(0, 255, y, color);
        }
        for (x, y) in [
            (9, 17),
            (26, 37),
            (41, 10),
            (55, 24),
            (84, 32),
            (103, 8),
            (117, 46),
            (132, 18),
            (148, 9),
            (164, 39),
            (190, 12),
            (208, 30),
            (232, 6),
            (245, 40),
        ] {
            sky.dot(x, y, 6);
        }
        // A sliver of moon, just above the distant coast.
        for y in -7_i32..=7 {
            for x in -7_i32..=7 {
                if x * x + y * y <= 49 && (x - 3) * (x - 3) + (y + 2) * (y + 2) > 43 {
                    sky.dot(183 + x, 38 + y, 13);
                }
            }
        }
        for x in 102_i32..256 {
            let ridge = 75 - (12 - (x - 160).abs() / 3).max(0) - (7 - (x - 231).abs() / 4).max(0);
            for y in ridge..76 {
                sky.dot(x, y, 7);
            }
        }
        // Short wind lines widen toward the foreground.
        let mut state = 19_u32;
        for y in 79..126 {
            for _ in 0..4 {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let x = (state >> 24) as i32;
                sky.span(x, x + 1 + (y - 76) / 9, y, if y < 99 { 4 } else { 8 });
            }
            if y % 3 == 0 {
                let x = 179 + (state % 11) as i32;
                sky.span(x, x + 1 + (y - 76) / 8, y, if y < 93 { 6 } else { 9 });
            }
        }
        // The island runs down to the breakwater and disappears into surf.
        for x in 0..147 {
            let rim = if x < 42 {
                84 - x / 9
            } else if x < 82 {
                79 + (x - 42) / 12
            } else {
                82 + (x - 82) / 2
            };
            for y in rim..128 {
                let c = if y == rim {
                    12
                } else if y < rim + 3 {
                    11
                } else {
                    10
                };
                sky.dot(x, y, c);
            }
        }
        for y in 36..82 {
            let half = 4 + (y - 36) / 10;
            sky.span(52 - half, 52 + half, y, 11);
            sky.span(
                53 - half,
                53,
                y,
                if (52..60).contains(&y) { 11 } else { 13 },
            );
            sky.span(
                54,
                51 + half,
                y,
                if (52..60).contains(&y) { 10 } else { 12 },
            );
        }
        for y in 29..35 {
            sky.span(47, 57, y, 10);
            if (30..34).contains(&y) {
                sky.span(48, 51, y, 15);
                sky.span(53, 56, y, 14);
            }
        }
        for y in 25..29 {
            sky.span(52 - (y - 25) * 2, 52 + (y - 25) * 2, y, 11);
        }
        sky.dot(52, 23, 14);
        sky.span(45, 59, 35, 10);
        sky.span(45, 59, 36, 12);
        for y in [44, 65, 76] {
            sky.span(51, 52, y, 10);
            sky.span(51, 52, y + 1, 10);
        }
        for y in 68..81 {
            sky.span(60, 79, y, 11);
        }
        for y in 63..69 {
            sky.span(59 + (68 - y), 81 - (68 - y), y, 10);
        }
        sky.span(68, 70, 72, 14);
        sky.span(68, 70, 73, 14);
        for x in 84..111 {
            sky.dot(x, 84 + (x - 84) / 4, 12);
        }
        sky
    }

    fn tiles(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        let mut ids = BTreeMap::new();
        let empty = [0u8; 32];
        ids.insert(empty, 0u16);
        let mut bytes = empty.to_vec();
        let mut map = vec![0u8; 2048];
        for ty in 0..HEIGHT / 8 {
            for tx in 0..WIDTH / 8 {
                let id = tile_id(
                    &mut ids,
                    &mut bytes,
                    |x, y| self.pixels[y * WIDTH + x],
                    tx,
                    ty,
                );
                let offset = (ty * 32 + tx) * 2;
                map[offset..offset + 2].copy_from_slice(&(0x0400 | id).to_le_bytes());
            }
        }
        if bytes.len() > 8192 {
            return Err("night landscape exceeds its tile reservation".into());
        }
        Ok((map, bytes))
    }
}

fn beam_pixel(phase: usize, x: usize, y: usize) -> u8 {
    if !(58..202).contains(&x) || y >= 64 {
        return 0;
    }
    let distance = x as i32 - 57;
    let center = 31 + distance * [-14, -5, 6, 18][phase] / 144;
    let spread = 1 + distance / 48;
    let offset = (y as i32 - center).abs();
    if offset > spread
        || (offset == spread && (x + y).is_multiple_of(2))
        || (distance > 96 && (x + 2 * y).is_multiple_of(3))
    {
        0
    } else if distance < 40 && offset < spread {
        6
    } else {
        4
    }
}

// Two distant gulls hold position in the onshore wind. The four silhouettes
// share the resident sweep maps, with the trailing bird a wingbeat behind.
fn sky_pixel(phase: usize, x: usize, y: usize) -> u8 {
    const WINGS: [[u8; 3]; 4] = [
        [0b1000001, 0b0100010, 0b0011100],
        [0, 0b1100011, 0b0011100],
        [0, 0b0011100, 0b1100011],
        [0b0011100, 0b0100010, 0b1000001],
    ];
    if (207..231).contains(&x) && (48..60).contains(&y) {
        let drift = [0, 1, 2, 2][phase];
        let lift = [0, 0, 1, 1][phase];
        let birds = [(207 + drift, 54 - lift, phase, 11),
                     (219 + drift, 50 - lift, (phase + 3) % 4, 4)];
        for (left, top, beat, ink) in birds {
            if (left..left + 7).contains(&x) && (top..top + 3).contains(&y)
                && WINGS[beat][y - top] & (0x40 >> (x - left)) != 0
            {
                return ink;
            }
        }
    }
    beam_pixel(phase, x, y)
}

fn beam_assets() -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut maps = Vec::new();
    let mut tiles = vec![0; 32];
    let mut ids = BTreeMap::from([([0u8; 32], 0u16)]);
    for phase in 0..4 {
        for ty in 0..8 {
            for tx in 0..32 {
                let id = tile_id(&mut ids, &mut tiles, |x, y| sky_pixel(phase, x, y), tx, ty);
                maps.extend_from_slice(&(0x2400 | id).to_le_bytes());
            }
        }
    }
    if tiles.len() > 4096 {
        return Err(format!("beam requires {} tile bytes", tiles.len()));
    }
    Ok((maps, tiles))
}

pub(crate) fn scene_bank(
    repo: &Path,
    tokenizer: Option<&crate::ref_model::Tokenizer>,
    language: Language,
) -> Result<Vec<u8>, String> {
    scene_image(repo, tokenizer, language, &[])
}

pub(crate) fn scene_image(
    repo: &Path,
    tokenizer: Option<&crate::ref_model::Tokenizer>,
    language: Language,
    diagnostics: &[&str],
) -> Result<Vec<u8>, String> {
    let mut defines = diagnostics.to_vec();
    if tokenizer.is_some() { defines.push("LIVE_NIGHT"); }
    let (font_bytes, include) = match language {
        Language::English => (480, None),
        Language::Japanese => {
            defines.push("NIGHT_JA");
            (crate::night_ja::FONT_BYTES, Some(crate::night_ja::assembler()?))
        }
    };
    let mut rom = rombuild::diagnostic_with_include(repo, "midnight.s", &defines, MARKER,
        include.as_deref().map(|text| ("night_ja.inc", text)))?;
    if let Some(tok) = tokenizer {
        crate::sound::install(repo, &mut rom)?;
        crate::padbench::install_piece_tiles(&mut rom, tok, |ch| if ch == '.' { 29 } else { 28 })?;
    }
    let at = rom
        .windows(MARKER.len())
        .position(|s| s == MARKER)
        .ok_or("missing night assets")?
        + MARKER.len();
    let dst = rom
        .get_mut(at..at + 64 + 2048 + 8192 + font_bytes + 4096 + 2048)
        .ok_or("night assets exceed bank")?;
    let (colors, rest) = dst.split_at_mut(64);
    let rgb = |[r, g, b]: [u16; 3]| r | g << 5 | b << 10;
    for (i, c) in [(0, PALETTE[0]), (1, [29, 27, 22]), (5, [29, 21, 10])]
        .into_iter()
        .chain(PALETTE.into_iter().enumerate().map(|(i, c)| (16 + i, c)))
    {
        colors[2 * i..2 * i + 2].copy_from_slice(&rgb(c).to_le_bytes());
    }
    let (map, tiles) = Shore::paint().tiles()?;
    rest[..2048].copy_from_slice(&map);
    rest[2048..2048 + tiles.len()].copy_from_slice(&tiles);
    let font = &mut rest[2048 + 8192..];
    for (id, glyph) in lettering().iter().enumerate() {
        font[id * 16..id * 16 + 16].copy_from_slice(glyph);
    }
    for (y, bits) in [0x80, 0xc0, 0xe0, 0xc0, 0x80].into_iter().enumerate() {
        font[27 * 16 + y * 2] = bits;
    }
    for (y, bits) in [0x70, 0x88, 0x08, 0x10, 0x20, 0, 0x20]
        .into_iter()
        .enumerate()
    {
        font[28 * 16 + y * 2] = bits;
    }
    font[29 * 16 + 10] = 0x60;
    font[29 * 16 + 12] = 0x60;
    if language == Language::Japanese { crate::night_ja::install(font); }
    let (beam_maps, beam_tiles) = beam_assets()?;
    font[font_bytes..font_bytes + beam_tiles.len()].copy_from_slice(&beam_tiles);
    font[font_bytes + 4096..].copy_from_slice(&beam_maps);
    sfc::fix_lorom_checksum(&mut rom)?;
    if tokenizer.is_none() {
        sfc::preflight(&rom)?;
        sfc::midnight_board(&rom, sfc::MidnightBoard::Tape)?;
    }
    Ok(rom)
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let language = Language::parse(args)?;
    let live = args.iter().any(|s| s == "--model-on");
    let name = if live {
        "bounded live radio"
    } else {
        "authored night watch"
    };
    let fast = args.iter().any(|s| s == "--fastrom");
    if (fast || args.iter().any(|s| s == "--cutoffs")) && !live {
        return Err("receiver options --fastrom and --cutoffs require --model-on".into());
    }
    crate::attnbench::cutoffs(args)?;
    let default = if fast {
        "build/midnight-live-fast.sfc"
    } else if live {
        "build/midnight-live.sfc"
    } else {
        "build/midnight.sfc"
    };
    let path = crate::flag_path(args, "--out").unwrap_or_else(|| match language {
        Language::English => repo.join(default),
        Language::Japanese => repo.join(default.replace(".sfc","-ja.sfc")),
    });
    if path.extension().and_then(|s| s.to_str()) != Some("sfc") {
        return Err("expected .sfc output".into());
    }
    if args.iter().any(|s| s == "--dry-run") {
        return Ok(format!("dry-run {name} -> {}", path.display()));
    }
    let rom = if live {
        crate::projection::night_image(repo, args)?
    } else {
        scene_bank(repo, None, language)?
    };
    rombuild::publish_file(&path, &rom, args.iter().any(|a| a == "--force"))?;
    Ok(format!(
        "{}: {name}, {} bytes, SHA-256 {}",
        path.display(),
        rom.len(),
        sfc::sha256_hex(&rom)
    ))
}

pub(crate) fn replay(frame: u32) -> u16 {
    match frame {
        10..=14 | 40..=44 | 55..=59 | 75..=79 | 90..=94 | 105..=109 | 135..=139 | 160..=164 => {
            1 << 8
        }
        25..=29 | 120..=124 => 1 << 5,
        150..=154 | 170..=174 => 1,
        _ => 0,
    }
}

pub(crate) fn verify(repo: &Path, core: &Path, language: Language, capture: Option<&Path>) -> Result<String, String> {
    let rom = scene_bank(repo, None, language)?;
    for (frames, page, clue, row, title) in [
        (7, 0, 0, 17, "MIDNIGHT SIGNAL"),
        (20, 1, 0, 16, "CAPE ORION"),
        (48, 2, 1, 17, "THREE PULSES ON AN OLD TAPE"),
        (65, 3, 1, 17, "CORRECTION FILED"),
        (113, 2, 0, 17, "THE VOICE STAMP PREDATES YOU"),
        (145, 4, 0, 17, "RAW ENTRY KEPT"),
        (180, 0, 0, 17, "MIDNIGHT SIGNAL"),
    ] {
        let run = crate::emu::drive(core, &rom, None, frames, false, Some(replay))?;
        if run.wram.get(0x1540) != Some(&page) || run.wram.get(0x1544) != Some(&clue) {
            return Err(format!(
                "night watch progression differs at frame {frames}: {:?}",
                run.wram.get(0x1540..0x1546)
            ));
        }
        let frame = crate::emu::crop_black(run.frame.as_ref().ok_or("missing night watch frame")?);
        if (frame.width, frame.height) != (256, 224) {
            return Err(format!(
                "night watch picture {} by {}",
                frame.width, frame.height
            ));
        }
        verify_beam(&frame, run.wram[0x3310])?;
        language.check(&frame, row, title)?;
        if frames == 48
            && let Some(path) = capture
        {
            publish_capture(&frame, path)?;
        }
    }
    for (frames, row, text) in [
        (7, 22, "MODEL OFF   ARCHIVE REEL"),
        (46, 19, "X  HEAR THE ARCHIVE"),
        (54, 19, "TAPE  THREE BELLS THEN HOME"),
        (65, 17, "CORRECTION FILED"),
        (119, 19, "TAPE  I KEPT THE LAMP LIT"),
        (145, 17, "RAW ENTRY KEPT"),
    ] {
        let run = crate::emu::drive(
            core,
            &rom,
            None,
            frames,
            false,
            Some(|f| {
                if (47..52).contains(&f) || (111..117).contains(&f) {
                    1 << 9
                } else {
                    replay(f)
                }
            }),
        )?;
        let frame = crate::emu::crop_black(run.frame.as_ref().ok_or("missing archive reel")?);
        language.check(&frame, row, text)?;
    }
    let diagnostic = scene_image(repo, None, language, &["CUT_LOG"])?;
    verify_battery(core, &rom, language, Some(&diagnostic))?;
    receipt::check_writer(repo, core, language)?;
    Ok(format!(
        "Midnight Signal {}: both authored clues and endings, Back, replay, rendered text and all 32768 shore pixels matched; battery log survived reboot and all 96 interrupted stores",
        sfc::sha256_hex(&rom)
    ))
}

// Reading the day crew's reply is optional and must leave the entire save intact.
fn verify_callback(core: &Path, rom: &[u8], language: Language, saved: &[u8], entry: Option<u8>, tape_mode: bool) -> Result<(), String> {
    const CALLS: [[&str; 2]; 4] = [
        ["WE MOVED THE CHART DATE", "THAT VOICE WAS LAST WINTER"],
        ["CHANNEL MARKED AS OLD TAPE", "THE NIGHT BOAT CAN USE IT"],
        ["WE PLAYED THE VOICE FOR MIRA", "SHE KNEW WHO WAS ON WATCH"],
        ["WE SLOWED YOUR TAPE BY HALF", "A BREATH AFTER PULSE THREE"],
    ];
    let hint = if entry.is_some() { "X  ANSWER THE DAY WATCH" } else { "" };
    let answer = entry.map_or(["", ""], |code| CALLS[usize::from(code)]);
    for (at, [top, bottom]) in [(20, [hint, ""]), (40, answer), (70, [hint, ""])] {
        let mut battery = saved.to_vec();
        let run = crate::emu::drive_battery(core, rom, at, |f| match f {
            // The first pad read is at field 4. A button already down then is held from power-on.
            4..=8 if tape_mode => 1 << 1,
            10..=14 | 58..=62 => 1 << 8,
            26..=38 => 1 << 9,
            48..=52 => 1,
            _ => 0,
        }, &mut battery)?;
        if battery != saved || run.wram[0x1540..0x1546] != [1, 0, 0, 0, 0, 0] {
            return Err(format!("day-watch callback changed the filing or current investigation at frame {at}"));
        }
        let screen = crate::emu::crop_black(run.frame.as_ref().ok_or("missing next-night watch")?);
        // The relay line and the reply are separate blocks with blank rows
        // between them, and the footer stays inside the safe columns.
        language.check(&screen, 17, "A DEAD RELAY IS ON THE AIR")?;
        language.check(&screen, 18, "")?;
        language.check(&screen, 19, top)?;
        language.check(&screen, 20, bottom)?;
        language.check(&screen, 21, "")?;
        language.check(&screen, 26, "PAD  TUNE  A  LOG  B  BACK")?;
    }
    Ok(())
}

pub(crate) fn verify_battery(
    core: &Path,
    rom: &[u8],
    language: Language,
    cut_rom: Option<&[u8]>,
) -> Result<(), String> {
    let marker = b"MIDNIGHT-CUT-BYTE\0";
    let cut_image = cut_rom
        .map(|image| {
            let mut offsets = image
                .windows(marker.len())
                .enumerate()
                .filter(|(_, w)| *w == marker);
            let (at, _) = offsets.next().ok_or("missing save interruption index")?;
            if offsets.next().is_some() {
                return Err("ambiguous save interruption index");
            }
            Ok((image, at + marker.len()))
        })
        .transpose()?;
    let mut save = vec![0xff; 32768];
    verify_callback(core, rom, language, &save, None, false)?;
    let read = |snapshot: &[u8], rows: &[&str]| -> Result<(), String> {
        let mut battery = snapshot.to_vec();
        let run = crate::emu::drive_battery(
            core,
            rom,
            25,
            |f| if (10..15).contains(&f) { 1 << 2 } else { 0 },
            &mut battery,
        )?;
        if battery != snapshot {
            return Err("opening the logbook changed the battery".into());
        }
        let frame = crate::emu::crop_black(run.frame.as_ref().ok_or("missing logbook")?);
        language.check(&frame, 16, "PAST NIGHTS")?;
        language.check(&frame, 26, "A OR B  RETURN TO TITLE")?;
        for i in 0..4 {
            language.check(&frame, 18 + i * 2, rows.get(i).copied().unwrap_or(""))?;
        }
        Ok(())
    };
    let first = "THREE PULSES  CORRECTED";
    let second = "VOICE STAMP   KEPT RAW";
    read(&save, &["NO NIGHTS FILED"])?;
    let before = save.clone();
    crate::emu::drive_battery(core, rom, 65, replay, &mut save)?;
    read(&save, &[first])?;
    let mut once = save.clone();
    save.copy_from_slice(&before);
    crate::emu::drive_battery(core, rom, 145, replay, &mut save)?;
    read(&save, &[second, first])?;
    verify_callback(core, rom, language, &save, Some(2), false)?;
    let mut damaged = save.clone();
    damaged[16] ^= 1;
    verify_callback(core, rom, language, &damaged, Some(1), false)?;
    damaged[0] ^= 1;
    verify_callback(core, rom, language, &damaged, None, false)?;
    if save[32..] != before[32..] || save[..16] != once[..16] {
        return Err("filing touched bytes outside the destination slot".into());
    }
    // Replay the write ordering on an occupied slot. Reset after each byte,
    // including each half of the final commit marker.
    let mut three = save.clone();
    crate::emu::drive_battery(core, rom, 65, replay, &mut three)?;
    let check_cuts = |old: &[u8],
                      new: &[u8],
                      slot: usize,
                      prior: &[&str],
                      next: &[&str],
                      buttons: fn(u32) -> u16| {
        let mut torn = old.to_vec();
        for (step, word_byte) in [0, 1, 2, 3, 8, 9, 4, 5, 10, 11, 6, 7, 12, 13, 0, 1]
            .into_iter()
            .enumerate()
        {
            let off = slot + word_byte;
            torn[off] = if step < 2 { 0 } else { new[off] };
            if let Some((image, index)) = cut_image {
                let mut candidate = image.to_vec();
                let cut = (step + 1) as u8;
                candidate[index] = cut;
                sfc::fix_lorom_checksum(&mut candidate)?;
                let mut observed = old.to_vec();
                let run = crate::emu::drive_battery(core, &candidate, 125, buttons, &mut observed)?;
                if run.wram[0x156a] != cut || observed != torn {
                    return Err(format!(
                        "save interruption at byte {cut} differs from the journal contract"
                    ));
                }
                read(&observed, if step < 15 { prior } else { next })?;
            } else {
                read(&torn, if step < 15 { prior } else { next })?;
            }
        }
        if torn != new {
            return Err("filing changed battery bytes outside the modeled stores".to_string());
        }
        Ok(())
    };
    check_cuts(
        &before,
        &once,
        0,
        &["NO NIGHTS FILED"],
        &[first],
        filing_buttons::<true, false, false>,
    )?;
    check_cuts(
        &once,
        &save,
        16,
        &[first],
        &[second, first],
        filing_buttons::<false, true, false>,
    )?;
    check_cuts(
        &save,
        &three,
        0,
        &[second, first],
        &[first, second, first],
        filing_buttons::<true, false, false>,
    )?;
    let mut four = three.clone();
    crate::emu::drive_battery(core, rom, 65, replay, &mut four)?;
    let full = [first, first, second, first];
    check_cuts(
        &three,
        &four,
        16,
        &[first, second, first],
        &full,
        filing_buttons::<true, false, false>,
    )?;
    let mut five = four.clone();
    let raw = filing_buttons::<false, true, false>;
    crate::emu::drive_battery(core, rom, 125, raw, &mut five)?;
    check_cuts(&four, &five, 0, &full, &[second, first, first, second], raw)?;
    // A valid generation immediately before wrap must still be the predecessor.
    once[2..4].copy_from_slice(&u16::MAX.to_le_bytes());
    once[8..10].copy_from_slice(&0u16.to_le_bytes());
    let mut wrapped = once.clone();
    crate::emu::drive_battery(core, rom, 65, replay, &mut wrapped)?;
    if wrapped[18..20] != [0; 2] {
        return Err("log generation failed to wrap".into());
    }
    check_cuts(
        &once,
        &wrapped,
        16,
        &[first],
        &[first, first],
        filing_buttons::<true, false, false>,
    )?;
    for offset in 16..30 {
        let mut damaged = save.clone();
        damaged[offset] ^= 1;
        read(&damaged, &[first])?;
    }
    Ok(())
}

pub(crate) fn verify_beam(frame: &crate::emu::RgbImage, tick: u8) -> Result<u8, String> {
    let shore = Shore::paint();
    if frame.width != WIDTH as u32 || frame.height < HEIGHT as u32 {
        return Err("incomplete night watch picture".into());
    }
    let mut mismatch = 0;
    for field in [tick, tick.wrapping_sub(1)] {
        let step = (field >> 4) & 7;
        let phase = step.min(7 - step);
        let matches = shore.pixels.iter().enumerate().all(|(i, &background)| {
            let beam = sky_pixel(phase as usize, i % WIDTH, i / WIDTH);
            let color = if beam == 0 { background } else { beam };
            let expected = PALETTE[color as usize].map(|c| (c * 255 / 31) as u8);
            mismatch = i;
            frame.rgb[i]
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 8)
        });
        if matches {
            return Ok(phase);
        }
    }
    Err(format!(
        "shore differs at {},{} with beam tick {tick}",
        mismatch % WIDTH,
        mismatch / WIDTH
    ))
}

pub(crate) fn listen_buttons(frame: u32) -> u16 {
    match frame {
        10..=14 | 30..=34 => 1 << 8,
        55..=59 => 1 << 9,
        _ => 0,
    }
}

// Replay the same edges on both cartridges. A simultaneous direction and
// confirm selects the row. Only the later, separate A edge may file it.
pub(crate) fn filing_buttons<const PULSES: bool, const RAW: bool, const TAPE: bool>(frame: u32) -> u16 {
    match frame {
        // The first pad read is at field 4. A button already down then is held from power-on.
        4..=8 if TAPE => 1 << 1,
        20..=24 if PULSES => 1 << 5,
        80..=86 if RAW => (1 << 5) | (1 << 8),
        105..=113 => (1 << 8) | (1 << 1), // File even when Y is pressed on the same edge.
        _ => listen_buttons(frame),
    }
}

pub(crate) fn verify_filing_routes(repo: &Path, core: &Path, live: &[u8], language: Language) -> Result<(), String> {
    let archive = scene_bank(repo, None, language)?;
    let english = if language == Language::Japanese {
        Some(scene_bank(repo, None, Language::English)?)
    } else {
        None
    };
    type Buttons = fn(u32) -> u16;
    let routes: [(Buttons, Buttons, u8, u8); 4] = [
        (
            filing_buttons::<false, false, false>,
            filing_buttons::<false, false, true>,
            0,
            0,
        ),
        (
            filing_buttons::<false, true, false>,
            filing_buttons::<false, true, true>,
            0,
            1,
        ),
        (
            filing_buttons::<true, false, false>,
            filing_buttons::<true, false, true>,
            1,
            0,
        ),
        (
            filing_buttons::<true, true, false>,
            filing_buttons::<true, true, true>,
            1,
            1,
        ),
    ];
    for (frames, label) in [
        (3, "MODEL ON   Y  SWITCH TO TAPE"),
        (12, "MODEL OFF  Y  SWITCH TO LIVE"),
        (24, "MODEL ON   Y  SWITCH TO TAPE"),
    ] {
        let title = crate::emu::drive(
            core,
            live,
            None,
            frames,
            false,
            Some(|f| {
                if (4..=12).contains(&f) || (18..=24).contains(&f) {
                    1 << 1
                } else {
                    0
                }
            }),
        )?;
        let frame = crate::emu::crop_black(title.frame.as_ref().ok_or("missing receiver mode")?);
        language.check(&frame, 22, label)?;
    }
    for (buttons, tape_buttons, clue, pick) in routes {
        let mut saved = None;
        let cases = [
            (archive.as_slice(), false, buttons, language),
            (live, false, tape_buttons, language),
            (live, true, buttons, language),
        ];
        for (rom, live_mode, replay, language) in cases.into_iter().chain(
            english.as_deref().map(|rom| (rom, false, buttons, Language::English))
        ) {
            let mut battery = vec![0xff; 32768];
            let selected = crate::emu::drive_battery(core, rom, 95, replay, &mut battery)?;
            let frame =
                crate::emu::crop_black(selected.frame.as_ref().ok_or("missing filing choice")?);
            let label = match (live_mode, clue) {
                (true, _) => "RECEIVING  B SKIP",
                (false, 0) => "TAPE  I KEPT THE LAMP LIT",
                _ => "TAPE  THREE BELLS THEN HOME",
            };
            language.check(&frame, 19, label)?;
            // Receiving offers the lamp challenge and B skips; otherwise B backs out.
            language.check(&frame, 20, if live_mode { "Y  LOW HIGH LOW HIGH  LAMP" } else { "" })?;
            language.check(&frame, 26, if live_mode { "PAD  PICK  A  FILE  B  SKIP" } else { "PAD  PICK  A  FILE  B  BACK" })?;
            for (row, visible) in [(22, pick == 0), (24, pick == 1)] {
                if (frame.rgb[(row * 8) * WIDTH + 16][0] > 160) != visible {
                    return Err(format!(
                        "wrong filing cursor, clue {clue}, row {row}, live {live_mode}"
                    ));
                }
            }
            if battery.iter().any(|&b| b != 0xff) {
                return Err("selection alone filed a night".into());
            }
            let filed = crate::emu::drive_battery(core, rom, 125, replay, &mut battery)?;
            let frame = crate::emu::crop_black(filed.frame.as_ref().ok_or("missing filed entry")?);
            language.check(
                &frame,
                17,
                if pick == 0 {
                    "CORRECTION FILED"
                } else {
                    "RAW ENTRY KEPT"
                },
            )?;
            language.check(&frame, 26, "A OR B  ANOTHER NIGHT")?;
            if filed.wram[0x1540..0x1546] != [3 + pick, 0, 0, 0, clue, 0]
                || battery[..8] != [0x4e, 0x4c, 1, 0, 1, 0, clue | pick << 1, 0]
                || (live_mode && filed.wram[0x3306] != 0)
            {
                return Err(format!(
                    "wrong filing state, clue {clue}, pick {pick}, live {live_mode}"
                ));
            }
            if !live_mode && std::ptr::eq(rom, live) && filed.wram[0x33c0] != 0 {
                return Err("archive mode started the live receiver".into());
            }
            verify_callback(core, rom, language, &battery, Some(clue | pick << 1), !live_mode && std::ptr::eq(rom, live))?;
            if let Some(expected) = &saved {
                if expected != &battery {
                    return Err("filed battery image differs between editions or receiver modes".into());
                }
            } else {
                saved = Some(battery);
            }
        }
    }
    Ok(())
}

/// File the completed checkpoint line on the controller, then boot from its
/// SRAM. A forged token must never index a tile table outside the vocabulary.
pub(crate) fn verify_saved_broadcast(
    repo: &Path,
    core: &Path,
    rom: &[u8],
    language: Language,
    ready: u32,
    ids: &[usize],
    shown: &str,
) -> Result<(), String> {
    let mut save = vec![0xff; 32768];
    crate::emu::drive_battery(
        core,
        rom,
        ready + 40,
        |frame| {
            if (ready + 10..ready + 20).contains(&frame) {
                1 << 8
            } else {
                listen_buttons(frame)
            }
        },
        &mut save,
    )?;
    if save[..8] != [0x4e, 0x4c, 1, 0, 1, 0, 0, 0] {
        return Err("finished receiver did not file its authored clue".into());
    }
    let reopen = |battery: &[u8], row: usize, expected: &str| -> Result<(), String> {
        let mut image = battery.to_vec();
        let run = crate::emu::drive_battery(
            core,
            rom,
            25,
            |f| if (10..15).contains(&f) { 1 << 2 } else { 0 },
            &mut image,
        )?;
        if image != battery {
            return Err("reading a broadcast changed the battery".into());
        }
        let frame = crate::emu::crop_black(run.frame.as_ref().ok_or("missing broadcast log")?);
        language.check(&frame, row, expected)
    };
    if shown.trim().is_empty() {
        if save[32..].iter().any(|&b| b != 255) {
            return Err("empty reception created a saved broadcast".into());
        }
        return reopen(&save, 19, "");
    }
    let mut record = [0xff; 32];
    let words = [0x5242, 1, 1, 0, 0, ids.len() as u16];
    for (pair, word) in record[..12].as_chunks_mut::<2>().0.iter_mut().zip(words) {
        *pair = word.to_le_bytes();
    }
    record[12..28].fill(0);
    for (pair, &id) in record[12..28].as_chunks_mut::<2>().0.iter_mut().zip(ids) {
        *pair = (id as u16).to_le_bytes();
    }
    let crc = crate::ref_model::crc16_ccitt(&record[2..28], 0xffff);
    record[28..30].copy_from_slice(&crc.to_le_bytes());
    if save[64..96] != record || save[32..64].iter().chain(&save[96..]).any(|&b| b != 255) {
        return Err(format!(
            "filed token record differs: {:02x?}",
            &save[64..96]
        ));
    }
    receipt::parse(&save,ids.len())?.compare(ids)?;
    let caption = format!("LIVE {shown}");
    reopen(&save, 19, &caption)?;
    verify_broadcast_cuts(
        repo,
        core,
        rom,
        language,
        &save,
        &record,
        |battery, lines| {
            reopen(battery, 19, if lines[0] { &caption } else { "" })?;
            reopen(battery, 21, if lines[1] { &caption } else { "" })
        },
    )?;
    // Invalid metadata with a matching CRC exercises each semantic check.
    for (offset, word) in [
        (2, 2u16),
        (4, 9),
        (6, 1),
        (8, 13),
        (10, 0),
        (10, 9),
        (12, 512),
    ] {
        let mut bad = save.clone();
        bad[64 + offset..66 + offset].copy_from_slice(&word.to_le_bytes());
        let crc = crate::ref_model::crc16_ccitt(&bad[66..92], 0xffff);
        bad[92..94].copy_from_slice(&crc.to_le_bytes());
        reopen(&bad, 19, "")?;
    }
    let mut bad_crc = save.clone();
    bad_crc[92] ^= 1;
    reopen(&bad_crc, 19, "")?;
    for older in 1..=4 {
        crate::emu::drive_battery(core, rom, 65, replay, &mut save)?;
        let row = 19 + 2 * older.min(3);
        reopen(&save, row, if older < 4 { &caption } else { "" })?;
    }
    Ok(())
}

// Overwrite an old broadcast ring slot while filing a second night. Stop the
// actual writer after each byte and boot the ordinary live cart from that SRAM.
fn verify_broadcast_cuts(
    repo: &Path,
    core: &Path,
    live: &[u8],
    language: Language,
    once: &[u8],
    record: &[u8; 32],
    reopen: impl Fn(&[u8], [bool; 2]) -> Result<(), String>,
) -> Result<(), String> {
    let mut diagnostic = scene_image(repo, None, language, &["CUT_LOG", "CUT_AIR"])?;
    let marker = |name: &[u8]| {
        diagnostic
            .windows(name.len())
            .position(|w| w == name)
            .map(|p| p + name.len())
            .ok_or("missing interrupted broadcast fixture")
    };
    let fixture = marker(b"MIDNIGHT-CUT-AIR\0")?;
    let cut_index = marker(b"MIDNIGHT-CUT-BYTE\0")?;
    diagnostic[fixture..fixture + 18].copy_from_slice(&record[10..28]);
    let mut before = once.to_vec();
    // A stale record with the same ring index must lose its commit marker first.
    let slot = 96;
    before[slot..slot + 32].copy_from_slice(record);
    let mut expected = before.clone();
    let mut second = *record;
    second[4..6].copy_from_slice(&2u16.to_le_bytes());
    let crc = crate::ref_model::crc16_ccitt(&second[2..28], 0xffff);
    second[28..30].copy_from_slice(&crc.to_le_bytes());
    let mut writes = vec![(slot, 0), (slot + 1, 0)];
    writes.extend((2..30).chain(0..2).map(|i| (slot + i, second[i])));
    // For generation two both records describe a corrected voice stamp.
    for (offset, word) in [
        (0, 0u16),
        (2, 2),
        (8, !2),
        (4, 2),
        (10, !2),
        (6, 0),
        (12, !0),
        (0, 0x4c4e),
    ] {
        for (byte, value) in word.to_le_bytes().into_iter().enumerate() {
            writes.push((16 + offset + byte, value));
        }
    }
    for (step, &(off, byte)) in writes.iter().enumerate() {
        expected[off] = byte;
        let cut = (step + 1) as u8;
        diagnostic[cut_index] = cut;
        sfc::fix_lorom_checksum(&mut diagnostic)?;
        let mut observed = before.clone();
        let stopped = crate::emu::drive_battery(
            core,
            &diagnostic,
            125,
            filing_buttons::<false, false, false>,
            &mut observed,
        )?;
        if stopped.wram[0x156a] != cut || observed != expected {
            return Err(format!(
                "broadcast writer differs at interrupted byte {cut}"
            ));
        }
        reopen(&observed, [true, step + 1 == writes.len()])?;
        if cut == 32 {
            // A reset after the broadcast marker but before the filing can be
            // followed by a different player choice on the next boot.
            crate::emu::drive_battery(
                core,
                live,
                125,
                filing_buttons::<false, true, true>,
                &mut observed,
            )?;
            if observed[slot..slot + 2] != [0, 0] || observed[22] != 2 {
                return Err("authored retry retained an abandoned broadcast".into());
            }
            reopen(&observed, [false, true])?;
        }
    }
    Ok(())
}

pub(crate) fn cancelled_buttons(frame: u32) -> u16 {
    match frame {
        130..=136 => 1 | (1 << 1), // B skips even on a simultaneous flash.
        170..=174 => 1 << 5,
        190..=194 => 1 << 8,
        _ => listen_buttons(frame),
    }
}
