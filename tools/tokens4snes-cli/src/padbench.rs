//! Scripted pad screen. The 65816 composes a nametable from a ROM script.
//! The host composes the same nametable from those bytes. The core does not
//! draw the PPU, and it does not publish a console time.

use std::path::Path;

use crate::cpu::{Cpu, RunOptions};

const MARKER: &[u8] = b"TOKENS4SNES-PADSCREEN\0";
const GLYPHS: usize = 28;
/// Tile 27 is the gold mark drawn in the cell left of the selected key.
const KEY_MARK: u8 = 27;
const KEYS_N: usize = 26;
const ROW_N: usize = 3;
const CAP: usize = 3;
const MAP: usize = 0x0800;
const TILES: usize = 0x1000;
const PALETTE: usize = 0x0480;
const REC: usize = 0x0400;
const GUARD: usize = 0x1300;
const HV_OPEN: usize = 0x0600;
const HV_CLOSE: usize = 0x0604;

/// `lda $2137` / two `lda $213C` / two `lda $213D`, each stored absolute.
const LATCH_OPEN: &[u8] = &[
    0xAD, 0x37, 0x21, 0xAD, 0x3C, 0x21, 0x8D, 0x00, 0x06, 0xAD, 0x3C, 0x21, 0x8D, 0x01, 0x06, 0xAD,
    0x3D, 0x21, 0x8D, 0x02, 0x06, 0xAD, 0x3D, 0x21, 0x8D, 0x03, 0x06,
];
const LATCH_CLOSE: &[u8] = &[
    0xAD, 0x37, 0x21, 0xAD, 0x3C, 0x21, 0x8D, 0x04, 0x06, 0xAD, 0x3C, 0x21, 0x8D, 0x05, 0x06, 0xAD,
    0x3D, 0x21, 0x8D, 0x06, 0x06, 0xAD, 0x3D, 0x21, 0x8D, 0x07, 0x06,
];

const KEYS: [u8; KEYS_N] = [
    17, 23, 5, 18, 20, 25, 21, 9, 15, 16, 1, 19, 4, 6, 7, 8, 10, 11, 12, 26, 24, 3, 22, 2, 14, 13,
];
const WIDTHS: [u8; ROW_N] = [10, 9, 7];
const EVENTS: [u8; 38] = [
    1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 2, 1, 1, 1, 1, 1, 1, 1, 1, 4, 0, 0, 4, 2, 2, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 4,
];

pub fn check(repo: &Path) -> Result<String, String> {
    let rom = linked_rom(repo)?;
    crate::sfc::inspect(&rom)?;
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if cpu.wram[0x0010] != 1 {
        return Err("pad screen did not set the done flag".to_string());
    }
    if cpu.wram[0x000E] != 0 || cpu.wram[0x000F] != 0 {
        return Err("pad screen wrote the fast or NMI mailbox".to_string());
    }
    if cpu.wram[GUARD] != 0 || cpu.wram[GUARD + 1] != 0 {
        return Err("pad screen wrote past the work RAM picture".to_string());
    }
    expect_latch_program(&rom)?;
    if cpu.wram[HV_OPEN..HV_CLOSE + 4] != [0; 8] {
        return Err(format!(
            "pad H/V bytes at $0600 are {:02X?}. This core reads $2137, $213C, and $213D as 0.",
            &cpu.wram[HV_OPEN..HV_CLOSE + 4]
        ));
    }
    let script = parse_script(&rom)?;
    expect_script(&script)?;
    let frame = compose(&script)?;
    expect_frame(&frame)?;
    compare_machine(&cpu.wram, &script, &frame)?;
    let crc = frame.crc;
    Ok(format!(
        "pad-screen: {GLYPHS} glyphs, {KEYS_N} keys, {} scripted buttons. The cursor clamps. The prompt is PAD. Token CRC-16 is {crc:04X}. The cursor rests on M in gold $129F, with a gold mark in the cell to its left. The other keys are cream $433D on field $38C2. The multiplier product is 0. This is a cartridge trace of a scripted pad. It is not a live controller. It is not a model trace. It is not a console time. The core does not draw the picture. The cartridge strobes $2137 and stores $213C and $213D around the VRAM upload. This core reads those registers as 0, so the stored bytes are not a latch and not a console time.",
        EVENTS.len()
    ))
}

