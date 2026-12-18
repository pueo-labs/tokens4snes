//! Native mode 0 backgrounds. A shared dictionary keeps the four maps
//! in the keyboard bank. All PPU addresses are word addresses.
use std::collections::BTreeMap;

const SKY: u16 = rgb(2, 4, 10);
const BLUE: u16 = rgb(3, 8, 14);
const SEA: u16 = rgb(3, 7, 14);
const COPPER: u16 = rgb(22, 13, 7);
const GOLD: u16 = rgb(31, 24, 12);
const ICE: u16 = rgb(15, 23, 26);
const SLATE: u16 = rgb(7, 13, 19);
const NIGHT: u16 = rgb(1, 3, 8);
const fn rgb(r: u16, g: u16, b: u16) -> u16 {
    r | (g << 5) | (b << 10)
}
const PALETTES: [[u16; 3]; 8] = [
    [SKY, COPPER, GOLD],
    [BLUE, SLATE, ICE],
    [SKY, SLATE, ICE],
    [SKY, rgb(7, 12, 21), ICE],
    [rgb(7, 12, 21), rgb(9, 17, 23), GOLD],
    [rgb(9, 17, 23), SLATE, NIGHT],
    [SLATE, SEA, ICE],
    [rgb(9, 17, 23), GOLD, NIGHT],
];

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Page {
    Edit,
    Tools,
    Read,
    Reply,
    Long,
}

fn border(x: i32, y: i32, top: i32, bottom: i32) -> usize {
    let u = x.min(255 - x);
    let v = (y - top).min(bottom - y);
    if u < 8 && v < 8 {
        let d = (u - 4).abs() + (v - 4).abs();
        return match d {
            0 | 3 => 3,
            2 => 2,
            _ => 1,
        };
    }
    match u.min(v) {
        2 => 3,
        4 => 2,
        _ => 1,
    }
}

// The ship's sail and high stem are built in whole pixels. A single
// palette covers the boat and the small patches of reflected moonlight.
fn ship(x: i32, y: i32) -> usize {
    let u = x - 140;
    let v = y - 130;
    let hull = (v == 23 && (0..=53).contains(&u))
        || ((24..=29).contains(&v) && (v - 23..=76 - v).contains(&u))
        || ((18..=23).contains(&v) && (u == v - 23 || u == 76 - v))
        || (v == 17 && matches!(u,-7..=-5|58..=60));
    if hull {
        if v == 24 || (v == 26 && (8..=46).contains(&u) && u % 6 == 2) {
            2
        } else {
            3
        }
    } else if u == 25 && (-5..23).contains(&v) {
        3
    } else if (-5..-2).contains(&v) && (26..=34).contains(&u) {
        2
    } else if (0..=19).contains(&v) && (11..=39).contains(&(u - (v - 10).abs() / 4)) {
        if (u - (v - 10).abs() / 4) % 8 < 4 {
            2
        } else {
            3
        }
    } else if v >= 30 && (u + v * 2).rem_euclid(27) < 7 && v % 4 == 2 {
        if v < 35 { 3 } else { 2 }
    } else {
        1
    }
}

