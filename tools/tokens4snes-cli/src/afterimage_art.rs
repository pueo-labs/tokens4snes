//! Original riverfront listening room, drawn into 4bpp Mode 1 tiles.
use crate::scene_tiles;
use std::collections::BTreeMap;

pub(super) const PALETTE: [[u16; 3]; 16] = [
    [3, 4, 6],
    [5, 6, 9],
    [7, 8, 12],
    [9, 10, 14],
    [13, 13, 16],
    [16, 15, 17],
    [19, 16, 16],
    [22, 18, 16],
    [27, 22, 17],
    [29, 25, 19],
    [13, 8, 8],
    [17, 10, 9],
    [20, 13, 10],
    [8, 12, 13],
    [13, 18, 18],
    [22, 26, 23],
];
fn text(pixels: &mut [u8], x: usize, y: usize, s: &str, scale: usize, ink: u8) {
    let letters = scene_tiles::lettering();
    for (n, b) in s
        .bytes()
        .enumerate()
        .filter(|(_, b)| b.is_ascii_uppercase())
    {
        for row in 0..7 {
            for col in 0..5 {
                if letters[usize::from(b - b'A' + 1)][row * 2] & (0x80 >> col) != 0 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            pixels[(y + row * scale + dy) * 256 + x + (n * 6 + col) * scale + dx] =
                                ink;
                        }
                    }
                }
            }
        }
    }
}
/// Chapter strips 0 to 6, then the Start hint shown at the selector.
pub(super) const CAPTIONS: [&str; 8] = [
    "CHOOSE A TAKE",
    "OPEN WATER",
    "WINDOW LIGHTS",
    "BRIDGE BREAK",
    "THE RETURN",
    "LAST LIGHTS",
    "TAKE COMPLETE",
    "PRESS A B OR Y",
];
/// The take strip names the brief that is playing or just finished.
pub(super) const TAKES: [&str; 4] = ["", "EARLY RETURN", "LATE RETURN", "GLASS FERRY"];
pub(super) const MIX: [&str; 4] = ["FULL MIX", "RHYTHM", "PIANO", "BASS"];

/// One indexed 128 by 8 caption strip, as the cartridge draws it.
pub(super) const QUIZ: [&str; 6] = [
    "BLIND TAKE",
    "LISTEN FOR KICK",
    "A EARLY OR B LATE",
    "RIGHT SELECT NEXT",
    "MISS SELECT RETRY",
    "THREE IN A ROW",
];

pub(super) const STATUS: [&str; 8] = [
    "UP KEEP AT END",
    "DOWN PLAY SAVED",
    "UP KEEP THIS TAKE",
    "UP AGAIN TO REPLACE",
    "SAVED MIX",
    "KEPT  DOWN PLAY",
    "THREE TO WIN",
    "OTHER GAME SAVE",
];

pub(super) fn strip(caption: &str) -> Vec<u8> {
    let mut line = vec![2; 256 * 8];
    text(&mut line, 1, 1, caption, 1, 9);
    line
}

pub(super) fn ferry_pixel(phase: usize, x: usize, y: usize) -> Option<u8> {
    if x == 157 || x == 158 {
        return None;
    }
    let dx = x.checked_sub(72 + 4 * phase)?;
    match (dx, y) {
        (12, 0) => Some(9),
        (11..=13, 1) | (6..=16, 2) => Some(1),
        (7 | 9 | 11 | 14 | 15, 3) => Some(9),
        (6..=16, 3) | (3..=19, 4) => Some(2),
        (4..=18, 5) => Some(11),
        (5..=17, 6) => Some(1),
        (0..=3, 6) | (8..=9 | 13..=15, 7) => Some(14),
        _ => None,
    }
}

