//! Three-beat authored acts, two isolated stages and room-local set lists.
use crate::{emu, flag_path, rombuild, scene_tiles, sfc, sound};
use std::{collections::BTreeMap, path::Path};
#[path = "club_art.rs"]
pub(crate) mod art;
#[path = "club_band.rs"]
pub(crate) mod band;
const MARKER: &[u8] = b"INTERMISSION-CLUB-ART\0";
const A: u16 = 1 << 8;
const X: u16 = 1 << 9;
const START: u16 = 1 << 3;
const SELECT: u16 = 1 << 2;
const RIGHT: u16 = 1 << 7;
const LEFT: u16 = 1 << 6;
const NOUNS: [&str; 4] = ["SNAIL", "MOTH", "SUITCASE", "CLOCK"];
const ORDINALS: [&str; 3] = ["ONE", "TWO", "THREE"];
pub(crate) fn image(repo: &Path, variant: Option<&str>) -> Result<Vec<u8>, String> {
    let defs: Vec<_> = variant.into_iter().collect();
    image_with_flags(repo, &defs)
}
pub(crate) fn image_with_flags(repo: &Path, defs: &[&str]) -> Result<Vec<u8>, String> {
    let mut flags = vec!["APU_IMAGE_BYTES=1424"];
    flags.extend_from_slice(defs);
    let mut rom = rombuild::diagnostic(repo, "examples/intermission_club/club.s", &flags, MARKER)?;
    let start = rom
        .windows(MARKER.len())
        .position(|s| s == MARKER)
        .ok_or("missing club art")?
        + MARKER.len();
    for (i, v) in art::PALETTES.iter().flatten().enumerate() {
        rom[start + 2 * i..start + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
    }
    for (room, colors) in art::PALETTES.iter().enumerate() {
        for (ink, &color) in colors.iter().enumerate() {
            let tint = match ink {
                4 => colors[10],
                6 => colors[11],
                13 => colors[7],
                _ => color,
            };
            let at = start + 64 + 32 * room + 2 * ink;
            rom[at..at + 2].copy_from_slice(&tint.to_le_bytes());
        }
    }
    let map_bytes = if defs.contains(&"CLUB_GAME=1") {
        19 * 64
    } else {
        2048
    };
    let mut tiles = Vec::new();
    let mut ids = BTreeMap::new();
    // The menu marks follow the capitals as tiles 27, 28 and 29.
    for glyph in scene_tiles::lettering()
        .into_iter()
        .chain(scene_tiles::marks())
    {
        let mut tile = [0; 32];
        for y in 0..8 {
            for plane in 0..4 {
                tile[plane / 2 * 16 + 2 * y + plane % 2] = glyph[2 * y];
            }
        }
        tiles.extend(tile);
    }
    for room in 0..2 {
        let canvas = art::scene(room != 0);
        for ty in 0..19 {
            for tx in 0..32 {
                let (x, y) = (tx * 8, ty * 8);
                let bg = scene_tiles::tile_id(
                    &mut ids,
                    &mut tiles,
                    |x, y| canvas.0[y * 256 + x],
                    tx,
                    ty,
                );
                let mut cur = 0;
                if (y..y + 8).any(|py| (x..x + 8).any(|px| art::curtain(px, py, room == 1) != 0)) {
                    cur = 0x2000
                        | scene_tiles::tile_id(
                            &mut ids,
                            &mut tiles,
                            |px, py| art::curtain(px, py, room == 1),
                            tx,
                            ty,
                        );
                }
                for (plane, tile) in [(0, bg), (1, cur)] {
                    let at = start + 128 + (2 * room + plane) * map_bytes + (ty * 32 + tx) * 2;
                    rom[at..at + 2].copy_from_slice(&tile.to_le_bytes());
                }
            }
        }
    }
    let base = start + 128 + 4 * map_bytes;
    if tiles.len() > 16896 {
        return Err(format!("club tiles exceed budget: {}", tiles.len()));
    }
    rom[base..base + tiles.len()].copy_from_slice(&tiles);
    for f in 0..6 {
        for y in 0..16 {
            for x in 0..16 {
                let ink = art::sprite(f, x, y);
                for p in 0..4 {
                    let idx = base
                        + 16896
                        + (2 * f + x / 8 + 16 * (y / 8)) * 32
                        + p / 2 * 16
                        + 2 * (y % 8)
                        + p % 2;
                    rom[idx] |= ((ink >> p) & 1) << (7 - x % 8);
                }
            }
        }
    }
    band::install(&mut rom)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    if !defs.contains(&"CLUB_GAME=1") {
        sfc::BoardProfile::Intermission.verify(&rom)?;
    }
    Ok(rom)
}
fn pad(f: u32, late: bool, prop: bool, hit: bool) -> u16 {
    match f {
        23 if late => SELECT,
        35 if prop => RIGHT,
        47 | 51 | 87 | 91 | 133 => A,
        // The first Right picks the first callback and the first Left the
        // second. A hit names the premise the audience heard.
        122 if hit != prop => RIGHT,
        122 => LEFT,
        _ => 0,
    }
}
fn frame(run: &emu::EmuRun) -> Result<emu::RgbImage, String> {
    Ok(emu::crop_black(
        run.frame.as_ref().ok_or("club frame missing")?,
    ))
}
fn labels(p: &emu::RgbImage, rows: &[(usize, &str)]) -> Result<(), String> {
    for &(row, line) in rows {
        scene_tiles::verify_caption(p, row, line)?;
    }
    Ok(())
}
fn isolation(run: &emu::EmuRun) -> Result<(), String> {
    let w = run.wram_prefix(0x78)?;
    if w[0x40] != 1
        || w[0x42] != 0
        || w[0x44] != 0
        || w[0x46] != 0
        || w[0x48] != 0
        || w[0x4c] != 0
        || w[0x56] != 0
        || w[0x58] != 0
    {
        return Err("pending earlier act leaked across rooms".into());
    }
    labels(
        &frame(run)?,
        &[
            (19, "LAST TRAIN CABARET"),
            (21, "THE UNACCOMPANIED SUITCASE"),
            (23, "[] PICK A PREMISE   A OPEN"),
        ],
    )
}
pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    if args.iter().any(|s| s == "--wait-capture")
        && (!bench || !args.iter().any(|s| s == "--long-set"))
    {
        return Err("--wait-capture needs the long Intermission bench".into());
    }
    let live = args.iter().any(|s| s == "--model-on");
    let fixture = args.iter().any(|s| s == "--fixture-model");
    if live && fixture {
        return Err("choose one Intermission model source".into());
    }
    if args.iter().any(|s| {
        s == "--model-sha256" || (!live && matches!(s.as_str(), "--model" | "--tokenizer"))
    }) {
        return Err("Intermission uses pinned model and tokenizer paths with --model-on".into());
    }
    if args
        .iter()
        .any(|s| matches!(s.as_str(), "--auditions" | "--audition-order"))
        && (!bench || !(live || fixture))
    {
        return Err("Intermission auditions need console-bench and a model source".into());
    }
    if args.iter().any(|s| s == "--long-set") && !(live || fixture) {
        return Err("--long-set needs --model-on or --fixture-model".into());
    }
    if live || fixture {
        return crate::projection::club_live::run(repo, args, bench);
    }
    let rom = image(repo, None)?;
    let digest = sfc::sha256_hex(&rom);
    if !bench {
        let dst =
            flag_path(args, "--out").unwrap_or_else(|| repo.join("build/intermission-club.sfc"));
        if dst.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            rombuild::publish_file(&dst, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!("Intermission Club 32 KiB battery LoROM {digest}"));
    }
    let core = flag_path(args, "--core").ok_or("intermission needs --core")?;
    let mut timbres = [0; 2];
    for late in [false, true] {
        for prop in [false, true] {
            for hit in [false, true] {
                let play = |f| pad(f, late, prop, hit);
                let (finished, av) =
                    emu::drive_audio_views(&core, &rom, 162, play, &[56, 84, 97, 129, 145, 153])?;
                let w = finished.wram_prefix(0x78)?;
                if (w[0x40], w[0x42], w[0x44], w[0x4a]) != (late as u8, prop as u8, 3, hit as u8) {
                    return Err(format!(
                        "club act incomplete late={late} prop={prop} hit={hit}: {:?}",
                        &w[0x40..0x60]
                    ));
                }
                let which = 2 * usize::from(late) + usize::from(prop);
                let mut bows = [false; 2];
                for (f, raw) in &av.views {
                    let view = emu::crop_black(raw);
                    let title = if late {
                        "LAST TRAIN CABARET"
                    } else {
                        "MATINEE AT ACORN HALL"
                    };
                    labels(&view, &[(19, title)])?;
                    let name = match f {
                        56 | 84 => [
                            "WE HIRED A SNAIL FOR MAIL",
                            "WE HIRED A MOTH AS AN USHER",
                            "MY SUITCASE BOUGHT A TICKET",
                            "OUR CLOCK ASKED FOR A RAISE",
                        ][which],
                        97 | 129 => [
                            "EXPRESS COSTS A LETTUCE LEAF",
                            "ALL THE SEATS ARE EMPTY",
                            "THE PORTER ASKED WHO PACKED",
                            "IT TOOK THE AFTERNOON OFF",
                        ][which],
                        145 | 153 if !hit => "THAT WAS THE OTHER SET",
                        145 | 153 => [
                            "HE ATE THE EXPRESS LANE",
                            "EVERY FRONT ROW LAMP IS FULL",
                            "I WAS ITS EMOTIONAL BAGGAGE",
                            "THE MINUTES WALKED OUT TOO",
                        ][which],
                        _ => return Err("unknown club checkpoint".into()),
                    };
                    labels(&view, &[(21, name)])?;
                    if *f == 56 {
                        labels(&view, &[(26, "WAIT   WATCH THE FRONT ROW")])?;
                    }
                    if *f == 84 {
                        labels(&view, &[(26, "A DELIVER THE TAG   B FOLD")])?;
                    }
                    // The callback is a menu with no choice made until Left
                    // or Right picks one.
                    if *f == 97 {
                        labels(&view, &[(23, "[ PICK A CALLBACK ]")])?;
                    }
                    if *f == 129 {
                        let pick = 2 * usize::from(late) + usize::from(hit == prop);
                        labels(
                            &view,
                            &[
                                (23, &format!("[ CALL BACK THE {} ]", NOUNS[pick])),
                                (26, "[] CHOOSE CALLBACK   A LAND"),
                            ],
                        )?;
                    }
                    if *f >= 145 && hit {
                        let a = art::check_stage(&view, late, 1);
                        let b = art::check_stage(&view, late, 2);
                        if a.is_err() && b.is_err() {
                            return Err(format!("crowd poses both absent: {a:?} / {b:?}"));
                        }
                        bows[usize::from(b.is_ok())] = true;
                    } else {
                        let pose = match f {
                            56 | 97 => 1,
                            145 | 153 => 3,
                            _ => 0,
                        };
                        art::check_stage(&view, late, pose)?;
                    }
                    if *f == 145 {
                        labels(
                            &view,
                            &[(
                                23,
                                if hit {
                                    "THE BACK ROW WANTS AN ENCORE"
                                } else {
                                    "ONE CHAIR FOLDS ITSELF"
                                },
                            )],
                        )?;
                        if hit
                            && !prop
                            && let Some(dst) =
                                flag_path(args, if late { "--late-capture" } else { "--capture" })
                        {
                            scene_tiles::publish_capture(&view, &dst)?;
                        }
                    }
                }
                if hit && bows != [true, true] {
                    return Err("still audience at encore".into());
                }
                if !prop
                    && hit
                    && let Some(dst) = flag_path(args, if late { "--late-wav" } else { "--wav" })
                {
                    sound::publish_wav(&av, &dst)?;
                }
                check_audio(&av, hit)?;
                if !prop && hit {
                    // The cabaret roll needs more high-frequency energy than
                    // the matinee chord, independent of their absolute levels.
                    let segment = &av.samples[av.ends[87]..av.ends[96]];
                    let change: u64 = segment
                        .windows(2)
                        .map(|s| u64::from(s[0][0].abs_diff(s[1][0])))
                        .sum();
                    let level: u64 = segment.iter().map(|s| u64::from(s[0].unsigned_abs())).sum();
                    timbres[usize::from(late)] = change * 1000 / level.max(1);
                }
            }
        }
    }
    if timbres[0] == 0 || timbres[1] * 4 < timbres[0] * 5 {
        return Err(format!(
            "did not hear the quicker cabaret rimshot: {timbres:?}"
        ));
    }
    let held = |f| match f {
        47..=84 => A,
        87 => A,
        _ => 0,
    };
    let mut origin = 0;
    emu::drive_pad_checkpoints(&core, &rom, held, &[47, 48, 84, 88], 0x78, |run| {
        let w = run.wram_prefix(0x78)?;
        let field = u16::from_le_bytes([w[0x54], w[0x55]]);
        let acted = u16::from_le_bytes([w[0x58], w[0x59]]);
        match run.frames {
            47 if w[0x44] == 0 => origin = field,
            48 if w[0x44] == 1 && acted == origin + 1 => (),
            84 if w[0x44] == 1 && w[0x46] == 0 && acted == origin + 1 => (),
            88 if w[0x44] == 2 && acted == field => (),
            _ => {
                return Err(format!(
                    "held or fresh A edge disagreed on field {}: stage {}, acted {acted}, counted {field}",
                    run.frames, w[0x44]
                ));
            }
        }
        Ok(())
    })?;
    // A without a chosen callback leaves the set waiting at its menu.
    let unchosen = |f| match f {
        47 | 87 | 125 => A,
        128 => RIGHT,
        133 => A,
        _ => 0,
    };
    emu::drive_pad_checkpoints(&core, &rom, unchosen, &[127, 135], 0x78, |run| {
        let w = run.wram_prefix(0x78)?;
        let expected = if run.frames == 127 { (2, 2) } else { (3, 0) };
        if (w[0x44], w[0x48]) != expected {
            return Err(format!(
                "callback menu on field {}: stage {}, choice {}",
                run.frames, w[0x44], w[0x48]
            ));
        }
        Ok(())
    })?;
    // Switch while the second beat's native SPC700 sample is active.
    let switch = |f| match f {
        35 => RIGHT,
        47 | 51 | 87 | 90 => A,
        92 => SELECT,
        _ => 0,
    };
    let (clean, cut) = emu::drive_audio_views(&core, &rom, 112, switch, &[97])?;
    isolation(&clean)?;
    if peak(&cut, 88, 91).iter().any(|&n| n < 100) || peak(&cut, 98, 110).iter().any(|&n| n > 4) {
        return Err("a room cut lost its test sound or carried it through the wipe".into());
    }
    art::check_stage(&emu::crop_black(&cut.views[0].1), true, 0)?;
    let leak = image(repo, Some("CLUB_LEAK=1"))?;
    let faulty = emu::drive_pad(&core, &leak, None, 99, switch)?;
    if isolation(&faulty).is_ok() {
        return Err("planted pending-room leak escaped".into());
    }
    battery(repo, &core, &rom)?;
    Ok(format!(
        "Intermission Club {digest}: eight authored sets, two distinct rooms, encore and quiet endings, stereo entrance, theme, sting, crowd and applause, planted leak rejection and byte-cut set lists passed; normalized sting differences {timbres:?}"
    ))
}
fn peak(av: &emu::AudioTrace, first: usize, last: usize) -> [i32; 2] {
    let mut result = [0; 2];
    for frame in &av.samples[av.ends[first]..av.ends[last]] {
        for i in 0..2 {
            result[i] = result[i].max(i32::from(frame[i]).abs());
        }
    }
    result
}
fn check_audio(av: &emu::AudioTrace, hit: bool) -> Result<(), String> {
    for (label, first, last, floor) in [
        ("entrance", 10, 19, 100),
        ("theme", 50, 59, 1400),
        ("cadence", 70, 79, 1400),
        ("crowd", 101, 108, 1000),
    ] {
        let levels = peak(av, first, last);
        if levels.iter().any(|&n| n < floor) {
            return Err(format!("quiet club {label}: {levels:?}"));
        }
    }
    if av
        .samples
        .iter()
        .flatten()
        .any(|n| n.unsigned_abs() >= 32000)
        || av.samples[av.ends[50]..av.ends[79]]
            .iter()
            .all(|s| s[0] == s[1])
    {
        return Err("club mix clipped or lost its stereo spread".into());
    }
    let tag = peak(av, 88, 96);
    let payoff = peak(av, 134, 142);
    let silent = peak(av, 144, 153);
    if tag.iter().any(|&n| n < 100)
        || payoff.iter().any(|&n| (n >= 100) != hit)
        || silent.iter().any(|&n| n > 4)
    {
        return Err(format!(
            "crowd audio windows tag {tag:?}, payoff {payoff:?}, silence {silent:?}"
        ));
    }
    Ok(())
}
pub(crate) fn battery(repo: &Path, core: &Path, rom: &[u8]) -> Result<(), String> {
    let trace = image(repo, Some("TRACE_STORES=1"))?;
    let mut saved = vec![255; 2048];
    let mut history = [[0u8; 3]; 2];
    for (late, prop, hit) in [
        (false, false, true),
        (true, true, false),
        (false, true, true),
        (false, true, false),
        (true, false, true),
    ] {
        let room = usize::from(late);
        let prior = history[room];
        history[room].rotate_right(1);
        history[room][0] = 1 + 2 * u8::from(prop) + u8::from(hit);
        let play = |f| {
            if f == 151 {
                START
            } else {
                pad(f, late, prop, hit)
            }
        };
        let before = saved.clone();
        emu::drive_battery(core, rom, 166, play, &mut saved)?;
        let mut observed = before.clone();
        let marked = emu::drive_battery(core, &trace, 166, play, &mut observed)?;
        let w = marked.wram_prefix(0x620)?;
        if w[0x6c] != 20 || observed != saved {
            return Err("set-list instrumentation changed cartridge stores".into());
        }
        let mut torn = before;
        for (i, &[addr, value]) in w[0x600..0x614].as_chunks::<2>().0.iter().enumerate() {
            if usize::from(addr) / 32 != room {
                return Err("set wrote the other room".into());
            }
            torn[usize::from(addr)] = value;
            let mut battery = torn.clone();
            let boot = emu::drive_battery(
                core,
                rom,
                46,
                |f| match f {
                    24 if late => SELECT,
                    36 => X,
                    _ => 0,
                },
                &mut battery,
            )?;
            let w = boot.wram_prefix(0x78)?;
            let expected = if i == 9 { history[room] } else { prior };
            if battery != torn || w[0x60..0x63] != expected {
                return Err(format!(
                    "set-list cut {i} in room {room}: {:?} wanted {expected:?}",
                    &w[0x60..0x63]
                ));
            }
        }
        if torn != saved {
            return Err("store replay did not reconstruct the set list".into());
        }
    }
    for (room, sets) in history.iter().enumerate() {
        let count = sets.iter().take_while(|&&id| id != 0).count();
        for page in 0..=count {
            let mut copy = saved.clone();
            let open = |f: u32| match f {
                24 if room == 1 => SELECT,
                36 => X,
                f if f >= 44 && (f - 44).is_multiple_of(8) && (((f - 44) / 8) as usize) < page => {
                    RIGHT
                }
                _ => 0,
            };
            let book = emu::drive_battery(core, rom, 80, open, &mut copy)?;
            let index = page % count;
            check_page(&book, room, index, count, sets)?;
            if copy != saved || usize::from(book.wram_prefix(0x70)?[0x68]) != index {
                return Err("set list page lost its room or changed the battery".into());
            }
            // Left turns the other way and wraps from the first page to the last.
            let mut copy = saved.clone();
            let back = |f: u32| match f {
                24 if room == 1 => SELECT,
                36 => X,
                f if f >= 44 && (f - 44).is_multiple_of(8) && (((f - 44) / 8) as usize) < page => {
                    LEFT
                }
                _ => 0,
            };
            let book = emu::drive_battery(core, rom, 80, back, &mut copy)?;
            let index = (count - page % count) % count;
            check_page(&book, room, index, count, sets)?;
            if copy != saved || usize::from(book.wram_prefix(0x70)?[0x68]) != index {
                return Err("set list turned back to the wrong page".into());
            }
        }
    }
    // A valid generation and four complements from the other room still
    // carry its distinct commit marker. Neither slot may cross the door.
    let mut swapped = saved.clone();
    swapped.copy_within(0..32, 32);
    let unopened = swapped.clone();
    let book = emu::drive_battery(
        core,
        rom,
        60,
        |f| match f {
            24 => SELECT,
            36 => X,
            _ => 0,
        },
        &mut swapped,
    )?;
    labels(
        &frame(&book)?,
        &[
            (19, "LAST TRAIN CABARET"),
            (21, "NO FILED SETS IN THIS ROOM"),
            (26, "B BACK TO STAGE"),
        ],
    )?;
    if swapped != unopened {
        return Err("opening a foreign page wrote SRAM".into());
    }
    Ok(())
}
// One set list page: the room and page number, the premise and its ending,
// and the paging keys only when another page exists.
fn check_page(
    book: &emu::EmuRun,
    room: usize,
    index: usize,
    count: usize,
    sets: &[u8; 3],
) -> Result<(), String> {
    let id = usize::from(sets[index]) - 1;
    let premise = [
        "THE SNAIL POSTMAN",
        "THE MOTH USHER",
        "THE UNACCOMPANIED SUITCASE",
        "THE CLOCK ON STRIKE",
    ][2 * room + id / 2];
    let title = format!(
        "{}   SET {} OF {}",
        ["MATINEE", "CABARET"][room],
        ORDINALS[index],
        ORDINALS[count - 1]
    );
    labels(
        &frame(book)?,
        &[
            (19, &title),
            (21, premise),
            (
                23,
                if id % 2 == 1 {
                    "THE BACK ROW WANTS AN ENCORE"
                } else {
                    "ONE CHAIR FOLDS ITSELF"
                },
            ),
            (
                26,
                if count > 1 {
                    "[] PAGES   B BACK TO STAGE"
                } else {
                    "B BACK TO STAGE"
                },
            ),
        ],
    )
}