struct Script {
    glyphs: Vec<[u8; 16]>,
    keys: Vec<u8>,
    widths: Vec<u8>,
    events: Vec<u8>,
}

struct Frame {
    map: Vec<u8>,
    palette: [u8; 16],
    prompt: [u8; 8],
    plen: u8,
    cur_r: u8,
    cur_c: u8,
    crc: u16,
}

fn glyph(rows: [u8; 5]) -> [u8; 16] {
    let mut out = [0; 16];
    for (i, row) in rows.iter().enumerate() {
        out[i * 2] = *row;
    }
    out
}

pub(crate) fn golden_glyphs() -> Vec<[u8; 16]> {
    let mut out = vec![glyph([0, 0, 0, 0, 0])];
    let rows = [
        [0x40, 0xA0, 0xE0, 0xA0, 0xA0],
        [0xC0, 0xA0, 0xC0, 0xA0, 0xC0],
        [0x60, 0x80, 0x80, 0x80, 0x60],
        [0xC0, 0xA0, 0xA0, 0xA0, 0xC0],
        [0xE0, 0x80, 0xC0, 0x80, 0xE0],
        [0xE0, 0x80, 0xC0, 0x80, 0x80],
        [0x60, 0x80, 0xA0, 0xA0, 0x60],
        [0xA0, 0xA0, 0xE0, 0xA0, 0xA0],
        [0xE0, 0x40, 0x40, 0x40, 0xE0],
        [0x20, 0x20, 0x20, 0xA0, 0x40],
        [0xA0, 0xA0, 0xC0, 0xA0, 0xA0],
        [0x80, 0x80, 0x80, 0x80, 0xE0],
        [0x88, 0xD8, 0xA8, 0x88, 0x88],
        [0x90, 0xD0, 0xB0, 0x90, 0x90],
        [0x40, 0xA0, 0xA0, 0xA0, 0x40],
        [0xC0, 0xA0, 0xC0, 0x80, 0x80],
        [0x40, 0xA0, 0xA0, 0xE0, 0x60],
        [0xC0, 0xA0, 0xC0, 0xA0, 0xA0],
        [0x60, 0x80, 0x40, 0x20, 0xC0],
        [0xE0, 0x40, 0x40, 0x40, 0x40],
        [0xA0, 0xA0, 0xA0, 0xA0, 0xE0],
        [0xA0, 0xA0, 0xA0, 0x40, 0x40],
        [0x88, 0x88, 0xA8, 0xD8, 0x88],
        [0xA0, 0xA0, 0x40, 0xA0, 0xA0],
        [0xA0, 0xA0, 0x40, 0x40, 0x40],
        [0xE0, 0x20, 0x40, 0x80, 0xE0],
        [0x20, 0x30, 0x38, 0x30, 0x20],
    ];
    for row in rows {
        out.push(glyph(row));
    }
    out
}

fn expect_script(script: &Script) -> Result<(), String> {
    let golden = golden_glyphs();
    if script.glyphs.len() != golden.len() {
        return Err(format!(
            "pad font has {} glyphs, expected {}",
            script.glyphs.len(),
            golden.len()
        ));
    }
    for (i, (got, want)) in script.glyphs.iter().zip(golden.iter()).enumerate() {
        if got != want {
            return Err(format!(
                "pad glyph {i} does not match the reference picture"
            ));
        }
    }
    if script.keys != KEYS {
        return Err("pad key table does not match the reference".to_string());
    }
    if script.widths != WIDTHS {
        return Err("pad row widths do not match the reference".to_string());
    }
    if script.events != EVENTS {
        return Err("pad button script does not match the reference".to_string());
    }
    Ok(())
}

