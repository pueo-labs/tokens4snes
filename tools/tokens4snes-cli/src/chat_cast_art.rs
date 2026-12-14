//! Original Mara sprite for the Midnight Desk contact.

const WIDTH: usize = 16;
const HEIGHT: usize = 32;
const POSES: usize = 3;
const BLOCK: usize = 32 + POSES * 256;

const COLORS: [[u16; 3]; 16] = [
    [0, 0, 0],
    [5, 4, 8],   // plum outline
    [8, 5, 12],  // dark hair
    [13, 8, 18], // hair sheen
    [12, 6, 4],  // skin shadow
    [19, 10, 6],
    [26, 15, 9], // skin highlight
    [7, 15, 18], // blue-green headset
    [14, 22, 25],
    [28, 30, 27], // cue paper and light trim
    [16, 4, 9],   // ruby cardigan
    [24, 7, 12],
    [30, 13, 16], // cardigan seam
    [8, 10, 14],  // microphone shell
    [16, 20, 22],
    [25, 28, 28], // microphone grille
];

const HEAD_READY: [&str; 14] = [
    ".....111111.....",
    "...1178888711...",
    "..178111111871..",
    "..181233332181..",
    ".18123333332181.",
    ".18123233232181.",
    ".17711566511771.",
    ".18914566541981.",
    ".18914565641981.",
    ".17814566541871.",
    "..111456655111..",
    "....14555541....",
    ".....144441.....",
    "......1111......",
];

const HEAD_READ: [&str; 14] = [
    ".....111111.....",
    "...1178888711...",
    "..178111111871..",
    "..181233332181..",
    ".18123333332181.",
    ".18123233232181.",
    ".17711566511771.",
    ".18914566541981.",
    ".18914555641981.",
    ".17814511541871.",
    "..111456655111..",
    "....14555441....",
    ".....144441.....",
    "......1111......",
];

const HEAD_TALK: [&str; 14] = [
    ".....111111.....",
    "...1178888711...",
    "..178111111871..",
    "..181233332181..",
    ".18123333332181.",
    ".18123233232181.",
    ".17711566511771.",
    ".18914566541981.",
    ".18914565641981.",
    ".17814566541871.",
    "..111456515111..",
    "....1455511.....",
    ".....144441.....",
    "......1111......",
];

const BODY_READY: [&str; 12] = [
    "....1AC44CA1....",
    "...1ABC99CBA1...",
    "..1ABCA77ACBA1..",
    "..1BBCA88ACBB1..",
    ".1ABCBA88ABCBA1.",
    ".1AB1BB88BB1BA1.",
    ".1AB1BB88BB1BA1.",
    ".1AB1BA88BA1BA1.",
    "..1451A88A1DE1..",
    "..1561A88ADFFE1.",
    "...111A88A1DE1..",
    "...1ABA88AB1D1..",
];

const BODY_READ: [&str; 12] = [
    "....1AC44CA1....",
    "...1ABC99CBA1...",
    "..1ABCA77ACBA1..",
    "..1BBCA88ACBB1..",
    ".1ABCBA88ABCBA1.",
    ".1AB1BB88BB1BA1.",
    ".1AB11111111BA1.",
    ".1A1459998541A1.",
    "..145999989541..",
    "..156987989651..",
    "...1198999811...",
    "...1AB1111BA1...",
];

const BODY_TALK: [&str; 12] = [
    "....1AC44CA1DE1.",
    "...1ABC99CBAFFE1",
    "..1ABCA77ACBDE1.",
    "..1BBCA88ACB1D1.",
    ".1ABCBA88ABC561.",
    ".1AB1BB88BB1451.",
    ".1AB1BB88BB1A1..",
    ".1AB1BA88BA1B1..",
    "..1451A88A1BA1..",
    "..1561A88A1BA1..",
    "...111A88AAB1...",
    "...1ABA88ABBA1..",
];

