//! Pixel receipts for character interactions on the Tools page.

use super::art;
use crate::chat_desk::{Page, check_pose, color, compare};
use crate::chat_font;
use crate::emu::{EmuFrame, RgbImage, crop_black};

const WIDTH: usize = 256;
const HEIGHT: usize = 224;
const LINE: usize = 30;
const INK: u16 = 0x433d;
const GOLD: u16 = 0x129f;

fn active(frame: &EmuFrame) -> Result<RgbImage, String> {
    let image = crop_black(frame);
    if image.width as usize != WIDTH
        || image.height as usize != HEIGHT
        || image.rgb.len() != WIDTH * HEIGHT
    {
        return Err("missing character Tools framebuffer".into());
    }
    Ok(image)
}

fn verify_mara(image: &RgbImage, pose: usize) -> Result<(), String> {
    for y in 40..72 {
        for x in 208..224 {
            let expected =
                art::color(2, pose, x - 208, y - 40).unwrap_or_else(|| color(Page::Tools, x, y));
            compare(x, y, expected, &image.rgb[y * WIDTH + x])
                .map_err(|e| format!("Mara pose {pose}: {e}"))?;
        }
    }
    Ok(())
}

pub(super) fn verify(
    frame: &EmuFrame,
    actor: u8,
    pose: usize,
    lines: &[(usize, &[u8])],
) -> Result<(), String> {
    if pose > 2 {
        return Err(format!("unknown character pose {pose}"));
    }
    let image = active(frame)?;
    match actor {
        0 | 1 => check_pose(frame, pose)?,
        2 => verify_mara(&image, pose)?,
        _ => return Err(format!("unknown chat actor {actor}")),
    }
    for &(row, cells) in lines {
        if row >= HEIGHT / 8 || cells.len() != LINE {
            return Err(format!("invalid Tools text row {row}"));
        }
        for (column, &tile) in cells.iter().enumerate() {
            let glyph = chat_font::rows(tile)
                .ok_or_else(|| format!("unknown Tools tile {tile} on row {row}"))?;
            for (dy, bits) in glyph.into_iter().enumerate() {
                for dx in 0..8 {
                    let x = 8 * (column + 1) + dx;
                    let y = 8 * row + dy;
                    let expected = if bits & (0x80 >> dx) == 0 {
                        color(Page::Tools, x, y)
                    } else if row == 21 {
                        GOLD
                    } else {
                        INK
                    };
                    compare(x, y, expected, &image.rgb[y * WIDTH + x])
                        .map_err(|e| format!("actor {actor} Tools row {row}: {e}"))?;
                }
            }
        }
    }
    Ok(())
}

fn recorded_tiles(text: &str) -> [u8; LINE] {
    let mut tiles = [0; LINE];
    for (tile, character) in tiles.iter_mut().zip(text.chars()) {
        *tile = chat_font::tile(character);
    }
    tiles
}

pub(crate) fn recorded_mara(frame: &EmuFrame) -> Result<(), String> {
    verify(
        frame,
        2,
        2,
        &[
            (3, &recorded_tiles("HALF OF SEVEN")),
            (21, &recorded_tiles("MARA  CALCULATOR")),
            (23, &recorded_tiles("3 R 1")),
        ],
    )?;
    let image = active(frame)?;
    // Each cap starts above the letter's tile row. Check the bevel and
    // cap face there, outside the movable gold cursor and its key glyph.
    for (row, count) in [10, 9, 7].into_iter().enumerate() {
        for key in 0..count {
            let x = 11 + 16 * key;
            let y = 44 + 16 * row;
            for (x, y) in [(x, y), (x + 1, y + 1), (x + 13, y + 1)] {
                compare(x, y, color(Page::Tools, x, y), &image.rgb[y * WIDTH + x])
                    .map_err(|e| format!("missing calculator keyboard: {e}"))?;
            }
        }
    }
    Ok(())
}
