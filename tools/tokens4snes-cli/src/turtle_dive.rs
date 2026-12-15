//! A chunky Mode 7 map of the willow roots, packed into fixed stock VRAM lanes.
use std::collections::BTreeMap;
pub(super) const COLORS: [[u16; 3]; 16] = [
    [2, 5, 8],
    [3, 8, 11],
    [4, 11, 14],
    [5, 14, 16],
    [7, 16, 17],
    [9, 18, 17],
    [12, 20, 17],
    [16, 21, 16],
    [5, 9, 11],
    [8, 12, 12],
    [13, 15, 12],
    [17, 17, 12],
    [9, 15, 12],
    [13, 19, 14],
    [18, 22, 16],
    [28, 27, 18],
];
pub(super) struct Art {
    pub(super) pixels: Vec<u8>,
    map: Vec<u8>,
    tiles: Vec<u8>,
}
fn brush(p: &mut [u8], x: i32, y: i32, c: u8) {
    if (0..256).contains(&x) && (0..224).contains(&y) {
        p[y as usize * 256 + x as usize] = c;
    }
}
fn stroke(p: &mut [u8], a: (i32, i32), b: (i32, i32), w: i32, c: u8) {
    let n = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
    for i in 0..=n {
        for j in 0..w {
            brush(
                p,
                a.0 + (b.0 - a.0) * i / n,
                a.1 + (b.1 - a.1) * i / n + j,
                c,
            );
        }
    }
}
fn shape(p: &mut [u8], x: i32, y: i32, rows: &[&str]) {
    for (dy, row) in rows.iter().enumerate() {
        for (dx, b) in row.bytes().enumerate() {
            if b != b'.' {
                brush(
                    p,
                    x + dx as i32,
                    y + dy as i32,
                    (b as char).to_digit(16).unwrap() as u8,
                );
            }
        }
    }
}
pub(super) fn art() -> Result<Art, String> {
    let mut pixels = vec![0; 256 * 224];
    for y in 0..224usize {
        for x in 0..256usize {
            let depth = match y {
                0..16 => 5,
                16..40 => 4,
                40..80 => 3,
                80..144 => 2,
                // A plain deep band keeps the four HUD lines legible.
                144..152 => 1,
                _ => 0,
            };
            let ray = if y < 152 {
                let shaft = (x + y / 2) % 96;
                (24..36).contains(&shaft) || (44..48).contains(&shaft)
            } else {
                false
            };
            pixels[y * 256 + x] = depth + u8::from(ray);
        }
    }
    // Broad old willow roots dissolve into fine trailing rootlets.
    for &(a, b, w) in &[
        ((-12, 4), (48, 21), 18),
        ((42, 23), (78, 46), 13),
        ((77, 46), (100, 68), 9),
        ((97, 68), (135, 74), 6),
        ((135, 75), (156, 67), 3),
        ((67, 40), (57, 66), 7),
        ((57, 70), (77, 89), 5),
        ((77, 91), (104, 95), 2),
        ((39, 22), (18, 39), 9),
        ((16, 43), (19, 66), 5),
        ((20, 67), (37, 76), 3),
        ((244, -6), (204, 18), 13),
        ((207, 18), (185, 38), 9),
        ((186, 40), (180, 59), 5),
        ((181, 60), (161, 69), 2),
    ] {
        stroke(&mut pixels, a, b, w, 8);
        if w > 3 {
            stroke(&mut pixels, (a.0, a.1 + 1), (b.0, b.1 + 1), w / 3, 10);
        }
        if w > 8 {
            stroke(&mut pixels, (a.0, a.1 + 4), (b.0, b.1 + 4), 2, 9);
        }
    }
    for &(a, b) in &[
        ((94, 68), (88, 78)),
        ((89, 78), (92, 86)),
        ((114, 74), (121, 84)),
        ((60, 63), (49, 78)),
        ((204, 21), (203, 39)),
        ((46, 27), (31, 45)),
    ] {
        stroke(&mut pixels, a, b, 1, 9);
    }
    const MINNOW: &[&str] = &[
        "..c.............",
        "..c6...66.......",
        "...666666666....",
        "..c666edeee6e...",
        "...cc666ed888...",
        "..c...cccc......",
    ];
    for &(x, y) in &[(117, 99), (139, 90), (153, 108), (175, 97)] {
        shape(&mut pixels, x, y, MINNOW);
    }
    const PEBBLE: &[&str] = &["...9999..", "..a99999.", "..9988899", "...88888."];
    for n in 0..31 {
        let x = (n * 37 + 13) % 250;
        // One gravel line at the edge of the deep band, clear of the text.
        let y = 144 + n % 3;
        shape(&mut pixels, x, y, PEBBLE);
    }
    const WEED: &[&str] = &[
        ".....c..", "....dc..", "...dc.c.", "...c..c.", "....cc..", "....c..c", "..c.cc.c",
        "...cc.c.", "....cc..", "....c...", "...cc...", "..c.c...", "...cc...", "....c...",
        "...cc...", "...c....",
    ];
    for &(x, y) in &[
        (7, 124),
        (15, 132),
        (23, 124),
        (31, 140),
        (195, 132),
        (211, 124),
        (219, 132),
        (235, 116),
        (243, 124),
    ] {
        shape(&mut pixels, x, y, WEED);
    }
    const BUBBLE: &[&str] = &[".66.", "6..4", "4..4", ".44."];
    for &(x, y) in &[(106, 106), (109, 93), (104, 83), (190, 81), (194, 67)] {
        shape(&mut pixels, x, y, BUBBLE);
    }
    let mut ids = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut map = Vec::new();
    for ty in 0..28 {
        for tx in 0..32 {
            let tile: [u8; 64] =
                std::array::from_fn(|i| pixels[(ty * 8 + i / 8) * 256 + tx * 8 + i % 8]);
            let next = tiles.len() / 64;
            let id = *ids.entry(tile).or_insert_with(|| {
                tiles.extend(tile);
                next
            });
            map.push(u8::try_from(id).map_err(|_| "underwater view exceeds 256 tiles")?);
        }
    }
    Ok(Art { pixels, map, tiles })
}
pub(super) fn install(rom: &mut [u8], staging_bytes: usize) -> Result<(), String> {
    const TAG: &[u8] = b"TURTLE-WILLOW-DIVE\0";
    let mut at = rom
        .windows(TAG.len())
        .position(|w| w == TAG)
        .ok_or("missing willow dive")?
        + TAG.len();
    let a = art()?;
    for [r, g, b] in COLORS {
        rom[at..at + 2].copy_from_slice(&(r | g << 5 | b << 10).to_le_bytes());
        at += 2;
    }
    rom[at..at + 896].copy_from_slice(&a.map);
    at += 896;
    if a.tiles.len() > staging_bytes {
        return Err("underwater tilebank exceeds its WRAM staging area".into());
    }
    for (i, pixels) in a.tiles.as_chunks::<2>().0.iter().enumerate() {
        rom[at + i] = pixels[0] | (pixels[1] << 4);
    }
    Ok(())
}
fn route(f: u32) -> u16 {
    use super::{A, B, LEFT, RIGHT, SELECT, START};
    let x = 1 << 9;
    match f {
        30 => x,
        40..=344 => RIGHT,
        350 => A,
        358..=660 => RIGHT | if f == 650 { x } else { 0 },
        665 => A,
        671 | 690 => x,
        700 | 734 => 1 << 1,
        702..=728 => RIGHT,
        743 => B | A,
        744 => SELECT,
        747..=755 => LEFT,
        757 => x,
        768 => A,
        769 => LEFT,
        798 => START,
        808 => SELECT,
        820 => B,
        _ => 0,
    }
}
fn picture(frame: &crate::emu::RgbImage, src: &Art, near: bool, fish_line: &str) -> Result<(), String> {
    use crate::scene_tiles;
    for (row, line) in [
        (20, "BENEATH THE WILLOW"),
        (22, fish_line),
        (24, "Y CLOSER   LEFT RIGHT DRIFT"),
        (26, "A LISTEN ABOVE   B SURFACE"),
    ] {
        scene_tiles::verify_caption(frame, row, line)?;
    }
    for y in 0..160 {
        for x in 0..256 {
            let sx = if near { 47 + x * 3 / 4 } else { x };
            let sy = if near { 26 + y * 3 / 4 } else { y };
            let id = src.pixels[sy * 256 + sx] as usize;
            let px = frame.rgb[y * 256 + x];
            if !px
                .iter()
                .zip(COLORS[id])
                .all(|(&v, n)| ((n * 255 / 31) as u8).abs_diff(v) <= 6)
            {
                return Err(format!(
                    "underwater view near={near} at {x},{y}: expected source {sx},{sy} (ink {id}), saw {px:?}"
                ));
            }
        }
    }
    Ok(())
}
pub(crate) fn check_wide(frame: &crate::emu::RgbImage, fish_line: &str) -> Result<(), String> {
    picture(frame, &art()?, false, fish_line)
}
pub(super) fn check(
    repo: &std::path::Path,
    core: &std::path::Path,
    rom: &[u8],
    args: &[String],
) -> Result<(), String> {
    use crate::{emu, flag_path, scene_tiles, sound};
    let early = emu::drive_pad(core, rom, None, 32, route)?;
    let early_p = emu::crop_black(early.frame.as_ref().ok_or("missing early dive refusal frame")?);
    scene_tiles::verify_caption(&early_p, 24, "A LISTEN   X DIVE AT THE LOG")?;
    // X far from the log names why the dive did not start.
    scene_tiles::verify_caption(&early_p, 26, "WALK EAST TO THE LOG TO DIVE")?;
    const DIVE_PREFIX: u32 = 650;
    let (finished, audio) = emu::drive_audio_window(
        core,
        rom,
        DIVE_PREFIX,
        830 - DIVE_PREFIX,
        route,
        &[678, 697, 731, 739, 745, 763, 772, 818, 824],
    )?;
    let w = finished.wram_prefix(0xa0)?;
    if w[0x72] != 0
        || w[0x74] != 1
        || w[0x7c] != 2
        || w[0x7e] != 2
        || w[0x86] != 1
        || w[0x88] != 0
        || w[0x48] != 1
        || w[0x50] != 4
        || u16::from_le_bytes([w[0x60], w[0x61]]) < 200
    {
        return Err(format!(
            "dive transition history disagrees: {:?}",
            &w[0x40..0xa0]
        ));
    }
    let art = art()?;
    for (f, frame) in &audio.views {
        let p = emu::crop_black(frame);
        match f {
            697 | 731 | 739 | 763 => {
                picture(&p, &art, *f == 731, "MINNOWS VENTURE INTO LIGHT")?;
                if *f == 697
                    && let Some(out) = flag_path(args, "--dive-capture")
                {
                    scene_tiles::publish_capture(&p, &out)?;
                }
                if *f == 731
                    && let Some(out) = flag_path(args, "--close-capture")
                {
                    scene_tiles::publish_capture(&p, &out)?;
                }
            }
            745 => {
                scene_tiles::verify_caption(&p, 22, "THIS PAGE IS STILL EMPTY")?;
                scene_tiles::verify_caption(&p, 24, "START KEEP AND REST   B UNDO")?;
            }
            678 => {
                scene_tiles::verify_caption(&p, 22, "FROM THE REEDS TO THE LOG")?;
                // X at the log while the call still sounds is refused aloud.
                scene_tiles::verify_caption(&p, 26, "WAIT FOR THE CALL TO FADE")?;
            }
            772 => scene_tiles::verify_caption(&p, 22, "FROM THE REEDS TO THE LOG")?,
            818 => scene_tiles::verify_caption(&p, 22, "FROM THE REEDS TO THE LOG")?,
            // B in the journal with nothing unsaved must not claim a loss.
            824 => scene_tiles::verify_caption(&p, 22, "NOTHING UNSAVED TO LET GO")?,
            _ => unreachable!(),
        }
    }
    let off = DIVE_PREFIX as usize;
    sound::verify_windows(
        &audio,
        &[
            (668 - off, 672 - off, 500),
            (678 - off, 682 - off, 750),
            (698 - off, 738 - off, 0),
            (771 - off, 776 - off, 500),
            (780 - off, 786 - off, 750),
        ],
    )?;
    let stock = vec![255; 2048];
    let mut resting = stock.clone();
    let off = emu::drive_battery(core, rom, 766, route, &mut resting)?;
    if resting != stock || off.wram_prefix(0xa0)?[0x72] != 1 {
        return Err("diving or surfacing wrote a journal entry".into());
    }
    let probe = super::image(repo, &["DIVE_PROBE=1"])?;
    let run = emu::drive_pad(core, &probe, None, 796, route)?;
    let w = run.wram_prefix(0xa0)?;
    if w[0x88..0x8e] != [1, 0, 2, 0, 21, 0] {
        return Err(format!(
            "Mode 7 collision control wrong: {:?}",
            &w[0x86..0x90]
        ));
    }
    Ok(())
}