const BOOTS: [&str; 6] = [
    "...1AB111BA1....",
    "...1AA1.1AA1....",
    "...1221.1221....",
    "...1231.1231....",
    "..12331.12321...",
    "..11111.11111...",
];

fn ink(pose: usize, x: usize, y: usize) -> u8 {
    let row = match y {
        0..14 => [&HEAD_READY, &HEAD_READ, &HEAD_TALK][pose][y],
        14..26 => [&BODY_READY, &BODY_READ, &BODY_TALK][pose][y - 14],
        _ => BOOTS[y - 26],
    };
    match row.as_bytes()[x] {
        b'.' => 0,
        c @ b'1'..=b'9' => c - b'0',
        c @ b'A'..=b'F' => c - b'A' + 10,
        _ => unreachable!("chat sprite palette index"),
    }
}

fn rgb15([red, green, blue]: [u16; 3]) -> u16 {
    red | green << 5 | blue << 10
}

/// A 32-byte palette and three 256-byte SNES 4bpp poses.
pub(crate) fn pack() -> Vec<u8> {
    let mut art = vec![0; BLOCK];
    for (bytes, rgb) in art[..32].as_chunks_mut::<2>().0.iter_mut().zip(COLORS) {
        *bytes = rgb15(rgb).to_le_bytes();
    }
    for pose in 0..POSES {
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let tile = 8 * pose + 2 * (y / 8) + x / 8;
                let v = ink(pose, x, y);
                for plane in 0..4 {
                    let at = 32 + 32 * tile + 16 * (plane / 2) + 2 * (y % 8) + plane % 2;
                    art[at] |= ((v >> plane) & 1) << (7 - x % 8);
                }
            }
        }
    }
    art
}

pub(crate) fn color(character: usize, pose: usize, x: usize, y: usize) -> Option<u16> {
    if character != 2 || pose >= POSES || x >= WIDTH || y >= HEIGHT {
        return None;
    }
    let index = usize::from(ink(pose, x, y));
    (index != 0).then(|| rgb15(COLORS[index]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_poses_are_distinct_and_match_packed_4bpp_pixels() {
        let bytes = pack();
        assert_eq!(bytes.len(), 800);
        assert_eq!(&bytes[..2], &[0, 0]);
        let palette: Vec<_> = bytes[..32]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|word| u16::from_le_bytes(*word))
            .collect();
        assert!(palette.iter().all(|&word| word < 0x8000));
        let mut poses = std::collections::HashSet::new();
        for (pose, pixels) in bytes[32..].as_chunks::<256>().0.iter().enumerate() {
            assert!(poses.insert(pixels), "duplicate pose {pose}");
            let mut inked = 0;
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let tile = &pixels[(y / 8 * 2 + x / 8) * 32..][..32];
                    let mask = 0x80 >> (x % 8);
                    let row = (y % 8) * 2;
                    let code = [row, row + 1, row + 16, row + 17]
                        .into_iter()
                        .enumerate()
                        .map(|(plane, byte)| usize::from(tile[byte] & mask != 0) << plane)
                        .sum::<usize>();
                    inked += usize::from(code != 0);
                    assert_eq!(color(2, pose, x, y), (code != 0).then(|| palette[code]));
                }
            }
            assert!(inked > 180 && inked < WIDTH * HEIGHT);
        }
    }

    #[test]
    fn headset_paper_and_microphone_use_local_coordinates() {
        assert_eq!(color(2, 0, 0, 0), None);
        assert_eq!(color(2, 0, 6, 1), Some(rgb15(COLORS[8])));
        assert_eq!(color(2, 1, 7, 21), Some(rgb15(COLORS[9])));
        assert_eq!(color(2, 2, 13, 15), Some(rgb15(COLORS[15])));
        for (character, pose, x, y) in [
            (1, 0, 7, 7),
            (3, 0, 7, 7),
            (2, 3, 7, 7),
            (2, 0, 16, 7),
            (2, 0, 7, 32),
        ] {
            assert_eq!(color(character, pose, x, y), None);
        }
    }
}
