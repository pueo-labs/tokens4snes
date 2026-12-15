//! Shared SNES tile packing and original five-by-seven capitals.
use crate::rombuild;
use std::{collections::BTreeMap, path::Path};

pub(crate) fn tile_id(
    ids: &mut BTreeMap<[u8; 32], u16>,
    bytes: &mut Vec<u8>,
    pixel: impl Fn(usize, usize) -> u8,
    tx: usize,
    ty: usize,
) -> u16 {
    let mut tile = [0u8; 32];
    for y in 0..8 {
        for x in 0..8 {
            let color = pixel(tx * 8 + x, ty * 8 + y);
            for plane in 0..4 {
                tile[(plane / 2) * 16 + y * 2 + plane % 2] |= ((color >> plane) & 1) << (7 - x);
            }
        }
    }
    *ids.entry(tile).or_insert_with(|| {
        let id = (bytes.len() / 32) as u16;
        bytes.extend_from_slice(&tile);
        id
    })
}

// Five-by-seven capitals leave a full pixel between strokes at native size.
pub(crate) fn lettering() -> [[u8; 16]; 27] {
    let strokes = [
        [14, 17, 17, 31, 17, 17, 17],
        [30, 17, 17, 30, 17, 17, 30],
        [14, 17, 16, 16, 16, 17, 14],
        [28, 18, 17, 17, 17, 18, 28],
        [31, 16, 16, 30, 16, 16, 31],
        [31, 16, 16, 30, 16, 16, 16],
        [14, 17, 16, 23, 17, 17, 15],
        [17, 17, 17, 31, 17, 17, 17],
        [14, 4, 4, 4, 4, 4, 14],
        [7, 2, 2, 2, 2, 18, 12],
        [17, 18, 20, 24, 20, 18, 17],
        [16, 16, 16, 16, 16, 16, 31],
        [17, 27, 21, 21, 17, 17, 17],
        [17, 25, 25, 21, 19, 19, 17],
        [14, 17, 17, 17, 17, 17, 14],
        [30, 17, 17, 30, 16, 16, 16],
        [14, 17, 17, 17, 21, 18, 13],
        [30, 17, 17, 30, 20, 18, 17],
        [15, 16, 16, 14, 1, 1, 30],
        [31, 4, 4, 4, 4, 4, 4],
        [17, 17, 17, 17, 17, 17, 14],
        [17, 17, 17, 17, 17, 10, 4],
        [17, 17, 17, 21, 21, 21, 10],
        [17, 17, 10, 4, 10, 17, 17],
        [17, 17, 10, 4, 4, 4, 4],
        [31, 1, 2, 4, 8, 16, 31],
    ];
    let mut font = [[0; 16]; 27];
    for (id, rows) in strokes.iter().enumerate() {
        for (y, &bits) in rows.iter().enumerate() {
            font[id + 1][y * 2] = bits << 3;
        }
    }
    font
}

/// Pixel rows of the period and the double quote that captions may use.
pub(crate) const DOT_ROWS: [u8; 8] = [0, 0, 0, 0, 0, 0x60, 0x60, 0];
pub(crate) const QUOTE_ROWS: [u8; 8] = [0x50, 0x50, 0x50, 0, 0, 0, 0, 0];

// Three menu marks that follow the capitals in a game's tile bank. Text
// codes 91, 92 and 93 select a left pointer, a bead and a right pointer.
// Captions name them as '[', '*' and ']'.
pub(crate) fn marks() -> [[u8; 16]; 3] {
    let strokes = [
        [2, 6, 14, 30, 14, 6, 2],
        [0, 4, 14, 31, 14, 4, 0],
        [8, 12, 14, 15, 14, 12, 8],
    ];
    let mut font = [[0; 16]; 3];
    for (id, rows) in strokes.iter().enumerate() {
        for (y, &bits) in rows.iter().enumerate() {
            font[id][y * 2] = bits << 3;
        }
    }
    font
}

