//! Original chat-only glyphs. Each row uses five bits, from left to right.

const MARKER: &[u8] = b"TOKENS4SNES-CHAT-FONT\0";

const LETTERS: [[u8; 7]; 27] = [
    [14, 17, 17, 31, 17, 17, 17], // A
    [30, 17, 17, 30, 17, 17, 30], // B
    [14, 17, 16, 16, 16, 17, 14], // C
    [28, 18, 17, 17, 17, 18, 28], // D
    [31, 16, 16, 30, 16, 16, 31], // E
    [31, 16, 16, 30, 16, 16, 16], // F
    [14, 17, 16, 23, 17, 17, 15], // G
    [17, 17, 17, 31, 17, 17, 17], // H
    [14, 4, 4, 4, 4, 4, 14],      // I
    [7, 2, 2, 2, 2, 18, 12],      // J
    [17, 18, 20, 24, 20, 18, 17], // K
    [16, 16, 16, 16, 16, 16, 31], // L
    [17, 27, 21, 21, 17, 17, 17], // M
    [17, 25, 21, 19, 17, 17, 17], // N
    [14, 17, 17, 17, 17, 17, 14], // O
    [30, 17, 17, 30, 16, 16, 16], // P
    [14, 17, 17, 17, 21, 18, 13], // Q
    [30, 17, 17, 30, 20, 18, 17], // R
    [15, 16, 16, 14, 1, 1, 30],   // S
    [31, 4, 4, 4, 4, 4, 4],       // T
    [17, 17, 17, 17, 17, 17, 14], // U
    [17, 17, 17, 17, 17, 10, 4],  // V
    [17, 17, 17, 21, 21, 27, 17], // W
    [17, 17, 10, 4, 10, 17, 17],  // X
    [17, 17, 10, 4, 4, 4, 4],     // Y
    [31, 1, 2, 4, 8, 16, 31],     // Z
    [14, 17, 1, 2, 4, 0, 4],      // ?
];

const SYMBOLS: [[u8; 7]; 15] = [
    [14, 17, 19, 21, 25, 17, 14], // 0 with a diagonal to distinguish O
    [4, 12, 4, 4, 4, 4, 14],      // 1
    [14, 17, 1, 2, 4, 8, 31],     // 2
    [30, 1, 1, 14, 1, 1, 30],     // 3
    [2, 6, 10, 18, 31, 2, 2],     // 4
    [31, 16, 16, 30, 1, 1, 30],   // 5
    [6, 8, 16, 30, 17, 17, 14],   // 6
    [31, 1, 2, 4, 8, 8, 8],       // 7
    [14, 17, 17, 14, 17, 17, 14], // 8
    [14, 17, 17, 15, 1, 2, 12],   // 9
    [0, 0, 0, 0, 0, 4, 8],        // comma
    [0, 0, 0, 0, 0, 0, 4],        // period
    [4, 4, 8, 0, 0, 0, 0],        // apostrophe
    [0, 0, 4, 0, 0, 4, 0],        // colon
    [4, 4, 4, 4, 4, 0, 4],        // exclamation point
];

pub(crate) fn tile(character: char) -> u8 {
    match character.to_ascii_uppercase() {
        ' ' => 0,
        letter @ 'A'..='Z' => letter as u8 - b'A' + 1,
        digit @ '0'..='9' => digit as u8 - b'0' + 45,
        ',' => 55,
        '.' => 56,
        '\'' => 57,
        ':' => 58,
        '!' => 59,
        _ => 27,
    }
}

/// SNES plane-zero rows. Place the ink in columns 1 through 5 and leave
/// the bottom row blank to preserve the terminal's eight-pixel line pitch.
pub(crate) fn rows(tile: u8) -> Option<[u8; 8]> {
    let glyph = match tile {
        0 => return Some([0; 8]),
        1..=27 => LETTERS[usize::from(tile - 1)],
        45..=59 => SYMBOLS[usize::from(tile - 45)],
        _ => return None,
    };
    let mut plane = [0; 8];
    for (dst, bits) in plane.iter_mut().zip(glyph) {
        *dst = bits << 2;
    }
    Some(plane)
}

pub(crate) fn install(rom: &mut [u8]) -> Result<(), String> {
    let mut locations = rom
        .windows(MARKER.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == MARKER);
    let (offset, _) = locations.next().ok_or("missing chat font marker")?;
    if locations.next().is_some() {
        return Err("duplicate chat font marker".into());
    }
    let start = offset + MARKER.len();
    let count = LETTERS.len() + SYMBOLS.len();
    let target = rom
        .get_mut(start..start + 8 * count)
        .ok_or("truncated chat font table")?;
    for (dst, tile) in target
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .zip((1..=27).chain(45..=59))
    {
        *dst = rows(tile).expect("chat font tile inventory");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_glyphs_have_distinct_ink_and_stable_tiles() {
        let characters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ?0123456789,.' :!".replace(' ', "");
        let mut glyphs = std::collections::HashSet::new();
        for character in characters.chars() {
            let glyph = rows(tile(character)).unwrap();
            assert!(glyph.iter().any(|&row| row != 0), "{character}");
            assert_eq!(glyph[7], 0, "{character}");
            assert!(glyph.iter().all(|&row| row & 0x83 == 0));
            assert!(glyphs.insert(glyph), "{character}");
        }
        assert_eq!(glyphs.len(), LETTERS.len() + SYMBOLS.len());
        assert_eq!(rows(tile(' ')), Some([0; 8]));
        assert_eq!(tile('z'), 26);
        assert_eq!(tile('0'), 45);
        assert_eq!(tile(':'), 58);
        assert_eq!(tile('!'), 59);
        assert_eq!(tile('é'), tile('?'));
        assert_eq!(rows(28), None);
    }

    #[test]
    fn installation_and_expected_rows_share_the_same_bytes() {
        let mut rom = MARKER.to_vec();
        assert!(install(&mut rom).is_err());
        rom.resize(MARKER.len() + (LETTERS.len() + SYMBOLS.len()) * 8, 0);
        install(&mut rom).unwrap();
        for (installed, tile) in rom[MARKER.len()..]
            .as_chunks::<8>()
            .0
            .iter()
            .zip((1..=27).chain(45..=59))
        {
            assert_eq!(Some(*installed), rows(tile));
        }
        rom.extend(MARKER);
        assert!(install(&mut rom).is_err());
    }
}