fn pixel(page: Page, x: i32, y: i32) -> (usize, usize) {
    let compact = matches!(page, Page::Reply | Page::Long);
    if y < 16 {
        let u = x.min(255 - x);
        let ornament = compact && (u - 72).abs() + (y - 11).abs() <= 3;
        return (
            0,
            if ornament || (y == 11 && compact && u < 66) {
                3
            } else if y <= 6 {
                border(x, y, 0, 23)
            } else if u == 2 {
                2
            } else {
                1
            },
        );
    }
    if y < 40 {
        let tab = if compact { 40 } else { 104 };
        return (
            1,
            if y == 37 || x == 2 || x == 253 || (y == 19 && x >= tab) {
                2
            } else if y == 38 {
                3
            } else {
                1
            },
        );
    }
    if !compact {
        if y < 96 {
            if x >= 184 {
                return (
                    0,
                    if x == 186 || x == 253 || y == 93 {
                        2
                    } else {
                        1
                    },
                );
            }
            if matches!(page, Page::Edit | Page::Tools)
                && (44..92).contains(&y)
                && (11..11 + 16 * [10, 9, 7][((y - 44) / 16) as usize]).contains(&x)
            {
                let (u, v) = ((x - 11) % 16, (y - 44) % 16);
                return (
                    2,
                    if u == 0 || v == 0 {
                        3
                    } else if u < 14 && v < 14 {
                        2
                    } else {
                        1
                    },
                );
            }
            return (2, 1);
        }
        if y < 152 {
            return (0, border(x, y, 96, 151));
        }
        if page != Page::Tools {
            return pixel(Page::Reply, x, y - 40);
        }
        return (
            1,
            if y % 16 == 4 || x == 2 || x == 253 {
                2
            } else {
                1
            },
        );
    }
    if y < 104 || (page == Page::Long && y < 184) {
        return (
            2,
            if x == 2 || x == 253 || (y == 43 && x >= 56) || y == 180 {
                2
            } else {
                1
            },
        );
    }
    if y >= 184 {
        let u = x.min(255 - x);
        return (
            0,
            if (226..=227).contains(&x) || (y == 203 && x < 226 && u > 5) {
                2
            } else {
                border(x, y, 184, 223)
            },
        );
    }
    if (128..208).contains(&x) && y >= 120 {
        let c = ship(x, y);
        if y < 128 {
            return (4, if c == 2 { 3 } else { 1 });
        }
        if y < 152 {
            return (7, if c == 1 && y >= 149 { 3 } else { c });
        }
        return (
            5,
            if c == 2 && y < 160 {
                1
            } else if c == 3 {
                3
            } else {
                2
            },
        );
    }
    if y < 120 {
        let star = matches!(
            (x, y),
            (23, 109) | (69, 115) | (215, 106) | (188, 116) | (114, 110)
        );
        return (
            3,
            if star || (x * 11 + y * 29) % 421 == 3 {
                3
            } else if y >= 116 {
                2
            } else {
                1
            },
        );
    }
    if y < 136 {
        let moon = (x - 78).pow(2) + (y - 130).pow(2) < 65;
        return (
            4,
            if moon {
                3
            } else if y >= 128 {
                2
            } else {
                1
            },
        );
    }
    if y < 152 {
        let ridge = [
            (0, 132),
            (30, 137),
            (49, 143),
            (105, 141),
            (123, 138),
            (235, 132),
            (253, 135),
        ]
        .into_iter()
        .map(|(a, b)| b + (x - a).abs() / 2)
        .min()
        .unwrap();
        return (
            5,
            if y >= ridge + 4 || y >= 149 {
                3
            } else if y >= ridge {
                2
            } else {
                1
            },
        );
    }
    let glint = if (x - 78).abs() < 12 && y % 4 == 1 {
        3
    } else if y % 4 == 2 && (x + y * 2) % 32 < 10 {
        2
    } else {
        1
    };
    (6, glint)
}

pub(crate) fn color(page: Page, x: usize, y: usize) -> u16 {
    let (p, c) = pixel(page, x as i32, y as i32);
    PALETTES[p][c - 1]
}

pub(crate) fn install(rom: &mut [u8], quick: bool) -> Result<(), String> {
    crate::rune::install(rom)?;
    let mut data = Vec::new();
    for [a, b, c] in PALETTES {
        for value in [0, a, b, c] {
            data.extend(value.to_le_bytes());
        }
    }
    let mut patterns = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut maps = Vec::new();
    let editor = if quick { Page::Tools } else { Page::Edit };
    for page in [editor, Page::Read, Page::Reply, Page::Long] {
        for row in 0..28 {
            let mut line = Vec::new();
            for col in 0..32 {
                let mut tile = [0u8; 16];
                let mut palette = 0;
                for dy in 0..8 {
                    for dx in 0..8 {
                        let (p, c) = pixel(page, col * 8 + dx, row * 8 + dy);
                        if (dx != 0 || dy != 0) && p != palette {
                            return Err(format!("palette boundary at {col},{row}"));
                        }
                        palette = p;
                        for plane in 0..2 {
                            tile[dy as usize * 2 + plane] |= (((c >> plane) & 1) as u8) << (7 - dx);
                        }
                    }
                }
                let id = *patterns.entry(tile).or_insert_with(|| {
                    tiles.extend(tile);
                    (tiles.len() / 16 - 1) as u16
                });
                line.push(id | (palette as u16) << 10);
            }
            maps.push(line);
        }
    }
    let directory = 2 + tiles.len();
    data.extend((directory as u16).to_le_bytes());
    data.extend(tiles);
    data.resize(64 + directory + 224, 0);
    let mut lines = BTreeMap::new();
    for (i, line) in maps.into_iter().enumerate() {
        let offset = *lines.entry(line.clone()).or_insert_with(|| {
            let offset = (data.len() - 64) as u16;
            for run in line.chunk_by(|a, b| a == b) {
                data.push(run.len() as u8);
                data.extend(run[0].to_le_bytes());
            }
            data.push(0);
            offset
        });
        let at = 64 + directory + 2 * i;
        data[at..at + 2].copy_from_slice(&offset.to_le_bytes());
    }
    if data.len() > 4096 {
        return Err(format!(
            "chat art {} bytes, {} tiles, {} rows",
            data.len(),
            patterns.len(),
            lines.len()
        ));
    }
    crate::pulse::put(rom, b"CHAT-DESK\0", &data)
}

