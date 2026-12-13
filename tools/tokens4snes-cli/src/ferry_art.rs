//! The east harbor as one 4bpp landscape and shared capital-letter tiles.
use crate::scene_tiles;
use std::collections::BTreeMap;

fn harbor(x: usize, y: usize) -> u8 {
    if !(19..99).contains(&y) {
        return 0;
    }
    let hills = 44 + x.abs_diff(64).min(45) / 3 + ((x + 3) / 13) % 3;
    let mut c = if y < hills {
        2
    } else if y < 63 {
        3
    } else {
        4
    };
    if y < 42 && x.abs_diff(199).pow(2) + y.abs_diff(34).pow(2) < 46 {
        c = 7;
    }
    if (65..99).contains(&y) && (x + (y / 4) * 13) % 39 < 9 && y % 5 == 1 {
        c = 5;
    }
    // Fixed timber pier and a small lighthouse on the headland.
    if (198..=225).contains(&x) && (58..=61).contains(&y)
        || matches!(x,200..=202|218..=220) && (62..=74).contains(&y)
    {
        c = 6;
    }
    if (208..=215).contains(&x) && (36..58).contains(&y) {
        c = 7;
    }
    if (208..=215).contains(&x) && (42..=45).contains(&y) {
        c = 8;
    }
    if (32..=36).contains(&y) && x.abs_diff(212) <= y - 31 {
        c = 6;
    }
    // Ferry hull, wheelhouse, windows and a short stack.
    if (70..=81).contains(&y) && x >= 47 + (y - 70) && x <= 147 - (y - 70) {
        c = 6;
    }
    if (70..=72).contains(&y) && (49..=145).contains(&x) {
        c = 8;
    }
    if (58..=69).contains(&y) && (65..=122).contains(&x) {
        c = 7;
    }
    if (60..=65).contains(&y) && (70..=116).contains(&x) && (x - 70) % 10 < 6 {
        c = 3;
    }
    if (55..=57).contains(&y) && (62..=125).contains(&x) {
        c = 6;
    }
    if (47..=54).contains(&y) && (85..=91).contains(&x) {
        c = 8;
    }
    c
}

pub(super) fn build() -> (Vec<u8>, Vec<u8>) {
    let colors: [u16; 16] = [
        0x1cc6, 0x6f9e, 0x4630, 0x31ca, 0x3927, 0x522e, 0x18a5, 0x639c, 0x21f2, 0x30c6, 0x24a4,
        0x46ff, 0x25b8, 0x632e, 0x2c84, 0x356c,
    ];
    let mut data: Vec<_> = colors.into_iter().flat_map(u16::to_le_bytes).collect();
    let mut ids = BTreeMap::new();
    let mut tiles = Vec::new();
    // Tiles 27 and 28 follow the capitals: a quote mark for radio pieces
    // and the dot that the bank-zero VBlank handler walks while at sea.
    let mut marks = [[0u8; 16]; 2];
    for (y, row) in scene_tiles::QUOTE_ROWS.into_iter().enumerate() {
        marks[0][2 * y] = row;
    }
    for (y, row) in scene_tiles::DOT_ROWS.into_iter().enumerate() {
        marks[1][2 * y] = row;
    }
    for glyph in scene_tiles::lettering().into_iter().chain(marks) {
        let mut plane = [0u8; 32];
        plane[..16].copy_from_slice(&glyph);
        ids.insert(plane, (tiles.len() / 32) as u16);
        tiles.extend(plane);
    }
    for ty in 0..32 {
        for tx in 0..32 {
            let id = scene_tiles::tile_id(&mut ids, &mut tiles, harbor, tx, ty);
            data.extend(id.to_le_bytes());
        }
    }
    for ty in 0..32 {
        for tx in 0..32 {
            let id = scene_tiles::tile_id(&mut ids, &mut tiles, |x, y| evening(x, y, 0), tx, ty);
            data.extend(id.to_le_bytes());
        }
    }
    for ending in 1..=3 {
        for ty in 0..14 {
            for tx in 0..32 {
                let id = scene_tiles::tile_id(
                    &mut ids,
                    &mut tiles,
                    |x, y| evening(x, y, ending),
                    tx,
                    ty,
                );
                data.extend(id.to_le_bytes());
            }
        }
    }
    // Two tap steps, ears up and ears down, painted over the water.
    for pose in [
        [0x36, 0x36, 0x1c, 0x1a, 0x1f, 0xbc, 0x54, 0x26],
        [0, 0x36, 0x36, 0x1c, 0x1a, 0x9f, 0x7c, 0x32],
    ] {
        scene_tiles::tile_id(
            &mut BTreeMap::new(),
            &mut tiles,
            |x, y| {
                if pose[y] & (128 >> x) == 0 {
                    14
                } else if y == 7 {
                    11
                } else {
                    1
                }
            },
            0,
            0,
        );
    }
    // Contiguous 4 by 4 tile stamps for Moon Post. No deduplication
    // across portraits because the native drawer walks consecutive IDs.
    for portrait in STAMPS {
        for ty in 0..4 {
            for tx in 0..4 {
                scene_tiles::tile_id(
                    &mut BTreeMap::new(),
                    &mut tiles,
                    |x, y| stamp_pixel(&portrait, x, y),
                    tx,
                    ty,
                );
            }
        }
    }
    (data, tiles)
}

