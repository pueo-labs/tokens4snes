//! Original 256x224 artwork for a tabletop sampler. Native lamp tiles also
//! carry the four track states and the sequencer's moving column.
use crate::scene_tiles;
use std::collections::BTreeMap;
const W: usize = 256;
pub(super) const RGB: [[u16; 3]; 16] = [
    [3, 4, 5],
    [6, 8, 9],
    [9, 12, 12],
    [13, 16, 15],
    [19, 21, 18],
    [23, 23, 19],
    [28, 27, 22],
    [30, 29, 25],
    [11, 6, 4],
    [16, 9, 5],
    [21, 12, 6],
    [27, 17, 8],
    [30, 23, 13],
    [7, 15, 14],
    [14, 21, 18],
    [23, 27, 21],
];
struct Art(Vec<u8>);
impl Art {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u8) {
        for r in y..(y + h).min(224) {
            self.0[r * W + x..r * W + (x + w).min(W)].fill(c);
        }
    }
    fn text(&mut self, x: usize, y: usize, s: &str, scale: usize, c: u8) {
        let glyphs = scene_tiles::lettering();
        for (i, b) in s.bytes().enumerate() {
            if !b.is_ascii_uppercase() {
                continue;
            }
            for row in 0..7 {
                for col in 0..5 {
                    if glyphs[(b - b'A' + 1) as usize][row * 2] & (0x80 >> col) != 0 {
                        self.rect(
                            x + i * 6 * scale + col * scale,
                            y + row * scale,
                            scale,
                            scale,
                            c,
                        );
                    }
                }
            }
        }
    }
    fn dial(&mut self, x: usize, y: usize, pos: usize) {
        for j in 0..23 {
            for i in 0..23 {
                let (dx, dy) = (i as i32 - 11, j as i32 - 11);
                let r = dx * dx + dy * dy;
                let c = if r < 65 {
                    if dx + dy < 0 { 3 } else { 2 }
                } else if r < 98 {
                    1
                } else if r < 122 {
                    5
                } else {
                    continue;
                };
                self.0[(y + j) * W + x + i] = c;
            }
        }
        self.rect(x + pos, y + 3, 2, 6, 12);
    }
}
/// The indexed 256x224 faceplate before it is cut into tiles.
pub(super) fn canvas(echo: bool) -> Vec<u8> {
    let mut a = Art(vec![1; W * 224]);
    // Oiled wood cheeks; a recessed steel faceplate and anodized screws.
    a.rect(3, 3, 250, 218, 8);
    a.rect(4, 4, 248, 215, 9);
    for y in (7..217).step_by(9) {
        a.rect(4, y, 246, 1, 8);
    }
    a.rect(9, 5, 238, 212, 0);
    a.rect(10, 6, 236, 210, 3);
    a.rect(11, 7, 234, 207, 2);
    for (x, y) in [(13, 9), (239, 9), (13, 208), (239, 208)] {
        a.rect(x, y, 3, 3, 5);
        a.rect(x + 1, y, 1, 2, 1);
    }
    a.text(20, 15, "PULSE DECK", 2, 7);
    a.text(21, 34, "NIGHT FERRY", 1, 12);
    if echo {
        // The echo edition names its glass delay beside the score title.
        a.text(99, 34, "GLASS ECHO", 1, 15);
    }
    a.rect(16, 47, 151, 20, 0);
    a.rect(18, 49, 147, 16, 1);
    // Backlit crossing: lit ferry windows, pilings and the broken reflections.
    for x in 19..164 {
        let h = (x * 23 / 17 + x / 7) % 6;
        a.rect(x, 61 - h, 1, h + 1, 2);
    }
    a.rect(64, 55, 48, 4, 13);
    a.rect(71, 51, 30, 4, 13);
    a.rect(79, 49, 10, 2, 13);
    for x in (73..99).step_by(5) {
        a.rect(x, 52, 3, 2, 12);
    }
    for x in (65..110).step_by(7) {
        a.rect(x, 61 + x % 2, 3, 1, 14);
    }
    a.dial(177, 13, 7);
    a.dial(211, 13, 14);
    a.text(172, 39, "HOUSE", 1, 5);
    a.text(212, 39, "BREAK", 1, 5);
    a.text(20, 73, "BAR", 1, 6);
    a.rect(89, 69, 77, 13, 0);
    a.text(18, 91, "PART", 1, 5);
    a.text(80, 91, "SIXTEENTHS", 1, 5);
    a.rect(15, 101, 227, 38, 1);
    for (i, s) in ["KICK", "BASS", "TICK", "GLASS"].iter().enumerate() {
        a.text(22, 104 + i * 8, s, 1, if i % 2 == 0 { 6 } else { 15 });
    }
    a.rect(17, 148, 221, 1, 3);
    for (x, s) in [(26, "ANSWER"), (106, "QUEUED"), (194, "PIN")] {
        a.text(x, 161, s, 1, 6);
    }
    a.text(19, 176, "A ANSWER    B ORIGINAL", 1, 7);
    a.text(19, 188, "X PIN BASS  START RESTART", 1, 5);
    a.text(19, 200, "LEFT HOUSE  RIGHT BREAK", 1, 5);
    a.0
}