fn compose(script: &Script) -> Result<Frame, String> {
    if script.widths.len() != ROW_N {
        return Err("pad row table is not 3 rows".to_string());
    }
    let mut starts = [0_usize; ROW_N];
    let mut acc = 0_usize;
    for (i, width) in script.widths.iter().enumerate() {
        starts[i] = acc;
        acc += usize::from(*width);
    }
    if acc != script.keys.len() {
        return Err("pad keys do not cover the rows".to_string());
    }
    let mut cur_r = 0_u8;
    let mut cur_c = 0_u8;
    let mut prompt = [0_u8; 8];
    let mut plen = 0_u8;
    for event in &script.events {
        match event {
            0 => {
                if u16::from(cur_c) + 1 < u16::from(script.widths[usize::from(cur_r)]) {
                    cur_c += 1;
                }
            }
            1 => cur_c = cur_c.saturating_sub(1),
            2 => {
                if cur_r + 1 < ROW_N as u8 {
                    cur_r += 1;
                    clamp_col(&mut cur_c, script.widths[usize::from(cur_r)]);
                }
            }
            3 => {
                if cur_r > 0 {
                    cur_r -= 1;
                    clamp_col(&mut cur_c, script.widths[usize::from(cur_r)]);
                }
            }
            4 => {
                if usize::from(plen) < CAP {
                    let at = starts[usize::from(cur_r)] + usize::from(cur_c);
                    let Some(tile) = script.keys.get(at).copied() else {
                        return Err("pad commit landed off the keyboard".to_string());
                    };
                    prompt[usize::from(plen)] = tile;
                    plen += 1;
                }
            }
            other => return Err(format!("pad button {other} is not in the script")),
        }
    }
    let mut map = vec![0_u8; 32 * 32 * 2];
    paint(&mut map, 1, 1, &[1, 7, 5, 14, 20], 0);
    paint(&mut map, 13, 1, &[19, 3, 18, 9, 16, 20], 0);
    paint(&mut map, 15, 1, &[14, 15, 0, 13, 15, 4, 5, 12], 0);
    paint(&mut map, 17, 1, &[14, 15, 0, 20, 9, 13, 5], 0);
    paint(&mut map, 3, 1, &prompt[..usize::from(plen)], 0);
    for (row, width) in script.widths.iter().enumerate() {
        for col in 0..usize::from(*width) {
            let tile = script.keys[starts[row] + col];
            let pal = u8::from(row == usize::from(cur_r) && col == usize::from(cur_c));
            put(&mut map, 6 + row * 2, 2 + col * 2, tile, pal);
            put(&mut map, 6 + row * 2, 1 + col * 2, if pal == 0 { 0 } else { KEY_MARK }, pal);
        }
    }
    let tokens: Vec<usize> = prompt[..usize::from(plen)]
        .iter()
        .map(|b| usize::from(*b))
        .collect();
    let crc = crate::agent::token_crc(&tokens)?;
    let mut palette = [0_u8; 16];
    palette[0] = 0xC2;
    palette[1] = 0x38;
    palette[2] = 0x3D;
    palette[3] = 0x43;
    palette[10] = 0x9F;
    palette[11] = 0x12;
    Ok(Frame {
        map,
        palette,
        prompt,
        plen,
        cur_r,
        cur_c,
        crc,
    })
}

fn clamp_col(col: &mut u8, width: u8) {
    if *col >= width && width > 0 {
        *col = width - 1;
    }
}

fn paint(map: &mut [u8], row: usize, col: usize, tiles: &[u8], pal: u8) {
    for (i, tile) in tiles.iter().enumerate() {
        put(map, row, col + i, *tile, pal);
    }
}

fn put(map: &mut [u8], row: usize, col: usize, tile: u8, pal: u8) {
    let at = (row * 32 + col) * 2;
    map[at] = tile;
    map[at + 1] = if pal == 0 { 0 } else { 4 };
}

