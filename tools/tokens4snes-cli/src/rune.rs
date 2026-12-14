//! Rune's three original 16 x 32 poses. Each pair of tiles is one row.
use crate::emu::RgbImage;

const COLORS: [[u16; 3]; 16] = [
    [0, 0, 0],
    [4, 3, 5],
    [7, 8, 10],
    [11, 14, 16],
    [18, 21, 21],
    [26, 27, 24],
    [10, 5, 4],
    [17, 8, 4],
    [23, 12, 5],
    [30, 20, 8],
    [23, 13, 8],
    [31, 22, 13],
    [4, 9, 10],
    [5, 14, 14],
    [10, 19, 17],
    [31, 28, 19],
];
const HEAD: [&str; 14] = [
    "......111.......",
    "....1134511.....",
    "...134595431....",
    "..13435953431...",
    "..13235952341...",
    ".1166698966611..",
    ".1899899989981..",
    ".1666A98166661..",
    "..1BBA981BA671..",
    "..111A98111761..",
    ".1ABBB98BA7761..",
    ".1788AB8778761..",
    ".1689878897661..",
    "..17611677861...",
];
const READY: [&str; 12] = [
    ".1C788877867D1..",
    ".1D67898767CE1..",
    "1DE1678867199D1.",
    "1DC166876C189C1.",
    "1C6771661DDCCC1.",
    "1C789611EEEDCC1.",
    "1C7886117766C1..",
    "1A6896BAA6CDC1..",
    ".11661A61CDDC1..",
    "..166698666CC1..",
    "..1DCC86CDDC21..",
    ".1DDDC11CDDC21..",
];
const READ: [&str; 12] = [
    ".1C788877867D1..",
    ".1D67898767CE1..",
    "1DE1678867199D1.",
    "1DC166876C189C1.",
    "111116661111CC1.",
    "1FFF51155FF1DC1.",
    "15F5515F55F1CC1.",
    "1AA551555AA1DC1.",
    "1BAF5155FAB1CC1.",
    ".1666166661CC1..",
    "..1DCC86CDDC21..",
    ".1DDDC11CDDC21..",
];
const INK: [&str; 12] = [
    ".1C788877867D1.1",
    ".1D67898767CE115",
    "1DE167886719915F",
    "1DC166876C181551",
    "1C11116611D1541.",
    "1C1FFF11F11641..",
    "1C15F55F16A61C1.",
    "1AA5F5516BA1DC1.",
    "1BA55516AA1DCC1.",
    ".166666661DCC1..",
    "..1DCC86CDDC21..",
    ".1DDDC11CDDC21..",
];
const BOOTS: [&str; 6] = [
    ".1CCC1111CCC21..",
    "..16661.166611..",
    "..17861.17861...",
    ".167861167861...",
    "1666661166661...",
    "1111111111111...",
];

fn ink(pose: usize, x: usize, y: usize) -> u8 {
    let row = match y {
        0..14 => HEAD[y],
        14..26 => [&READY, &READ, &INK][pose][y - 14],
        _ => BOOTS[y - 26],
    };
    let c = row.as_bytes()[x];
    match c {
        b'.' => 0,
        b'1'..=b'9' => c - b'0',
        b'A'..=b'F' => c - b'A' + 10,
        _ => unreachable!(),
    }
}

pub(crate) fn install(rom: &mut [u8]) -> Result<(), String> {
    let mut art = [0u8; 32 + 3 * 256];
    for (i, [r, g, b]) in COLORS.into_iter().enumerate() {
        art[2 * i..2 * i + 2].copy_from_slice(&(r | g << 5 | b << 10).to_le_bytes());
    }
    for pose in 0..3 {
        for y in 0..32 {
            for x in 0..16 {
                let tile = 8 * pose + 2 * (y / 8) + x / 8;
                let v = ink(pose, x, y);
                for plane in 0..4 {
                    let at = 32 + 32 * tile + 16 * (plane / 2) + 2 * (y % 8) + plane % 2;
                    art[at] |= ((v >> plane) & 1) << (7 - x % 8);
                }
            }
        }
    }
    crate::pulse::put(rom, b"RUNE-ART\0", &art)
}

pub(crate) fn color(pose: usize, x: usize, y: usize) -> Option<u16> {
    if !(208..224).contains(&x) || !(40..72).contains(&y) {
        return None;
    }
    let id = ink(pose, x - 208, y - 40);
    let [r, g, b] = COLORS[usize::from(id)];
    (id != 0).then_some(r | g << 5 | b << 10)
}

pub(crate) fn check(view: &RgbImage, pose: usize) -> Result<(), String> {
    if (view.width, view.height) != (256, 224) {
        return Err("unexpected writing screen dimensions".into());
    }
    for y in 40..72 {
        for x in 208..224 {
            let expected = color(pose, x, y).unwrap_or(0x38c2);
            for (i, &channel) in view.rgb[y * 256 + x].iter().enumerate() {
                let value = (((expected >> (i * 5)) & 31) * 255 / 31) as u8;
                if value.abs_diff(channel) > 8 {
                    return Err(format!(
                        "Rune pose {pose} mismatch at {x},{y} expected {expected:04x}, got {:?}",
                        view.rgb[y * 256 + x]
                    ));
                }
            }
        }
    }
    Ok(())
}