pub(super) fn build(echo: bool) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    panel(echo, false)
}
pub(super) fn panel(echo: bool, jam: bool) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut a = Art(canvas(echo));
    if jam {
        a.text(104, 34, "JAM", 1, 15);
        a.text(170, 73, "SAVED", 1, 6);
        a.rect(15, 136, 227, 18, 1);
        a.text(22, 136, "YOU", 1, 12);
        a.text(22, 144, "PILOT", 1, 14);
        a.rect(16, 174, 222, 34, 2);
        a.text(19, 176, "DOWN LOW    Y MID    UP HIGH", 1, 7);
        a.text(225, 144, "R", 1, 6);
        a.text(19, 188, "R LOOP  B CLEAR  X PIN  A ANSWER", 1, 6);
        a.text(19, 200, "SELECT SAVE   L RECALL", 1, 5);
    }
    let mut palette = Vec::new();
    for [r, g, b] in RGB {
        palette.extend((r | g << 5 | b << 10).to_le_bytes());
    }
    let mut tiles = vec![0u8; 32];
    for id in 1..=8 {
        let inner = match id {
            1 => 2,
            2 => 12,
            3 => 14,
            4 => 10,
            5 => 4,
            6 => 11,
            7 => 15,
            _ => 12,
        };
        let mut entry = BTreeMap::new();
        scene_tiles::tile_id(
            &mut entry,
            &mut tiles,
            |x, y| {
                if x == 0 || x == 7 || y == 0 || y == 7 {
                    1
                } else if y == 1 {
                    if id >= 5 { 7 } else { 3 }
                } else if y == 6 {
                    0
                } else {
                    inner
                }
            },
            0,
            0,
        );
    }
    if jam {
        for height in [2, 4, 6] {
            let mut entry = BTreeMap::new();
            scene_tiles::tile_id(
                &mut entry,
                &mut tiles,
                |x, y| {
                    if x == 0 || x == 7 || y == 0 || y == 7 {
                        1
                    } else if y >= 7 - height {
                        if height == 4 { 14 } else { 12 }
                    } else {
                        2
                    }
                },
                0,
                0,
            );
        }
    }
    let mut ids = BTreeMap::new();
    let mut map = vec![0u8; 2048];
    for y in 0..28 {
        for x in 0..32 {
            let id = scene_tiles::tile_id(&mut ids, &mut tiles, |px, py| a.0[py * W + px], x, y);
            map[2 * (y * 32 + x)..2 * (y * 32 + x) + 2].copy_from_slice(&id.to_le_bytes());
        }
    }
    if jam {
        let letters = scene_tiles::lettering();
        for (row, label) in [(28, "REPLACE  SELECT YES  B NO"), (29, "OTHER GAME SAVE")] {
            for (n, letter) in label.bytes().enumerate() {
                let tile = scene_tiles::tile_id(
                    &mut ids,
                    &mut tiles,
                    |x, y| {
                        if letter != b' '
                            && letters[usize::from(letter - b'A' + 1)][2 * y] & (0x80 >> x) != 0
                        {
                            12
                        } else {
                            2
                        }
                    },
                    0,
                    0,
                );
                let offset = (row * 32 + 2 + n) * 2;
                map[offset..offset + 2].copy_from_slice(&tile.to_le_bytes());
            }
        }
    }
    (palette, map, tiles)
}