pub(crate) fn chat_picture(
    frame: &crate::emu::EmuFrame,
    prompt: &str,
    continuation: &str,
    used: usize,
    capacity: usize,
) -> Result<(), String> {
    let active = crate::emu::crop_black(frame);
    if (active.width, active.height) != (256, 224) {
        return Err("missing chat framebuffer".into());
    }
    let mut lines = vec![String::new()];
    for c in continuation.chars() {
        let line = lines.last_mut().unwrap();
        if line.len() == 30 {
            let mut next = String::new();
            if c != ' ' {
                if let Some(space) = line.rfind(' ') {
                    next = line.split_off(space + 1);
                    line.pop();
                }
                next.push(c);
            }
            lines.push(next);
        } else {
            line.push(c);
        }
    }
    let rows = lines.len() + usize::from(lines.last().unwrap().len() == 30);
    let page = if rows > 4 { Page::Long } else { Page::Reply };
    let mut pixels = (0..256 * 224)
        .map(|i| color(page, i % 256, i / 256))
        .collect::<Vec<_>>();
    let mut draw = |row: usize, col: usize, text: &str, ink: u16| -> Result<(), String> {
        for (i, c) in text.chars().enumerate() {
            let glyph =
                crate::chat_font::rows(crate::chat_font::tile(c)).ok_or("missing chat glyph")?;
            for (y, bits) in glyph.iter().enumerate() {
                for x in 0..8 {
                    if bits & (128 >> x) != 0 {
                        pixels[(row * 8 + y) * 256 + 8 * (col + i) + x] = ink;
                    }
                }
            }
        }
        Ok(())
    };
    const INK: u16 = 0x433d;
    let prompt = &crate::chat_font::sentence(prompt);
    for (row, col, text) in [
        (1, 11, "T4S CHAT V1"),
        (3, 1, prompt),
        (24, 1, "CONTEXT"),
        (26, 1, "B EDIT"),
    ] {
        draw(row, col, text, INK)?;
    }
    draw(2, 1, "YOU", 0x129f)?;
    draw(5, 1, "REPLY", 0x129f)?;
    if used == capacity {
        draw(24, 25, "FULL", INK)?;
    }
    for (i, line) in lines
        .iter()
        .skip(lines.len().saturating_sub(16))
        .enumerate()
    {
        draw(if rows > 8 { 6 + i } else { 7 + 2 * i }, 1, line, INK)?;
    }
    for col in 0..128 {
        for (y, lit) in [
            (1, matches!(col % 8, 0 | 7)),
            (2, col * 2 < used),
            (3, col * 2 + 1 < used),
            (4, matches!(col % 8, 0 | 7)),
        ] {
            if lit {
                pixels[(192 + y) * 256 + 72 + col] = INK;
            }
        }
    }
    for (i, pixel) in active.rgb.iter().enumerate() {
        let (x, y) = (i % 256, i / 256);
        let expected = if (232..248).contains(&x) && (184..216).contains(&y) {
            crate::rune::color(1, x - 24, y - 144).unwrap_or(pixels[i])
        } else {
            pixels[i]
        };
        compare(x, y, expected, pixel)?;
    }
    Ok(())
}

pub(crate) fn compare(x: usize, y: usize, expected: u16, pixel: &[u8; 3]) -> Result<(), String> {
    for (n, &channel) in pixel.iter().enumerate() {
        if ((((expected >> (n * 5)) & 31) * 255 / 31) as u8).abs_diff(channel) > 8 {
            return Err(format!(
                "chat pixel differs at ({x},{y}): expected {expected:04x}, got {pixel:?}"
            ));
        }
    }
    Ok(())
}

pub(crate) fn check_pose(frame: &crate::emu::EmuFrame, pose: usize) -> Result<(), String> {
    let active = crate::emu::crop_black(frame);
    let page = if pose == 0 { Page::Edit } else { Page::Read };
    if (active.width, active.height) != (256, 224) {
        return Err("missing composer framebuffer".into());
    }
    for y in 40..72 {
        for x in 208..224 {
            let expected = crate::rune::color(pose, x, y).unwrap_or_else(|| color(page, x, y));
            compare(x, y, expected, &active.rgb[y * 256 + x])?;
        }
    }
    Ok(())
}