fn expect_frame(frame: &Frame) -> Result<(), String> {
    if frame.plen != 3 || frame.prompt[0] != 16 || frame.prompt[1] != 1 || frame.prompt[2] != 4 {
        return Err(format!(
            "pad prompt is {:02X} {:02X} {:02X} length {}, expected PAD",
            frame.prompt[0], frame.prompt[1], frame.prompt[2], frame.plen
        ));
    }
    if frame.cur_r != 2 || frame.cur_c != 6 {
        return Err(format!(
            "pad cursor is {}, {}, expected row 2 col 6",
            frame.cur_r, frame.cur_c
        ));
    }
    let (tile, pal) = cell(&frame.map, 10, 14);
    if tile != 13 || pal != 4 {
        return Err(format!("pad cursor cell is tile {tile} palette {pal}"));
    }
    let (tile, pal) = cell(&frame.map, 10, 13);
    if tile != KEY_MARK || pal != 4 {
        return Err(format!("pad cursor mark is tile {tile} palette {pal}"));
    }
    if cell(&frame.map, 6, 1) != (0, 0) {
        return Err("pad shows a cursor mark beside an unselected key".to_string());
    }
    let (tile, pal) = cell(&frame.map, 6, 2);
    if tile != 17 || pal != 0 {
        return Err(format!("pad Q cell is tile {tile} palette {pal}"));
    }
    let (tile, pal) = cell(&frame.map, 1, 1);
    if tile != 1 || pal != 0 {
        return Err("pad title is not AGENT".to_string());
    }
    let (tile, _) = cell(&frame.map, 15, 1);
    if tile != 14 {
        return Err("pad status is not NO MODEL".to_string());
    }
    if frame.palette[0] != 0xC2
        || frame.palette[1] != 0x38
        || frame.palette[2] != 0x3D
        || frame.palette[3] != 0x43
        || frame.palette[10] != 0x9F
        || frame.palette[11] != 0x12
    {
        return Err("pad palette is not the period field, ink, and gold cursor".to_string());
    }
    Ok(())
}

fn cell(map: &[u8], row: usize, col: usize) -> (u8, u8) {
    let at = (row * 32 + col) * 2;
    (map[at], map[at + 1])
}

fn compare_machine(wram: &[u8], script: &Script, frame: &Frame) -> Result<(), String> {
    if wram[REC] != 0 {
        return Err(format!("pad status is {}, expected 0", wram[REC]));
    }
    if wram[REC + 1] != frame.cur_r || wram[REC + 2] != frame.cur_c || wram[REC + 3] != frame.plen {
        return Err("pad record cursor does not match the reference".to_string());
    }
    if wram[REC + 4..REC + 12] != frame.prompt {
        return Err("pad record prompt does not match the reference".to_string());
    }
    let crc = u16::from_le_bytes([wram[REC + 12], wram[REC + 13]]);
    if crc != frame.crc {
        return Err(format!("pad CRC {crc:04X}, reference {:04X}", frame.crc));
    }
    if wram[REC + 14] != 0 || wram[REC + 15] != 0 || wram[REC + 16] != 0 {
        return Err("pad multiplier product is not 0".to_string());
    }
    let regs = [
        (17, 0x0F_u8, "screen"),
        (18, 0x00, "mode"),
        (19, 0x01, "main screen"),
        (20, 0x00, "tilemap"),
        (21, 0x01, "characters"),
        (22, 0x80, "VRAM step"),
        (23, 0x8F, "blank"),
    ];
    for (off, want, name) in regs {
        if wram[REC + off] != want {
            return Err(format!(
                "pad {name} register record is ${:02X}, expected ${want:02X}",
                wram[REC + off]
            ));
        }
    }
    if wram[PALETTE..PALETTE + 16] != frame.palette {
        return Err("pad work RAM palette does not match the reference".to_string());
    }
    if wram[MAP..MAP + frame.map.len()] != frame.map {
        return Err("pad nametable does not match the reference".to_string());
    }
    for (i, glyph) in script.glyphs.iter().enumerate() {
        let at = TILES + i * 16;
        if wram[at..at + 16] != *glyph {
            return Err(format!("pad tile {i} in work RAM does not match the ROM"));
        }
    }
    Ok(())
}

