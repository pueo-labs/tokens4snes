//! The reading page lives on BG2. BG1 holds the mutable type and gauge.
use std::collections::BTreeMap;

pub(crate) const INK: u16 = 0x28c3;
pub(crate) const ACCENT: u16 = 0x2185;
const SEA: u16 = 0x38c2;
const PAPER: u16 = 0x5f9f;
const GOLD: u16 = 0x235f;
const PINE: u16 = 0x35a4;
const SKY: u16 = 0x62ad;
const FOAM: u16 = 0x7bb6;
const PALE: u16 = 0x4793;
const SETS: [[u16; 3]; 4] = [
    [PAPER, PALE, ACCENT],
    [PINE, GOLD, PAPER],
    [SEA, SKY, FOAM],
    [SKY, SEA, GOLD],
];

// Five columns with one row for descenders. ASCII tiles 64 to 127.
const SMALL: [[u8; 8]; 26] = [
    [0, 0, 14, 1, 15, 17, 15, 0],
    [16, 16, 30, 17, 17, 17, 30, 0],
    [0, 0, 15, 16, 16, 16, 15, 0],
    [1, 1, 15, 17, 17, 17, 15, 0],
    [0, 0, 14, 17, 31, 16, 14, 0],
    [6, 8, 28, 8, 8, 8, 8, 0],
    [0, 0, 15, 17, 17, 15, 1, 14],
    [16, 16, 30, 17, 17, 17, 17, 0],
    [4, 0, 12, 4, 4, 4, 14, 0],
    [2, 0, 6, 2, 2, 2, 18, 12],
    [16, 16, 18, 20, 24, 20, 18, 0],
    [12, 4, 4, 4, 4, 4, 14, 0],
    [0, 0, 26, 21, 21, 17, 17, 0],
    [0, 0, 30, 17, 17, 17, 17, 0],
    [0, 0, 14, 17, 17, 17, 14, 0],
    [0, 0, 30, 17, 17, 30, 16, 16],
    [0, 0, 15, 17, 17, 15, 1, 1],
    [0, 0, 22, 25, 16, 16, 16, 0],
    [0, 0, 15, 16, 14, 1, 30, 0],
    [8, 8, 30, 8, 8, 8, 6, 0],
    [0, 0, 17, 17, 17, 19, 13, 0],
    [0, 0, 17, 17, 17, 10, 4, 0],
    [0, 0, 17, 17, 21, 21, 10, 0],
    [0, 0, 17, 10, 4, 10, 17, 0],
    [0, 0, 17, 17, 17, 15, 1, 14],
    [0, 0, 31, 2, 4, 8, 31, 0],
];
const MARKS: &[u8] = b".,?!'\"-";
pub(crate) fn tile(c: char) -> u8 {
    match c {
        ' ' => 0,
        'a'..='z' | 'A'..='Z' => c as u8,
        _ => match MARKS.iter().position(|&v| char::from(v) == c).unwrap_or(2) {
            0 => 91,
            1 => 92,
            2 => 93,
            3 => 94,
            4 => 95,
            5 => 96,
            _ => 123,
        },
    }
}
pub(crate) fn glyph(c: char) -> [u8; 8] {
    match tile(c) {
        0 => [0; 8],
        n @ 65..=90 => {
            let f = crate::scene_tiles::lettering();
            return std::array::from_fn(|i| f[usize::from(n - 64)][2 * i] >> 1);
        }
        n @ 97..=122 => SMALL[usize::from(n - 97)],
        91 => [0, 0, 0, 0, 0, 6, 6, 0],
        92 => [0, 0, 0, 0, 0, 6, 6, 4],
        94 => [4, 4, 4, 4, 4, 0, 4, 0],
        95 => [4, 4, 8, 0, 0, 0, 0, 0],
        96 => [10, 10, 10, 0, 0, 0, 0, 0],
        123 => [0, 0, 0, 14, 0, 0, 0, 0],
        _ => [14, 17, 1, 2, 4, 0, 4, 0],
    }
    .map(|x| x << 2)
}