pub(super) fn build() -> (Vec<u8>, usize) {
    let mut scene = vec![1u8; 256 * 224];
    for y in 0..224 {
        for x in 0..256 {
            let a = &mut scene[y * 256 + x];
            if (9..247).contains(&x) && (8..111).contains(&y) {
                *a = if y < 35 {
                    2
                } else if y < 67 {
                    3
                } else {
                    5
                };
                let dx = x as i32 - 193;
                let dy = y as i32 - 32;
                if dx * dx + dy * dy < 15 * 15 {
                    *a = 9;
                }
                let hill = 78 - (x / 4 + ((x / 31) % 2) * 5) % 13;
                if y >= hill {
                    *a = 4;
                }
                let block = x / 19;
                let top = 67 + (block * 17 + 3) % 22;
                if y >= top && x % 19 < 17 {
                    *a = 2;
                    if (y - top) % 9 < 3 && (x % 19) % 7 < 2 && (block + y / 9) % 4 != 0 {
                        *a = 7;
                    }
                }
                if y > 95 {
                    *a = 13;
                    if y % 4 == 0 && (x / 9 + y / 4) % 9 < 2 {
                        *a = 14;
                    }
                }
                if x == 69 || x == 70 || x == 157 || x == 158 || y == 52 || y == 53 {
                    *a = 0;
                }
            }
            if (8..248).contains(&x) && (109..115).contains(&y) {
                *a = if y == 109 { 7 } else { 10 };
            }
            if (9..247).contains(&x) && (116..186).contains(&y) {
                *a = if y == 116 || y == 185 { 4 } else { 2 };
            }
            if (14..68).contains(&x) && (78..108).contains(&y) {
                *a = if x == 14 || y == 78 { 6 } else { 1 };
                let dx = x as i32 - 40;
                let dy = (y as i32 - 92) * 2;
                let r = dx * dx + dy * dy;
                if r < 23 * 23 {
                    *a = if r < 6 * 6 {
                        12
                    } else if r % 13 < 3 {
                        4
                    } else {
                        2
                    };
                }
                if x == 59 && (83..97).contains(&y) || (50..60).contains(&x) && y == 97 {
                    *a = 8;
                }
            }
        }
    }
    text(&mut scene, 15, 14, "AFTERIMAGE", 2, 9);
    text(&mut scene, 16, 32, "SESSIONS", 1, 8);
    text(&mut scene, 13, 121, "THE RIVER ROOM", 1, 15);
    text(&mut scene, 16, 145, "BARS", 1, 7);
    text(&mut scene, 20, 162, "TAKE", 1, 7);
    text(
        &mut scene,
        15,
        189,
        "A EARLY   B LATE   Y GLASS FERRY",
        1,
        9,
    );
    text(&mut scene, 20, 177, "HEAR", 1, 7);
    text(
        &mut scene,
        15,
        200,
        "HOLD L KEYS   R BEAT   BOTH BASS",
        1,
        14,
    );
    text(
        &mut scene,
        15,
        211,
        "SELECT QUIZ   START REPLAY   X STOP",
        1,
        9,
    );
    let mut tiles = Vec::new();
    let mut ids = BTreeMap::new();
    let mut map = vec![0; 2048];
    for y in 0..28 {
        for x in 0..32 {
            let id = scene_tiles::tile_id(&mut ids, &mut tiles, |u, v| scene[256 * v + u], x, y);
            map[(y * 32 + x) * 2..(y * 32 + x) * 2 + 2].copy_from_slice(&id.to_le_bytes());
        }
    }
    let mut payload = Vec::new();
    for [r, g, b] in PALETTE {
        payload.extend((r | g << 5 | b << 10).to_le_bytes());
    }
    payload.extend(map);
    for caption in CAPTIONS
        .iter()
        .chain(&TAKES)
        .chain(&MIX)
        .chain(&QUIZ)
        .chain(&STATUS)
    {
        let line = strip(caption);
        for x in 0..16 {
            payload.extend(
                scene_tiles::tile_id(&mut ids, &mut tiles, |u, v| line[256 * v + u], x, 0)
                    .to_le_bytes(),
            );
        }
    }
    for color in [4, 8, 2] {
        payload.extend(
            scene_tiles::tile_id(
                &mut ids,
                &mut tiles,
                |x, y| {
                    if (1..7).contains(&x) && (2..6).contains(&y) {
                        color
                    } else {
                        2
                    }
                },
                0,
                0,
            )
            .to_le_bytes(),
        );
    }
    // The ferry passes behind the window frame. Restore the exact original
    // river on stop. Each of 32 half-bars advances the boat by four pixels.
    for phase in 0..32 {
        let mut row = scene[96 * 256..104 * 256].to_vec();
        for y in 0..8 {
            for x in 72..240 {
                if let Some(ink) = ferry_pixel(phase, x, y) {
                    row[y * 256 + x] = ink;
                }
            }
        }
        for x in 9..30 {
            payload.extend(
                scene_tiles::tile_id(&mut ids, &mut tiles, |u, v| row[256 * v + u], x, 0)
                    .to_le_bytes(),
            );
        }
    }
    let n = tiles.len();
    payload.extend(tiles);
    (payload, n)
}