pub(crate) fn composed_picture(
    rom: &[u8],
    wram: &[u8],
    events: Vec<u8>,
) -> Result<(String, Vec<u8>), String> {
    let mut script = parse_script(rom)?;
    expect_script(&script)?;
    script.events = events;
    let frame = compose(&script)?;
    if wram.len() < GUARD {
        return Err("missing composer WRAM".into());
    }
    compare_machine(wram, &script, &frame)?;
    let mut pixels = vec![0; 256 * 224];
    for y in 0..224 {
        for x in 0..256 {
            let (tile, palette) = cell(&frame.map, y / 8, x / 8);
            let bits = script.glyphs[usize::from(tile)][2 * (y % 8)];
            if bits & (0x80 >> (x % 8)) != 0 {
                pixels[y * 256 + x] = if palette == 4 { 2 } else { 1 };
            }
        }
    }
    let text = frame.prompt[..usize::from(frame.plen)]
        .iter()
        .map(|v| char::from(b'A' + v - 1))
        .collect();
    Ok((text, pixels))
}

/// One bounded display entry per vocabulary ID. Tile zero is space and
/// tiles 1 through 26 use the keyboard alphabet. Tiles 55, 56 and 57 are
/// comma, period and apostrophe. Tile 27 marks other glyphs.
pub(crate) fn install_display_pieces(
    rom: &mut [u8],
    tok: &crate::ref_model::Tokenizer,
    reading: bool,
) -> Result<(), String> {
    if reading {
        encode_tiles(rom, tok, crate::reading_room::tile)
    } else {
        install_piece_tiles(rom, tok, display_tile)
    }
}

/// Terminal tile for a generated character outside the keyboard alphabet.
pub(crate) fn display_tile(c: char) -> u8 {
    match c {
        ',' => 55,
        '.' => 56,
        '\'' => 57,
        _ => 27,
    }
}


pub(crate) fn install_piece_tiles(rom: &mut [u8], tok: &crate::ref_model::Tokenizer, punctuation: fn(char) -> u8) -> Result<(), String> {
    encode_tiles(rom, tok, |c| match c.to_ascii_uppercase() {
        ' ' => 0,
        letter @ 'A'..='Z' => letter as u8 - b'A' + 1,
        other => punctuation(other),
    })
}

/// Chat display pieces keep the case the tokenizer decodes, so a reply
/// draws the same letters the model wrote.
pub(crate) fn install_cased_pieces(rom: &mut [u8], tok: &crate::ref_model::Tokenizer, tile: fn(char) -> u8) -> Result<(), String> {
    encode_tiles(rom, tok, tile)
}

/// Chat reserves this many piece bytes in bank zero. It matches
/// `CHAT_PIECE_BYTES` in `src/bench_pad.s`.
const CHAT_PIECE_BYTES: usize = 4864;

fn encode_tiles(
    rom: &mut [u8],
    tok: &crate::ref_model::Tokenizer,
    tile: impl Fn(char) -> u8,
) -> Result<(), String> {
    let marker = b"TOKENS4SNES-DISPLAY\0";
    let start = rom
        .windows(marker.len())
        .position(|b| b == marker)
        .ok_or("missing display directory")?
        + marker.len();
    let limit = if rom.get(start + 1024 + CHAT_PIECE_BYTES..).is_some_and(|tail| tail.starts_with(b"CHAT-PIECES-END\0")) { CHAT_PIECE_BYTES } else { 8192 };
    let directory = rom
        .get_mut(start..start + 1024 + limit)
        .ok_or("truncated display directory")?;
    let (offsets, pieces) = directory.split_at_mut(1024);
    let mut used = 0;
    for (id, entry) in offsets.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        entry.copy_from_slice(&(used as u16).to_le_bytes());
        let text = if id == 1 || id == 2 {
            String::new()
        } else {
            tok.decode(0, id)
        };
        let length =
            u8::try_from(text.chars().count()).map_err(|_| "piece exceeds 255 characters")?;
        let end = used + 1 + usize::from(length);
        let dst = pieces
            .get_mut(used..end)
            .ok_or("display pieces exceed bank reservation")?;
        dst[0] = length;
        for (slot, c) in dst[1..].iter_mut().zip(text.chars()) {
            *slot = tile(c);
        }
        used = end;
    }
    Ok(())
}

