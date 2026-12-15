//! Original Cape Orion operator, drawn in a 24 by 24 logical pixel field.
use crate::{emu, scene_tiles};
use std::collections::BTreeMap;

pub(crate) const MARKER: &[u8] = b"VOICE-ART\0";
const W: usize = 256;
const H: usize = 224;
pub(super) const KANA: [[u8; 8]; 3] = [
    [0x10, 0x7c, 0x10, 0x3e, 0x55, 0x69, 0x32, 0x0c],
    [0x10, 0x10, 0x7e, 0x08, 0x0c, 0x20, 0x20, 0x1c],
    [0x08, 0x7e, 0x08, 0x3c, 0x08, 0x38, 0x4e, 0x30],
];
const FACE: [&str; 24] = [
    "        hhhhhhhh        ",
    "      hhgggggggghh      ",
    "     hggggddddggggh     ",
    "    hgggdhhhhhhdgggh    ",
    "   hggdhhhhhhhhhhdggh   ",
    "   hgdhhccccccchhhdgh   ",
    "  hgdchcsssssssschcdgh  ",
    "  hgchcsssssssssschcgh  ",
    " aagchcsssssssssschcgaa ",
    " abgcscchhsssshhccscgba ",
    " abgcscsssssssssscscgba ",
    " abgcscshissssihscscgba ",
    " abgcscshhsssshhscscgba ",
    "  agcssssssscsssssscga  ",
    "  aacssssssccsssssscaa  ",
    "    ccsssssssssssscc    ",
    "     ccsssssssssscc     ",
    "      ccsssssssscc      ",
    "       cccssssccc       ",
    "     jjjccccccccjjj     ",
    "   jjjjgjccccccjgjjjj   ",
    " jjddjjjgjccccjgjjjddjj ",
    "jjjddjjjjggccggjjjjddjjj",
    "jjddjjjjjjjggjjjjjjjddjj",
];

// Each mouth is a 16 by 8 overlay centered on the face (palette indices
// 7 skin, 8 shadow, 11 mouth, 5 teeth). The nasal has pressed lips.
fn mouth(x: usize, y: usize, pose: u8) -> u8 {
    match pose {
        0 if (2..14).contains(&x) && (3..5).contains(&y) => 8,
        1 if (2..14).contains(&x) && (1..7).contains(&y) => {
            if y == 1 {
                5
            } else {
                11
            }
        }
        2 if (5..11).contains(&x) && (1..7).contains(&y) => {
            if (6..10).contains(&x) && (2..6).contains(&y) {
                11
            } else {
                8
            }
        }
        3 if (4..12).contains(&x) && y == 4 => 8,
        _ => 7,
    }
}

fn label(canvas: &mut [u8], y: usize, text: &str, ink: u8) {
    let font = scene_tiles::lettering();
    let start = (W - text.len() * 7) / 2;
    for (i, ch) in text
        .bytes()
        .enumerate()
        .filter(|(_, c)| c.is_ascii_uppercase())
    {
        for row in 0..7 {
            let mask = font[usize::from(ch - b'A' + 1)][row * 2];
            for col in 0..5 {
                if mask & (0x80 >> col) != 0 {
                    canvas[(y + row) * W + start + i * 7 + col] = ink;
                }
            }
        }
    }
}

pub(super) fn art() -> (Vec<u8>, usize) {
    art_for(false)
}

pub(crate) fn art_for(workshop: bool) -> (Vec<u8>, usize) {
    art_mode(workshop, false)
}

pub(super) fn listening_art() -> (Vec<u8>, usize) {
    art_mode(true, true)
}