pub(crate) fn verify_caption(
    frame: &crate::emu::RgbImage,
    row: usize,
    text: &str,
) -> Result<(), String> {
    if (frame.width, frame.height) != (256, 224) {
        return Err("expected 256 by 224 game frame".into());
    }
    let glyphs = lettering();
    let marks = marks();
    for y in 0..8 {
        for x in 0_usize..256 {
            let ch = (x / 8).checked_sub(2).and_then(|i| text.as_bytes().get(i));
            let bits = match ch.copied().map(|c| c.to_ascii_uppercase()) {
                Some(c @ b'A'..=b'Z') => glyphs[usize::from(c - b'A' + 1)][2 * y],
                None | Some(b' ') => 0,
                Some(b'.') => DOT_ROWS[y],
                Some(b'"') => QUOTE_ROWS[y],
                Some(b'[') => marks[0][2 * y],
                Some(b'*') => marks[1][2 * y],
                Some(b']') => marks[2][2 * y],
                _ => [0x70, 0x88, 0x08, 0x10, 0x20, 0, 0x20, 0][y],
            };
            let ink = bits & (0x80 >> (x % 8)) != 0;
            if (frame.rgb[(row * 8 + y) * 256 + x][0] > 160) != ink {
                return Err(format!("caption {text:?} differs at {x},{y}"));
            }
        }
    }
    Ok(())
}

/// Decode a single 28-column caption row purely from rendered 256x224 pixels
/// (zero WRAM reads), matching the shared five-by-seven uppercase lettering.
pub(crate) fn read_caption(frame: &crate::emu::RgbImage, row: usize) -> Result<String, String> {
    if (frame.width, frame.height) != (256, 224) || row >= 28 {
        return Err("expected 256 by 224 game frame and row < 28".into());
    }
    let glyphs = lettering();
    let marks = marks();
    let candidates: Vec<(char, [u8; 8])> = (b'A'..=b'Z')
        .map(|c| {
            let mut rows = [0u8; 8];
            for y in 0..8 {
                rows[y] = glyphs[usize::from(c - b'A' + 1)][2 * y];
            }
            (c as char, rows)
        })
        .chain([
            (' ', [0u8; 8]),
            ('.', DOT_ROWS),
            ('"', QUOTE_ROWS),
            ('[', [marks[0][0], marks[0][2], marks[0][4], marks[0][6], marks[0][8], marks[0][10], marks[0][12], marks[0][14]]),
            ('*', [marks[1][0], marks[1][2], marks[1][4], marks[1][6], marks[1][8], marks[1][10], marks[1][12], marks[1][14]]),
            (']', [marks[2][0], marks[2][2], marks[2][4], marks[2][6], marks[2][8], marks[2][10], marks[2][12], marks[2][14]]),
        ])
        .collect();
    let mut out = String::with_capacity(28);
    for col in 0..28 {
        let mut cell = [0u8; 8];
        for (y, dst) in cell.iter_mut().enumerate() {
            let mut bits = 0u8;
            for x in 0..8 {
                if frame.rgb[(row * 8 + y) * 256 + (col + 2) * 8 + x][0] > 160 {
                    bits |= 0x80 >> x;
                }
            }
            *dst = bits;
        }
        let ch = candidates
            .iter()
            .find(|(_, rows)| *rows == cell)
            .map_or('?', |(c, _)| *c);
        out.push(ch);
    }
    Ok(out.trim_end().to_string())
}

pub(crate) fn publish_capture(frame: &crate::emu::RgbImage, path: &Path) -> Result<(), String> {
    match path.extension().and_then(|s| s.to_str()) {
        Some("png") => return rombuild::publish_file(path, &crate::emu::encode_png(frame)?, false),
        Some("ppm") => (),
        _ => return Err("capture must end in .png or .ppm".into()),
    }
    let mut data = b"P6\n256 224\n255\n".to_vec();
    for pixel in &frame.rgb {
        data.extend_from_slice(pixel);
    }
    rombuild::publish_file(path, &data, false)
}
