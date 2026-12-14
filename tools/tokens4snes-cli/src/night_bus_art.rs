//! Night Bus, drawn into 4bpp Mode 1 tiles.
use crate::scene_tiles;
use std::collections::BTreeMap;

pub(super) const PALETTE: [[u16; 3]; 16] = [
    [2, 2, 6],
    [4, 4, 10],
    [6, 6, 13],
    [9, 8, 16],
    [13, 11, 18],
    [16, 15, 17],
    [19, 16, 16],
    [22, 18, 16],
    [27, 22, 17],
    [31, 27, 19],
    [13, 8, 8],
    [17, 10, 9],
    [25, 12, 9],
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
pub(super) const LABELS: [&str; 15] = [
    "CHOOSE A RECORD",
    "SALT AIR   HOUSE",
    "SLIPSTREAM   DNB",
    "BLUE HOUR   SWING",
    "FULL MIX",
    "SNARE ROLL",
    "DRUM CUT",
    "DRUM CUT",
    "NO CUE",
    "SNARE BUILD",
    "DRUM CUT",
    "DRUM FILL",
    "BUILD   ONE BAR",
    "CUT     ONE BAR",
    "FILL    ONE BAR",
];
pub(super) fn strip(caption: &str) -> Vec<u8> {
    let mut line = vec![2; 256 * 8];
    text(&mut line, 1, 1, caption, 1, 9);
    line
}

pub(super) fn build() -> (Vec<u8>, usize) {
    let mut scene = vec![1u8; 256 * 224];
    for y in 0..224 {
        for x in 0..256 {
            let a = &mut scene[y * 256 + x];
            if y < 110 {
                *a = match y {
                    0..=23 => 2,
                    24..=39 => 3,
                    40..=55 => 4,
                    56..=71 => 6,
                    72..=87 => 7,
                    _ => 1,
                };
                if y < 50 && (x * 31 + y * 17) % 401 == 0 {
                    *a = 8;
                }
                let dx = x as i32 - 199;
                let dy = y as i32 - 45;
                if dx * dx + dy * dy <= 22 * 22 && (y < 48 || y % 4 != 0) {
                    *a = 9;
                }
                let roof = 51 + (x / 16 * 11 + 5) % 27;
                if y >= roof && x % 16 < 15 {
                    *a = 1;
                    if x % 4 == 1 && y % 6 < 3 && (x / 4 + y / 6) % 3 == 0 {
                        *a = 8;
                    }
                }
                if y >= 87 {
                    *a = 0;
                }
                if y == 102 && x % 48 < 24 {
                    *a = 6;
                }
                if (74..178).contains(&x) && (61..94).contains(&y) {
                    *a = match y {
                        61..=63 => 9,
                        64..=80 => 13,
                        81..=85 => 15,
                        86..=88 => 12,
                        _ => 14,
                    };
                    if (66..79).contains(&y) && x % 14 < 12 {
                        *a = if x % 14 + y % 13 < 8 { 7 } else { 8 };
                    }
                    if (88..100).contains(&x) && y >= 66 {
                        *a = if x % 6 == 4 { 13 } else { 3 };
                    }
                    if y == 89 && x > 172 {
                        *a = 9;
                    }
                }
                for wheel in [112i32, 158] {
                    let r = (x as i32 - wheel).pow(2) + (y as i32 - 93).pow(2);
                    if r <= 36 {
                        *a = if r <= 9 { 5 } else { 0 };
                    }
                }
                if (178..210).contains(&x) && (90..=94).contains(&y) && x % 2 == y % 2 {
                    *a = 7;
                }
            }
            if (12..244).contains(&x) && (113..184).contains(&y) {
                *a = 2;
            }
        }
    }
    text(&mut scene, 18, 16, "NIGHT BUS", 2, 9);
    text(&mut scene, 19, 36, "LAST RUN TO THE SEA", 1, 15);
    text(&mut scene, 20, 121, "SIDE", 1, 14);
    text(&mut scene, 20, 137, "HITS", 1, 14);
    text(&mut scene, 20, 145, "BARS", 1, 14);
    text(&mut scene, 20, 161, "LIVE", 1, 14);
    text(&mut scene, 20, 169, "NEXT", 1, 14);
    text(
        &mut scene,
        17,
        187,
        "A HOUSE   B DNB   Y SWING   X STOP",
        1,
        9,
    );
    text(
        &mut scene,
        17,
        198,
        "HOLD L CUT DRUMS   R SNARE ROLL",
        1,
        15,
    );
    text(
        &mut scene,
        17,
        209,
        "UP CUT  DOWN BUILD  RIGHT FILL  RETAP",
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
    for caption in LABELS {
        let line = strip(caption);
        for x in 0..16 {
            payload.extend(
                scene_tiles::tile_id(&mut ids, &mut tiles, |u, v| line[256 * v + u], x, 0)
                    .to_le_bytes(),
            );
        }
    }
    for color in [4, 8] {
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
    let n = tiles.len();
    payload.extend(tiles);
    (payload, n)
}
