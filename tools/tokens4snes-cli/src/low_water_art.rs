//! Original Mode 1 shoreline. Three maps share one deduplicated pattern bank.
use std::collections::BTreeMap;
type Strip = [[u8; 512]; 80];

// Backdrop, outline, deep water, middle water, foam, sky, cloud, cream,
// leaf shadow, leaf, leaf light, timber, ochre, brick, tile, gold.
const RGB: [[u8; 3]; 16] = [
    [20, 36, 55],
    [34, 42, 57],
    [45, 88, 114],
    [64, 128, 147],
    [125, 180, 178],
    [132, 184, 198],
    [226, 215, 181],
    [255, 238, 196],
    [51, 85, 71],
    [96, 129, 79],
    [163, 173, 88],
    [107, 68, 56],
    [193, 138, 82],
    [141, 61, 56],
    [201, 85, 53],
    [251, 192, 85],
];

fn rect(p: &mut Strip, x: usize, y: usize, w: usize, h: usize, c: u8) {
    for row in &mut p[y..y + h] {
        row[x..x + w].fill(c);
    }
}

fn house(p: &mut Strip, x: usize, y: usize, w: usize) {
    rect(p, x, y, w, 26, 1);
    rect(p, x + 1, y + 2, w - 2, 22, 12);
    rect(p, x + 2, y + 4, w - 5, 17, 6);
    rect(p, x + w - 10, y - 16, 6, 12, 11);
    rect(p, x + w - 11, y - 17, 8, 3, 1);
    for j in 0..12 {
        let off = 11 - j;
        rect(
            p,
            x + off - 3,
            y + j - 10,
            w + 6 - off * 2,
            1,
            [1, 14, 14, 13][j % 4],
        );
    }
    for off in [4, w - 12] {
        rect(p, x + off, y + 8, 8, 10, 11);
        rect(p, x + off + 1, y + 9, 6, 7, 15);
        rect(p, x + off + 3, y + 9, 1, 7, 11);
        rect(p, x + off + 1, y + 12, 6, 1, 11);
    }
    rect(p, x + w / 2 - 4, y + 8, 8, 16, 11);
    rect(p, x + w / 2 - 3, y + 9, 6, 15, 1);
}

fn neighbor(p: &mut Strip, x: usize, y: usize, coat: u8) {
    for dx in [0, 4] {
        rect(p, x + dx, y + 8, 2, 6, 1);
    }
    rect(p, x - 1, y + 4, 8, 7, 1);
    rect(p, x, y + 5, 6, 5, coat);
    rect(p, x, y, 6, 5, 11);
    rect(p, x + 1, y + 1, 5, 4, 12);
    rect(p, x + 4, y + 2, 1, 1, 1);
    rect(p, x - 1, y, 9, 1, 15);
    rect(p, x, y - 2, 6, 2, 15);
}