fn art_mode(workshop: bool, japanese: bool) -> (Vec<u8>, usize) {
    let mut canvas = vec![0; W * H];
    for y in 40..168usize {
        for x in 40..216usize {
            let edge = (x - 40).min(215 - x).min(y - 40).min(167 - y);
            canvas[y * W + x] = match edge {
                0 => 1,
                1..=2 => 4,
                3..=5 => 2,
                _ if y >= 146 => 2,
                _ if (x / 8 + y / 4) % 8 == 0 => 3,
                _ => 2,
            };
        }
    }
    for (row, line) in FACE.iter().enumerate() {
        for (col, ch) in line.bytes().enumerate() {
            let ink = match ch {
                b'h' => 9,
                b'g' => 4,
                b'd' => 2,
                b'c' => 8,
                b's' => 7,
                b'a' => 1,
                b'b' => 10,
                b'i' => 5,
                b'j' => 3,
                _ => continue,
            };
            for y in 0..4 {
                let offset = (56 + row * 4 + y) * W + 80 + col * 4;
                canvas[offset..offset + 4].fill(ink);
            }
        }
    }
    label(&mut canvas, 23, "CAPE ORION", 5);
    // Titles start on scanline 9 and the two control lines sit on rows 21
    // to 23, clear of the frame, so every label stays inside the 8-pixel
    // CRT margin. Map rows 24 to 26 belong to the cartridge's own text.
    if japanese {
        label(&mut canvas, 155, "FIELD RECORDER", 5);
        label(&mut canvas, 9, "JAPANESE TIMING", 5);
        label(&mut canvas, 170, "LEFT RIGHT  SELECT    B STOP", 5);
        label(&mut canvas, 180, "A PHONE ONLY     X PHRASE EDGE", 5);
    } else if workshop {
        // The recorder's plate lists the letters it can sound.
        label(&mut canvas, 155, "LETTERS M A P S U OO", 5);
        label(&mut canvas, 9, "VOICE WORKSHOP", 5);
        label(&mut canvas, 170, "PAD LETTER   A ADD   Y ERASE", 5);
        label(&mut canvas, 180, "X SPEAK   B STOP   START CLEAR", 5);
    } else {
        label(&mut canvas, 155, "FIELD RECORDER", 5);
        label(&mut canvas, 185, "A  MA MOO     X  MOO MA", 5);
        label(&mut canvas, 201, "B  STOP", 4);
    }

    let mut ids = BTreeMap::new();
    let mut patterns = Vec::new();
    let mut map = vec![0; 2048];
    for ty in 0..28 {
        for tx in 0..32 {
            let get = |x: usize, y: usize| {
                if (120..136).contains(&x) && (112..120).contains(&y) {
                    mouth(x - 120, y - 112, 3)
                } else {
                    canvas[y * W + x]
                }
            };
            let id = scene_tiles::tile_id(&mut ids, &mut patterns, get, tx, ty);
            let at = (ty * 32 + tx) * 2;
            map[at..at + 2].copy_from_slice(&id.to_le_bytes());
        }
    }
    for pose in 0..4 {
        for tx in 0..2 {
            let id = scene_tiles::tile_id(&mut ids, &mut patterns, |x, y| mouth(x, y, pose), tx, 0);
            map.extend(id.to_le_bytes());
        }
    }
    if workshop {
        // Dedicated glyphs use the portrait's light ink (palette entry 5).
        for glyph in scene_tiles::lettering() {
            patterns.extend(glyph);
            patterns.extend(glyph);
        }
    }
    if japanese {
        // Original eight-pixel hiragana glyphs for a, sa and ma.
        for rows in KANA {
            let mut glyph = [0u8; 16];
            for (i, row) in rows.into_iter().enumerate() {
                glyph[2 * i] = row;
            }
            patterns.extend(glyph);
            patterns.extend(glyph);
        }
    }
    let pattern_bytes = patterns.len();
    patterns.extend(map);
    // CGRAM color words share the same asset pack as their 4bpp indices.
    let colors: [u16; 12] = [
        0x20e5, 0x1463, 0x31a8, 0x424a, 0x2298, 0x4fbe, 0x19b2, 0x32db, 0x2596, 0x14e9, 0x35b1,
        0x10ac,
    ];
    for color in colors {
        patterns.extend(color.to_le_bytes());
    }
    (patterns, pattern_bytes)
}

// Read the mouth's four actual colors from steady references elsewhere
// in the picture, independent of a core's 15-bit-to-RGB rounding.
pub(super) fn verify(frame: &emu::EmuFrame, pose: u8) -> Result<emu::RgbImage, String> {
    let frame = emu::crop_black(frame);
    if (frame.width, frame.height) != (256, 224) {
        return Err(format!(
            "unexpected portrait size {}x{}",
            frame.width, frame.height
        ));
    }
    let pixel = |x: usize, y: usize| frame.rgb[y * W + x];
    let skin = pixel(128, 88);
    let shadow = pixel(114, 132);
    let teeth = pixel(116, 100);
    if skin == shadow || teeth == skin || teeth == shadow {
        return Err(format!(
            "missing portrait detail: {skin:?} {shadow:?} {teeth:?}"
        ));
    }
    // Mouth interiors are darker than skin, teeth and shadow. Validate
    // every interior pixel and the full silhouette against its selected pose.
    for y in 0..8 {
        for x in 0..16 {
            let rgb = pixel(120 + x, 112 + y);
            let matches = match mouth(x, y, pose) {
                7 => rgb == skin,
                8 => rgb == shadow,
                5 => rgb == teeth,
                _ => rgb[1] < shadow[1] && rgb[1] < skin[1] && rgb[1] < teeth[1],
            };
            if !matches {
                return Err(format!("mouth pose {pose} differs at {x},{y}: {rgb:?}"));
            }
        }
    }
    Ok(frame)
}