fn parse_script(rom: &[u8]) -> Result<Script, String> {
    let hits = rom.windows(MARKER.len()).filter(|w| *w == MARKER).count();
    if hits != 1 {
        return Err(format!("pad screen marker appears {hits} times"));
    }
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("pad screen marker missing")?;
    let mut rest = &rom[at + MARKER.len()..];
    let count = usize::from(take(&mut rest)?);
    if count != GLYPHS {
        return Err(format!("pad font count is {count}, expected {GLYPHS}"));
    }
    let mut glyphs = Vec::with_capacity(count);
    for _ in 0..count {
        let bytes = take_blob(&mut rest)?;
        if bytes.len() != 16 {
            return Err(format!("pad glyph length is {}, expected 16", bytes.len()));
        }
        let mut glyph = [0; 16];
        glyph.copy_from_slice(&bytes);
        glyphs.push(glyph);
    }
    let keys = take_blob(&mut rest)?;
    let widths = take_blob(&mut rest)?;
    let events = take_blob(&mut rest)?;
    Ok(Script {
        glyphs,
        keys,
        widths,
        events,
    })
}

fn take_blob(rest: &mut &[u8]) -> Result<Vec<u8>, String> {
    let tag = take(rest)?;
    if tag != 0 {
        return Err(format!("pad table tag is {tag}, expected 0"));
    }
    let len = usize::from(take(rest)?);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(take(rest)?);
    }
    Ok(out)
}

fn expect_latch_program(rom: &[u8]) -> Result<(), String> {
    if !rom
        .windows(LATCH_OPEN.len())
        .any(|window| window == LATCH_OPEN)
    {
        return Err("pad ROM is missing the $2137 bookend at $0600".to_string());
    }
    if !rom
        .windows(LATCH_CLOSE.len())
        .any(|window| window == LATCH_CLOSE)
    {
        return Err("pad ROM is missing the $2137 bookend at $0604".to_string());
    }
    Ok(())
}

fn take(rest: &mut &[u8]) -> Result<u8, String> {
    if rest.is_empty() {
        return Err("pad screen script truncated".to_string());
    }
    let byte = rest[0];
    *rest = &rest[1..];
    Ok(byte)
}

pub fn linked_rom(repo: &Path) -> Result<Vec<u8>, String> {
    link_screen(repo, &[])
}

pub(crate) fn link_screen(repo: &Path, defines: &[&str]) -> Result<Vec<u8>, String> {
    let mut rom = crate::rombuild::diagnostic(repo, "bench_pad.s", defines, MARKER)?;
    if defines.contains(&"CHAT_V1") {
        crate::chat_desk::install(&mut rom, defines.contains(&"CHAT_QUICK"))?;
        crate::sfc::fix_lorom_checksum(&mut rom)?;
    }
    if defines.contains(&"TERMINAL_SETTINGS") {
        crate::rune::install(&mut rom)?;
        crate::reading_room::install(&mut rom)?;
        crate::sfc::fix_lorom_checksum(&mut rom)?;
    }
    Ok(rom)

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rombuild::repo_root_from_manifest;

    #[test]
    fn scripted_pad_matches_the_reference() {
        let repo = repo_root_from_manifest();
        let msg = check(&repo).expect("pad screen");
        assert!(msg.contains("38 scripted buttons"));
        assert!(msg.contains("prompt is PAD"));
        assert!(msg.contains("cartridge trace of a scripted pad"));
        assert!(msg.contains("not a live controller"));
        assert!(msg.contains("not a model trace"));
        assert!(msg.contains("not a console time"));
        assert!(msg.contains("does not draw the picture"));
        assert!(msg.contains("stores $213C and $213D around the VRAM upload"));
        assert!(msg.contains("stored bytes are not a latch"));
        assert!(!msg.contains("master clocks"));
    }
}