// A small fjord below the page. Each band occupies whole tile rows.
pub(crate) fn paper(x: usize, y: usize) -> (usize, usize) {
    let x = x as i32;
    let y = y as i32;
    match y {
        0..=15 => (2, if y == 1 { 2 } else { 1 }),
        16..=39 => {
            let gold = (8..36).contains(&x) && (21..34).contains(&y);
            let label = (9..33).contains(&x)
                && (24..32).contains(&y)
                && glyph(char::from(b"YOU"[((x - 9) / 8) as usize]))[(y - 24) as usize]
                    & (128 >> ((x - 9) % 8))
                    != 0;
            (
                1,
                if label {
                    1
                } else if gold || y == 39 {
                    2
                } else {
                    1
                },
            )
        }
        40..=175 => (
            0,
            if !(3..253).contains(&x) {
                3
            } else if y == 49 || x == 4 || x == 251 {
                2
            } else {
                1
            },
        ),
        176..=191 => {
            let ridge = [
                (5, 175),
                (39, 181),
                (79, 177),
                (104, 185),
                (187, 180),
                (220, 182),
                (252, 174),
            ]
            .into_iter()
            .map(|(a, b)| b + (x - a).abs() / 3 + ((x * 7) % 5) / 3)
            .min()
            .unwrap();
            (
                3,
                if y >= ridge || y >= 190 {
                    2
                } else if (x - 143).pow(2) + (y - 187).pow(2) < 76 {
                    3
                } else {
                    1
                },
            )
        }
        _ => (
            2,
            if y == 204 {
                2
            } else if y >= 208 && (x + 3 * y) % 37 < 9 && y % 3 == 0 {
                if (x - 143).abs() < 18 { 3 } else { 2 }
            } else {
                1
            },
        ),
    }
}
fn desk(x: usize, y: usize) -> (usize, usize) {
    match y {
        0..=39 => (2, if matches!(y, 1 | 18) { 2 } else { 1 }),
        40..=95 => {
            if (44..92).contains(&y) && (11..11 + 16 * [10, 9, 7][(y - 44) / 16]).contains(&x) {
                let (u, v) = ((x - 11) % 16, (y - 44) % 16);
                if u < 14 && v < 13 {
                    return (2, if u == 13 || v == 12 { 2 } else { 1 });
                }
            }
            (2, 1)
        }
        96..=175 => (
            2,
            if matches!(y, 96 | 130 | 146 | 164) {
                2
            } else {
                1
            },
        ),
        176..=191 => (1, 1),
        192..=207 => paper(x, y - 16),
        _ => paper(x, y),
    }
}
pub(crate) fn backdrop(x: usize, y: usize) -> u16 {
    let (set, index) = paper(x, y);
    SETS[set][index - 1]
}
pub(crate) fn install(rom: &mut [u8]) -> Result<(), String> {
    let mut data = vec![];
    for color in [0, INK, 0, 0, 0, ACCENT, 0, 0, 0, GOLD, 0, 0] {
        data.extend(color.to_le_bytes());
    }
    for set in SETS {
        for color in [0, set[0], set[1], set[2]] {
            data.extend(color.to_le_bytes());
        }
    }
    let mut font = [0u8; 1024];
    for c in (32u8..127).map(char::from).filter(|&c| c != ' ') {
        for (y, v) in glyph(c).into_iter().enumerate() {
            font[16 * usize::from(tile(c) - 64) + 2 * y] = v;
        }
    }
    data.extend(font);
    let mut tiles = BTreeMap::new();
    let mut patterns = Vec::new();
    for surface in [paper, desk] {
        for ty in 0..28 {
            for tx in 0..32 {
                let mut bits = [0u8; 16];
                for y in 0..8 {
                    for x in 0..8 {
                        let (_, ink) = surface(tx * 8 + x, ty * 8 + y);
                        for p in 0..2 {
                            bits[y * 2 + p] |= (((ink >> p) & 1) as u8) << (7 - x);
                        }
                    }
                }
                let id = *tiles.entry(bits).or_insert_with(|| {
                    patterns.extend(bits);
                    (patterns.len() / 16 - 1) as u16
                });
                let attr = id | ((surface(tx * 8, ty * 8).0 as u16) << 10);
                data.extend(attr.to_le_bytes());
            }
        }
    }
    if patterns.len() > 2560 {
        return Err(format!("reading page needs {} tiles", tiles.len()));
    }
    patterns.resize(2560, 0);
    data.extend(patterns);
    crate::pulse::put(rom, b"READING-PAGE\0", &data)
}