// Paper lanterns along the jetty and a moonlit path across the water.
fn evening(x: usize, y: usize, ending: usize) -> u8 {
    let mut c = match harbor(x, y) {
        2 if (x * 31 + y * 47).is_multiple_of(197) => 7,
        2 => 9,
        3 if (60..=65).contains(&y) && (70..=116).contains(&x) => 11,
        3 => 10,
        4 if x.abs_diff(199) < y.saturating_sub(60) / 3 && y.is_multiple_of(4) => 8,
        4 => 14,
        5 => 15,
        other => other,
    };
    if (150..=208).contains(&x) {
        let h = 36 + (x - 150) % 20 * (20 - (x - 150) % 20) / 28;
        if y == h {
            c = 6;
        }
        if (x + 2) % 10 < 5 && (h + 1..=h + 6).contains(&y) {
            c = if x % 20 < 10 { 11 } else { 12 };
        }
        if (58..62).contains(&y) || x % 19 < 3 && (62..77).contains(&y) {
            c = 6;
        }
    }
    for (id, pier, coat) in [(1, 170, 12), (2, 186, 13)] {
        let (at, y) = if id == ending {
            (132, y.saturating_sub(12))
        } else {
            (pier, y)
        };
        let d = x.abs_diff(at);
        if d <= 3 && (44..=49).contains(&y) {
            c = if y < 46 { 6 } else { 7 };
        }
        if d <= 2 && (50..55).contains(&y) {
            c = coat;
        }
        if (1..=2).contains(&d) && (55..58).contains(&y) {
            c = 6;
        }
    }
    if ending == 3 {
        for (bow, water) in [(26, 76), (158, 88), (221, 92)] {
            let d = x.abs_diff(bow);
            if y >= water && y < water + 5 && d + y - water < 16 {
                c = if y == water { 8 } else { 6 };
            }
            if (water - 11..water).contains(&y) {
                if d == 0 {
                    c = 6;
                }
                if d <= 3 && (water - 10..water - 4).contains(&y) {
                    c = 11;
                }
                if (6..=9).contains(&d) && y >= water - 6 {
                    c = if y < water - 3 { 7 } else { 12 };
                }
            }
            if y > water + 4 && y < water + 12 && y.is_multiple_of(3) && d <= 3 {
                c = 11;
            }
        }
    }
    c
}

// Seal, gull and cat. Two native pixels per ink dot under a perforated rim.
const STAMPS: [[&str; 16]; 3] = [
    [
        "................",
        "................",
        ".......####.....",
        ".....##wwww#....",
        "....#wwwwwww#...",
        "....#w#www#w#...",
        "....#www##ww#...",
        "...#wwwpwwpw#...",
        "...#wwwwwwww#...",
        "....#wwwwww#....",
        "...#rrryyrrr#...",
        "..#ww#gyyg#ww#..",
        "..#www#gg#www#..",
        "...###gggg###...",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        ".....#####..y...",
        "....#rrrrr#y....",
        "....#yyyyy#.....",
        "..###########...",
        "...#wwwwwww#....",
        "...#www#www#....",
        "...#wwwwwyyyyy..",
        "....#wwwwyyy....",
        "....#wwwww#.....",
        "...#ggwwwww#....",
        "..#gggwwwwww#...",
        "..############..",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "...#........#...",
        "...##......##...",
        "...#r######r#...",
        "...#rryrryrr#...",
        "..#rrryrryrrr#..",
        "..#ry#rrrr#yr#..",
        "..#rrrrwwrrrr#..",
        "..##www##www##..",
        "..#r#wwwwww#r#..",
        "...#rwwwwwwr#...",
        "....#ggyygg#....",
        "...#rrryyrrr#...",
        "................",
        "................",
    ],
];

fn stamp_pixel(stamp: &[&str; 16], x: usize, y: usize) -> u8 {
    let edge = x.min(31 - x).min(y.min(31 - y));
    if edge < 2 {
        return if edge == 0 && (x + y) % 4 < 2 { 9 } else { 1 };
    }
    if edge == 2 {
        return 8;
    }
    match stamp[y / 2].as_bytes()[x / 2] {
        b'#' => 0,
        b'w' => 1,
        b'g' => 13,
        b'r' => 12,
        b'y' => 11,
        b'p' => 8,
        _ => 10,
    }
}