fn view(scene: usize) -> Box<Strip> {
    let mut p = Box::new([[5; 512]; 80]);
    for (y, row) in p.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let ridge = (x % 64).abs_diff(32) / 3 + 17 + (x / 32) % 4;
            if (x.abs_diff(227)).pow(2) + y.abs_diff(12).pow(2) < 54 {
                *v = 7;
            }
            if y >= ridge {
                *v = 4;
            }
            if y >= ridge + 7 {
                *v = 3;
            }
            if y >= 35 {
                *v = 8;
            }
            if y >= 42 {
                *v = if y > 65 { 2 } else { 3 };
            }
            if y >= 42 && (x + (y * 9) % 32) % 32 < 9 && y % 4 == 2 {
                *v = 4;
            }
        }
    }
    for x in [10, 90, 142, 265, 352, 438] {
        rect(&mut p, x, 10, 38, 2, 6);
        rect(&mut p, x + 9, 7, 16, 4, 7);
        rect(&mut p, x + 18, 5, 8, 5, 7);
    }
    for x in (8..508).step_by(18) {
        for j in 0..20 {
            let w = j / 3;
            rect(&mut p, x - w, 22 + j, 1 + 2 * w, 1, 8);
            rect(&mut p, x - w, 22 + j, w, 1, 9);
        }
    }
    for x in [16, 70, 408, 460] {
        house(&mut p, x, 27, 36);
    }
    // Jetty and flood wall.
    for x in (130..405).step_by(12) {
        rect(&mut p, x, 54, 4, 17, 1);
        rect(&mut p, x, 54, 2, 16, 11);
    }
    rect(&mut p, 128, 52, 280, 6, 1);
    rect(&mut p, 129, 52, 278, 2, 12);
    rect(&mut p, 129, 54, 278, 2, 11);
    house(&mut p, 159, 28, 48);
    for i in 0..8 {
        rect(
            &mut p,
            162 + i * 5,
            34,
            5,
            6,
            if i % 2 == 0 { 13 } else { 7 },
        );
    }
    house(&mut p, 367, 28, 42);
    // Lock gate, counterweight beam, brass wheel and spillway.
    for x in [235, 270] {
        rect(&mut p, x, 21, 8, 44, 1);
        rect(&mut p, x + 1, 23, 5, 41, 11);
        rect(&mut p, x + 1, 23, 2, 41, 12);
    }
    rect(&mut p, 232, 19, 49, 5, 1);
    rect(&mut p, 232, 19, 49, 2, 12);
    for x in [246, 265] {
        rect(&mut p, x, 23, 1, 23, 1);
    }
    let y = [39, 45, 26][scene];
    for i in 0..5 {
        rect(&mut p, 243, y + i * 4, 27, 4, 11);
        rect(&mut p, 243, y + i * 4, 27, 1, 12);
    }
    if scene == 2 {
        for i in 0..4 {
            rect(&mut p, 243 + i * 6, 47 + i % 2 * 2, 4, 14, 4);
        }
        rect(&mut p, 243, 60, 27, 2, 7);
    }
    // Ferry sits in silt or floats high, with bunting only on the crossing.
    let y = [53, 59, 48][scene];
    if scene == 1 {
        rect(&mut p, 73, 62, 74, 8, 11);
        rect(&mut p, 79, 62, 62, 2, 12);
    }
    for i in 0..8 {
        rect(
            &mut p,
            86 + i,
            y + i,
            52 - 2 * i,
            1,
            if i < 2 {
                15
            } else if i == 7 {
                1
            } else {
                13
            },
        );
    }
    rect(&mut p, 99, y - 9, 25, 9, 6);
    rect(&mut p, 97, y - 11, 29, 3, 11);
    for x in [101, 108, 115] {
        rect(&mut p, x, y - 7, 5, 5, 2);
    }
    rect(&mut p, 113, y - 24, 2, 14, 1);
    if scene == 2 {
        rect(&mut p, 115, y - 24, 11, 6, 14);
    }
    // Seed rows and salt damage.
    rect(&mut p, 282, 42, 82, 10, 9);
    for j in 0..3 {
        rect(&mut p, 282, 56 + 7 * j, 84, 6, 11);
        rect(
            &mut p,
            282,
            56 + 7 * j,
            84,
            1,
            if scene == 2 { 7 } else { 12 },
        );
        for x in (286..365).step_by(8) {
            let y = 57 + 7 * j;
            match scene {
                1 => {
                    rect(&mut p, x, y - 5, 2, 7, 8);
                    rect(&mut p, x - 3, y - 4, 4, 3, 10);
                    rect(&mut p, x + 1, y - 6, 3, 3, 9);
                }
                2 => rect(&mut p, x, y, 4, 2, 6),
                _ => rect(&mut p, x, y - 1, 2, 2, 10),
            }
        }
    }
    for (x, c) in [(137, 3), (191, 7), (224, 14), (320, 10), (380, 13)] {
        neighbor(&mut p, x, 38, c);
    }
    p
}

pub(super) fn pack() -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    for i in 0..32 {
        let [r, g, b] = RGB[match i {
            25 => 7,
            29 => 15,
            0..=15 => i,
            _ => 0,
        }]
        .map(|v| u16::from(v >> 3));
        out.extend((r | (g << 5) | (b << 10)).to_le_bytes());
    }
    let mut patterns = BTreeMap::new();
    let mut tiles = vec![0u8; 32];
    let mut maps = Vec::new();
    for scene in 0..3 {
        let p = view(scene);
        for half in [0, 32] {
            for y in 0..10 {
                for x in half..half + 32 {
                    let mut tile = [0u8; 32];
                    for j in 0..8 {
                        for i in 0..8 {
                            let color = p[y * 8 + j][x * 8 + i];
                            for plane in 0..4 {
                                tile[plane / 2 * 16 + j * 2 + plane % 2] |=
                                    ((color >> plane) & 1) << (7 - i);
                            }
                        }
                    }
                    let id = patterns.entry(tile).or_insert_with(|| {
                        let id = (tiles.len() / 32) as u16;
                        tiles.extend(tile);
                        id
                    });
                    maps.extend(id.to_le_bytes());
                }
            }
        }
    }
    let bytes = tiles.len();
    out.extend(tiles);
    let mut glyphs = [0; 1536];
    for (j, g) in crate::scene_tiles::lettering().iter().enumerate().skip(1) {
        glyphs[(64 + j) * 16..(65 + j) * 16].copy_from_slice(g);
    }
    out.extend(glyphs);
    out.extend(maps);
    (out, bytes)
}
