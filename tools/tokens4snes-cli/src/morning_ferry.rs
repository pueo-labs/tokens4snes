//! Wave 18C (#145, #158): Recurrent-state SRAM runtime & Morning Ferry overnight pen pal.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`morning-ferry-check`, on both Snes9x 1.63 and Mesen-S):
//! - Uninterrupted 120-token overnight letter matches Rust `MorningFerryRef` bit for bit
//!   (all 120 token IDs, final 16-byte recurrent state, and CRC-16).
//! - Multi-cut power-off trial cutting power at EVERY 16th-token checkpoint boundary
//!   (16, 32, 48, 64, 80, 96, 112), cold-rebooting ONLY from battery SRAM between segments,
//!   reproduces all 120 final token IDs and final recurrent state bit for bit!
//! - Reconstruct every interrupted write from diagnostic SRAM readbacks, then
//!   reboot the normal image from each distinct battery state.
//! - Verify the authored letter pixels, undo and the fixed fact slots. The
//!   recurrence tests recovery. It does not generate prose.
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-MORNING-FERRY\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x4d46; // "MF"
const SRAM_32K: usize = 32 * 1024;
const TARGET_TOKS: usize = 120;

const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_A: u16 = 1 << 8;
const BTN_L: u16 = 1 << 10;
const BTN_B: u16 = 1;
const BTN_DOWN: u16 = 1 << 5;
const BTN_RIGHT: u16 = 1 << 7;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_TOK_DONE: usize = 0x0206;
const W_LETTER_DONE: usize = 0x0207;
const W_AUTH_READY: usize = 0x0208;
const W_SRAM_OK: usize = 0x0209;
const W_UNDO_OK: usize = 0x020b;
const W_GEN_EPOCH: usize = 0x020e;
const W_STATE_CRC: usize = 0x0210;
const W_JOURN_CRC: usize = 0x0212;
const W_REC_STATE: usize = 0x0240;
const W_SLIP_LEDGER: usize = 0x02a0;
const W_TOK_JOURNAL: usize = 0x0300;
const W_RUNNING: usize = 0x021d;
const W_TRACE_LEN: usize = 0x04b0;
const W_TRACE: usize = 0x0500;
const RECORD: usize = 164;
const STORES: usize = RECORD + 2;
const PAGE_B: usize = 0x1000;

const STEP_BIAS: [u8; 16] = [
    3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108,
];

/// 3 x 16 B ROM persona anchors folded deterministically from correspondent text (#145).
pub(crate) fn persona_rom_anchors() -> [[u8; 16]; 3] {
    let personas = [
        b"NIECE-LIGHTHOUSE",
        b"COOK-HARBOR-GALY",
        b"BOTANIST-COASTAL",
    ];
    let mut out = [[0u8; 16]; 3];
    for (pi, text) in personas.iter().enumerate() {
        for (i, &ch) in text.iter().enumerate() {
            out[pi][i] = ch.wrapping_mul(3).wrapping_add((pi as u8) * 19 + 7);
        }
    }
    out
}

/// Exact Rust reference twin matching `examples/morning_ferry/ferry.s` bit for bit (#145, #158).
#[derive(Clone, Debug)]
pub(crate) struct MorningFerryRef {
    pub corr_id: u8,
    pub state: [u8; 16],
    pub journal: Vec<u8>,
}

impl MorningFerryRef {
    pub(crate) fn new(corr_id: u8) -> Self {
        let anchors = persona_rom_anchors();
        Self {
            corr_id,
            state: anchors[usize::from(corr_id % 3)],
            journal: Vec::with_capacity(TARGET_TOKS),
        }
    }

    pub(crate) fn step_one_token(&mut self) {
        if self.journal.len() >= TARGET_TOKS {
            return;
        }
        let step_idx = self.journal.len() as u8;
        let mut next = [0u8; 16];
        for i in 0..16usize {
            let j = (i + 5) & 15;
            let v = self.state[i].rotate_left(1) ^ self.state[j] ^ step_idx;
            next[i] = v.wrapping_add(STEP_BIAS[i]).wrapping_add(self.corr_id);
        }
        self.state = next;
        let tok = ((self.state[0] ^ self.state[7] ^ self.state[15]) & 0x7f) + 1;
        self.journal.push(tok);
    }

    pub(crate) fn run_all(&mut self) {
        while self.journal.len() < TARGET_TOKS {
            self.step_one_token();
        }
    }

    pub(crate) fn state_crc(&self) -> u16 {
        crc16_ccitt(&self.state, 0xffff)
    }

    pub(crate) fn journal_crc(&self) -> u16 {
        let mut buf = [0u8; TARGET_TOKS];
        for (i, &b) in self.journal.iter().enumerate() {
            buf[i] = b;
        }
        crc16_ccitt(&buf, 0xffff)
    }
}

fn build_font_2bpp() -> Vec<u8> {
    let letters = scene_tiles::lettering();
    let digits: [[u8; 8]; 10] = [
        [0x70, 0x88, 0x98, 0xa8, 0xc8, 0x88, 0x70, 0],
        [0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70, 0],
        [0x70, 0x88, 0x08, 0x30, 0x40, 0x80, 0xf8, 0],
        [0x70, 0x88, 0x08, 0x30, 0x08, 0x88, 0x70, 0],
        [0x10, 0x30, 0x50, 0x90, 0xf8, 0x10, 0x10, 0],
        [0xf8, 0x80, 0xf0, 0x08, 0x08, 0x88, 0x70, 0],
        [0x38, 0x40, 0xf0, 0x88, 0x88, 0x88, 0x70, 0],
        [0xf8, 0x08, 0x10, 0x20, 0x40, 0x40, 0x40, 0],
        [0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70, 0],
        [0x70, 0x88, 0x88, 0x78, 0x08, 0x10, 0xe0, 0],
    ];
    let syms: [[u8; 8]; 2] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0],
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0],
    ];
    let mut out = Vec::with_capacity(50 * 16);
    for g in letters {
        out.extend_from_slice(&g);
    }
    for d in digits {
        for row in d {
            out.push(row);
            out.push(0);
        }
    }
    for s in syms {
        for row in s {
            out.push(row);
            out.push(0);
        }
    }
    out.resize(50 * 16, 0);
    for y in 1..7 {
        out[48 * 16 + y * 2] = 0x7e;
    }
    out.extend(harbor());
    out
}

/// Six BG3 tile rows. Four indices share the backdrop with the letter paper.
fn harbor() -> Vec<u8> {
    let mut p = [[0u8; 256]; 48];
    for (y, row) in p.iter_mut().enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let dx = x as i32 - 177;
            let dy = y as i32 - 12;
            if dx * dx + dy * dy <= 64 {
                *pixel = 3;
            }
            let ridge = [
                13, 18, 12, 19, 23, 22, 27, 24, 20, 23, 26, 27, 23, 17, 19, 12, 10,
            ];
            let i = x / 16;
            let height = (ridge[i] * (16 - x % 16) + ridge[i + 1] * (x % 16)) / 16;
            if y >= height && y < 31 {
                *pixel = 1;
            }
            if (22..31).contains(&y) && !(77..=192).contains(&x) {
                let lot = x / 9;
                if y >= 23 + (lot * 13) % 5 && x % 9 < 8 {
                    *pixel = if y == 28 && x % 4 < 2 && lot % 3 != 0 {
                        3
                    } else {
                        0
                    };
                }
            }
            if y >= 31 {
                let noise = (x / 5 + y * 11 + x * y / 37) % 19;
                *pixel = if y == 31 || noise < 4 { 1 } else { 0 };
                if (dx + (y % 5) as i32 - 2).abs() < 5 + (y as i32 - 31) / 2 && y % 3 != 0 {
                    *pixel = if noise < 6 { 2 } else { 3 };
                } else if noise == 9 {
                    *pixel = 2;
                }
            }
        }
    }
    for (x, y) in [
        (12, 5),
        (48, 4),
        (63, 12),
        (89, 7),
        (125, 9),
        (143, 4),
        (203, 8),
        (239, 6),
    ] {
        p[y][x] = 2;
    }
    // Tapered stone tower, lamp and the pier on the eastern shore.
    for (y, row) in p.iter_mut().enumerate().take(31).skip(7) {
        let half = match y {
            7..=9 => y - 6,
            10 | 14 => 4,
            11..=13 => 2,
            _ => 2 + (y - 15) / 7,
        };
        row[216 - half..=216 + half].fill(match y {
            11..=13 => 3,
            15..=19 | 23..=28 => 2,
            _ => 0,
        });
    }
    p[31][194..].fill(2);
    for x in (196..256).step_by(12) {
        for row in &mut p[32..39] {
            row[x..x + 2].fill(1);
        }
    }
    // Island packet. A dark hull, warm cabin lights and two trails of foam.
    for (y, row) in p.iter_mut().enumerate().take(39).skip(15) {
        match y {
            15..=22 => {
                row[111..116].fill(2);
                row[138] = 2;
            }
            23..=26 => {
                row[103..144].fill(0);
                row[129..142].fill(2);
            }
            27 => row[94..153].fill(3),
            28..=32 => {
                row[95..151].fill(0);
                for x in (98..148).step_by(6) {
                    row[x..x + 4].fill(if y == 32 { 2 } else { 3 });
                }
            }
            33 => row[84..163].fill(2),
            _ => {
                let inset = (y - 34) * 2;
                row[85 + inset..162 - inset].fill(if y == 38 { 1 } else { 0 });
            }
        }
    }
    p[39][80..155].fill(2);
    p[41][57..101].fill(1);
    p[40][71..92].fill(2);
    for (x, y, n) in [(110, 12, 5), (104, 10, 6), (95, 9, 7), (80, 8, 10)] {
        p[y][x..x + n].fill(1);
    }
    let mut tiles = vec![0u8; 32 * 6 * 16];
    for (y, row) in p.iter().enumerate() {
        for (x, &color) in row.iter().enumerate() {
            let offset = (y / 8 * 32 + x / 8) * 16 + y % 8 * 2;
            tiles[offset] |= (color & 1) << (7 - x % 8);
            tiles[offset + 1] |= (color >> 1) << (7 - x % 8);
        }
    }
    tiles
}

fn assemble_ferry(repo: &Path, exhirom: bool, trace: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("morning-ferry-build")?;
    let obj = temp.path().join("ferry.o");
    let linked = temp.path().join("ferry.sfc");
    let src = repo.join("examples/morning_ferry/ferry.s");
    let inc = repo.join("src");
    let cfg = repo.join(if exhirom {
        "cfg/exhirom6m.cfg"
    } else {
        "cfg/hirom4m.cfg"
    });
    let mut ca_args = vec![
        "--cpu",
        "65816",
        "-I",
        inc.to_str().ok_or("src path not UTF-8")?,
    ];
    if trace {
        ca_args.extend(["-D", "FERRY_TRACE"]);
    }
    if exhirom {
        ca_args.push("-D");
        ca_args.push("FERRY_EXHIROM");
    }
    ca_args.extend([
        "-o",
        obj.to_str().ok_or("obj path not UTF-8")?,
        src.to_str().ok_or("src path not UTF-8")?,
    ]);
    run_tool(&ca65, &ca_args)?;
    run_tool(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path not UTF-8")?,
            "-o",
            linked.to_str().ok_or("out path not UTF-8")?,
            obj.to_str().ok_or("obj path not UTF-8")?,
        ],
    )?;
    let rom = fs::read(&linked).map_err(|e| format!("read linked Morning Ferry ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Morning Ferry ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Morning Ferry ROM on 4 MiB HiROM or 6 MiB ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    build_image(repo, exhirom, false)
}

fn build_image(repo: &Path, exhirom: bool, trace: bool) -> Result<Vec<u8>, String> {
    let font = build_font_2bpp();
    let anchors = persona_rom_anchors();
    let mut rom = assemble_ferry(repo, exhirom, trace)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Morning Ferry ROM len {} != {expected}", rom.len()));
    }

    let crc_base = rom
        .windows(8)
        .position(|w| w == b"MFCCITT0")
        .ok_or("missing Ferry CRC table slot")?;
    let table = rom.get_mut(crc_base..crc_base + 512).ok_or("short Ferry CRC slot")?;
    for (i, word) in table.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        *word = crc16_ccitt(&[i as u8], 0).to_le_bytes();
    }
    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);
    for (pi, a) in anchors.iter().enumerate() {
        let off = 0x02_0000 + pi * 16;
        rom[off..off + 16].copy_from_slice(a);
    }
    let cold_off = if exhirom {
        0x41_0000usize
    } else {
        0x03_0000usize
    };
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());

    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    profile.verify(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let exhirom = args.iter().any(|a| a == "--exhirom");
    let force = args.iter().any(|a| a == "--force");
    let rom = build_rom(repo, exhirom)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} ({}, {}, six letters and a 120-ID relay with two-copy SRAM resume)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn word(w: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([w[offset], w[offset + 1]])
}

fn verify_prefix(w: &[u8], correspondent: u8, count: usize) -> Result<(), String> {
    let mut reference = MorningFerryRef::new(correspondent);
    for _ in 0..count {
        reference.step_one_token();
    }
    let ids = &w[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS];
    if w[W_TOK_DONE] as usize != count
        || w[0x205] != correspondent
        || ids[..count] != reference.journal
        || ids[count..].iter().any(|&id| id != 0)
        || w[W_REC_STATE..W_REC_STATE + 16] != reference.state
        || word(w, W_STATE_CRC) != reference.state_crc()
        || word(w, W_JOURN_CRC) != reference.journal_crc()
    {
        return Err(format!(
            "wrong recovery at {count}, got {} tokens for sender {}",
            w[W_TOK_DONE], w[0x205]
        ));
    }
    Ok(())
}

/// Capture native writes once. For each possible cut boot the uninstrumented
/// image with just the battery. Consecutive stores of an unchanged value
/// produce identical inputs and share one cold replay.
fn check_overwrite(
    core: &Path,
    rom: &[u8],
    trace: &[u8],
    before: &[u8],
    after: &[u8],
    count: usize,
) -> Result<usize, String> {
    let mut save = before.to_vec();
    let recorded = emu::drive_battery(
        core,
        trace,
        16,
        |f| if f == 6 { BTN_START } else { 0 },
        &mut save,
    )?;
    let w = recorded.wram_prefix(W_TRACE + 2 * STORES)?;
    if word(w, W_TRACE_LEN) != (2 * STORES) as u16 || save != after {
        return Err("trace build and production checkpoint disagree".into());
    }
    let base = if count.is_multiple_of(32) { PAGE_B } else { 0 };
    let mut partial = before.to_vec();
    let mut boots = 0;
    for cut in 0..=STORES {
        if cut > 0 {
            let i = cut - 1;
            let offset = usize::from(w[W_TRACE + i * 2]);
            let byte = w[W_TRACE + i * 2 + 1];
            if offset != (i + 162) % RECORD || byte != if i < 2 { 0 } else { after[base + offset] }
            {
                return Err(format!("unexpected native SRAM store {i}: {offset}={byte}"));
            }
            if partial[base + offset] == byte {
                continue;
            }
            partial[base + offset] = byte;
        }
        let mut battery = partial.clone();
        let run = emu::drive_battery(
            core,
            rom,
            14,
            |f| if f == 6 { BTN_START } else { 0 },
            &mut battery,
        )?;
        let state = run.wram_prefix(0x380)?;
        let expected = if cut == STORES { count + 16 } else { count };
        verify_prefix(state, 0, expected).map_err(|e| format!("page {base:x} cut {cut}: {e}"))?;
        if state[W_SRAM_OK] != 1
            || word(state, W_GEN_EPOCH) != (expected / 16) as u16
            || (cut < STORES && battery != after)
        {
            return Err(format!("wrong journal after page {base:x} cut {cut}"));
        }
        boots += 1;
    }
    if partial != after {
        return Err("store trace failed to rebuild the complete page".into());
    }
    Ok(boots)
}

fn fix_record_crc(record: &mut [u8]) {
    let crc = crc16_ccitt(&record[..160], 0xffff);
    record[160..162].copy_from_slice(&crc.to_le_bytes());
}

fn check_record_guards(core: &Path, rom: &[u8], original: &[u8]) -> Result<(), String> {
    let mut wrap = original.to_vec();
    for (base, epoch) in [(0, u16::MAX), (PAGE_B, 0)] {
        wrap[base + 4..base + 6].copy_from_slice(&epoch.to_le_bytes());
        fix_record_crc(&mut wrap[base..]);
    }
    let run = emu::drive_battery(
        core,
        rom,
        14,
        |f| if f == 6 { BTN_START } else { 0 },
        &mut wrap,
    )?;
    let w = run.wram_prefix(0x380)?;
    verify_prefix(w, 0, 48)?;
    if word(w, W_GEN_EPOCH) != 1 || w[W_SRAM_OK] != 1 {
        return Err("journal wrap lost the newly committed page".into());
    }
    // Recompute the CRC so malformed fields exercise semantic validation.
    for (offset, value) in [
        (4, 3),
        (6, 3),
        (7, 0),
        (7, 31),
        (7, 121),
        (32, 2),
        (40, 0),
        (71, 129),
    ] {
        let mut bad = original.to_vec();
        bad[PAGE_B + offset] = value;
        fix_record_crc(&mut bad[PAGE_B..]);
        let run = emu::drive_battery(core, rom, 9, |_| 0, &mut bad)?;
        let w = run.wram_prefix(0x380)?;
        verify_prefix(w, 0, 16)?;
        if w[W_SRAM_OK] != 1 || word(w, W_GEN_EPOCH) != 1 {
            return Err(format!("accepted invalid field {offset}={value}"));
        }
    }
    Ok(())
}

fn check_letters(core: &Path, rom: &[u8], capture: Option<&Path>) -> Result<(), String> {
    let lines = [
        "MILO TOOK THE TOP STAIR",
        "LOOK FOR MY SECOND LIGHT",
        "BUT NOT MINE",
        "I LEFT A POT ON THE RAIL",
        "MILO HAS PLANTED A GARDEN",
        "BETWEEN TWO OLD PLANKS",
    ];
    for (idx, line) in lines.iter().enumerate() {
        let mut save = vec![0xff; SRAM_32K];
        let r = emu::drive_battery(
            core,
            rom,
            26,
            |f| match f {
                6 if idx >= 2 => BTN_DOWN,
                10 if idx >= 4 => BTN_DOWN,
                14 if idx % 2 == 1 => BTN_RIGHT,
                18 => BTN_A,
                _ => 0,
            },
            &mut save,
        )?;
        let w = r.wram_prefix(0x380)?;
        if w[W_AUTH_READY] != 1
            || w[W_SLIP_LEDGER + 8] != (idx % 2) as u8
            || save.iter().any(|&b| b != 0xff)
        {
            return Err(format!(
                "letter {idx} changed the battery or lost the question"
            ));
        }
        verify_prefix(w, (idx / 2) as u8, 0)?;
        let frame = r.frame.ok_or("missing letter frame")?;
        let image = emu::crop_black(&frame);
        let row = [13, 14, 14, 14, 13, 16][idx];
        check_ink(&image, row, line)?;
        if idx == 0
            && let Some(path) = capture
        {
            rombuild::publish_file(path, &emu::encode_png(&image)?, false)?;
        }
    }
    Ok(())
}

// Match the actual 5x7 silhouettes, including blank pixels and word gaps.
// Different cores expose the first raster line at slightly different offsets.
pub(crate) fn check_ink(image: &emu::RgbImage, row: usize, text: &str) -> Result<(), String> {
    let font = scene_tiles::lettering();
    if image.width != 256
        || image.height < 208
        || text.len() > 27
        || !(1..=24).contains(&row)
        || !text.bytes().all(|b| b.is_ascii_uppercase() || b == b' ')
        || text.trim().is_empty()
        || image.rgb.len() != 256 * image.height as usize
    {
        return Err(format!(
            "unexpected letter frame {}x{}",
            image.width, image.height
        ));
    }
    let bg = image.rgb[0];
    for top in row * 8 - 3..=row * 8 + 3 {
        let ok = text.bytes().enumerate().all(|(i, ch)| {
            let glyph = if ch == b' ' {
                0
            } else {
                usize::from(ch - b'@')
            };
            (0..8).all(|y| {
                (0..8).all(|x| {
                    let ink = image.rgb[(top + y) * 256 + 24 + i * 8 + x] != bg;
                    ink == (font[glyph][2 * y] & (0x80 >> x) != 0)
                })
            })
        });
        if ok {
            return Ok(());
        }
    }
    Err(format!("letter pixels did not spell {text:?} at row {row}"))
}

fn check_controls(core: &Path, rom: &[u8]) -> Result<(), String> {
    // Cut at reproducible field offsets while the automatic relay is active.
    // Neither the amount of progress per field nor the boot timing is assumed.
    let mut seed = 0xace1;
    let mut seen_partial = false;
    for _ in 0..8 {
        seed = crate::ref_model::lfsr16_next(seed);
        let mut image = vec![0xff; SRAM_32K];
        let cut = 11 + u32::from(seed % 12);
        emu::drive_battery(
            core,
            rom,
            cut,
            |f| match f {
                6 => BTN_SELECT,
                10 => BTN_A,
                _ => 0,
            },
            &mut image,
        )?;
        let mut snapshot = image.clone();
        let boot = emu::drive_battery(core, rom, 8, |_| 0, &mut snapshot)?;
        let w = boot.wram_prefix(0x380)?;
        let n = usize::from(w[W_TOK_DONE]);
        if n > TARGET_TOKS || (n != TARGET_TOKS && !n.is_multiple_of(16)) || snapshot != image {
            return Err(format!("invalid reset at field {cut}"));
        }
        verify_prefix(w, 0, n)?;
        seen_partial |= (16..TARGET_TOKS).contains(&n);
        let resumed = emu::drive_battery(
            core,
            rom,
            32,
            |f| match f {
                6 => BTN_SELECT,
                10 => BTN_A,
                _ => 0,
            },
            &mut image,
        )?;
        verify_prefix(resumed.wram_prefix(0x380)?, 0, TARGET_TOKS)?;
    }
    if !seen_partial {
        return Err("sampled resets never exercised partial progress".into());
    }
    let mut save = vec![0xff; SRAM_32K];
    let pause = emu::drive_battery(
        core,
        rom,
        32,
        |f| match f {
            6 => BTN_RIGHT,
            10 => BTN_SELECT,
            14 => BTN_A,
            18..=23 => BTN_B,
            _ => 0,
        },
        &mut save,
    )?;
    let state = pause.wram_prefix(0x380)?;
    let n = usize::from(state[W_TOK_DONE]);
    if n == 0 || n >= TARGET_TOKS || !n.is_multiple_of(16) || state[W_RUNNING] != 0 {
        return Err(format!("B did not pause the relay at a checkpoint ({n})"));
    }
    verify_prefix(state, 0, n)?;
    let mut saved = save.clone();
    let undo = emu::drive_battery(
        core,
        rom,
        28,
        |f| match f {
            6 => BTN_START,
            13 | 16 | 19 | 22 => BTN_L,
            _ => 0,
        },
        &mut saved,
    )?;
    let state = undo.wram_prefix(0x380)?;
    if state[W_UNDO_OK] != 1 || state[W_SLIP_LEDGER + 8] != 1 || state[W_SRAM_OK] != 1 {
        return Err("undo lost the saved topic".into());
    }
    verify_prefix(state, 0, (n + 16).min(TARGET_TOKS) - 4)?;
    let change = emu::drive_battery(
        core,
        rom,
        18,
        |f| if f == 7 { BTN_DOWN } else { 0 },
        &mut save,
    )?;
    verify_prefix(change.wram_prefix(0x380)?, 1, 0)?;
    Ok(())
}

fn check_ferry_board(
    core: &Path,
    rom: &[u8],
    trace: &[u8],
    expect_board: u8,
    fref: &MorningFerryRef,
) -> Result<(u16, u16, usize), String> {
    let mut boots = 0;
    // 1. MODEL OFF authored letter + L WRAM snapshot-ring undo!
    let mut sram_off = vec![0xffu8; SRAM_32K];
    let roff = emu::drive_battery(
        core,
        rom,
        24,
        |f| match f {
            6 => BTN_A,  // MODEL OFF authored letter ready!
            12 => BTN_L, // snapshot ring undo
            _ => 0,
        },
        &mut sram_off,
    )?;
    let woff = roff.wram_prefix(0x0220)?;
    if u16::from_le_bytes([woff[W_CANARY], woff[W_CANARY + 1]]) != CANARY_VAL
        || woff[W_READY] != 1
        || woff[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([woff[W_COLD_SIG], woff[W_COLD_SIG + 1]]) != COLD_SIG
        || woff[W_AUTH_READY] != 1
        || woff[W_LETTER_DONE] != 1
        || woff[W_UNDO_OK] != 1
    {
        return Err(format!(
            "Morning Ferry {expect_board}M MODEL OFF / L undo failed"
        ));
    }

    // 2. Uninterrupted 120-token overnight letter (SELECT=MODEL ON, A=run all 120 tokens)!
    let mut sram_full = vec![0xffu8; SRAM_32K];
    let rfull = emu::drive_battery(
        core,
        rom,
        32,
        |f| match f {
            6 => BTN_SELECT,
            10 => BTN_A,
            _ => 0,
        },
        &mut sram_full,
    )?;
    let wfull = rfull.wram_prefix(0x0380)?;
    let got_st_crc = u16::from_le_bytes([wfull[W_STATE_CRC], wfull[W_STATE_CRC + 1]]);
    let got_j_crc = u16::from_le_bytes([wfull[W_JOURN_CRC], wfull[W_JOURN_CRC + 1]]);
    if wfull[W_TOK_DONE] != TARGET_TOKS as u8
        || wfull[W_LETTER_DONE] != 1
        || wfull[W_REC_STATE..W_REC_STATE + 16] != fref.state
        || &wfull[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS] != fref.journal.as_slice()
        || got_st_crc != fref.state_crc()
        || got_j_crc != fref.journal_crc()
    {
        return Err(format!(
            "Morning Ferry {expect_board}M uninterrupted 120-tok mismatch: done={} st=${got_st_crc:04x}/${:04x} j=${got_j_crc:04x}/${:04x}",
            wfull[W_TOK_DONE],
            fref.state_crc(),
            fref.journal_crc()
        ));
    }

    // 3. Exhaustive 8-boot power-cut trial cutting power at EVERY 16th token (16, 32, 48, 64, 80, 96, 112 -> 120)!
    let mut sram_cut = vec![0xffu8; SRAM_32K];
    let mut sram_at_32: Option<Vec<u8>> = None;
    for boot in 0..8usize {
        let before = sram_cut.clone();
        let expect_done = ((boot + 1) * 16).min(TARGET_TOKS) as u8;
        let rb = emu::drive_battery(
            core,
            rom,
            24,
            |f| if f == 6 { BTN_START } else { 0 },
            &mut sram_cut,
        )?;
        let wb = rb.wram_prefix(0x0380)?;
        verify_prefix(wb, 0, usize::from(expect_done))?;
        if wb[W_TOK_DONE] != expect_done
            || (boot > 0 && wb[W_SRAM_OK] != 1)
            || u16::from_le_bytes([wb[W_GEN_EPOCH], wb[W_GEN_EPOCH + 1]]) != (boot as u16 + 1)
        {
            return Err(format!(
                "Morning Ferry {expect_board}M power-cut boot {boot} mismatch: done={}/{expect_done} sram_ok={}",
                wb[W_TOK_DONE], wb[W_SRAM_OK]
            ));
        }
        if expect_done == 32 {
            check_record_guards(core, rom, &sram_cut)?;
            sram_at_32 = Some(sram_cut.clone());
        }
        if matches!(expect_done, 48 | 64) {
            boots += check_overwrite(
                core,
                rom,
                trace,
                &before,
                &sram_cut,
                usize::from(expect_done),
            )?;
        }
        if expect_done == TARGET_TOKS as u8 {
            // Assert ALL 120 tokens, recurrent state, AND X6 player fact slips match uninterrupted run bit for bit!
            if wb[W_REC_STATE..W_REC_STATE + 16] != fref.state
                || &wb[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS] != fref.journal.as_slice()
                || wb[W_SLIP_LEDGER + 1] != 0x42
                || wb[W_SLIP_LEDGER + 5] != 0x55
            {
                return Err(format!(
                    "Morning Ferry {expect_board}M 8-boot power-cut 120-tok final state diverged from uninterrupted run!"
                ));
            }
        }
    }

    // 4. Torn-write mid-checkpoint recovery! Take tok_done=32 SRAM (Page A=16, Page B=32),
    //    wipe Page B commit word ($1000 + 162..164 -> $0000), cold reboot -> recovers Page A (16)
    //    and finishes all 120 tokens BIT-EXACT!
    let mut sram_torn = sram_at_32.ok_or("missing tok=32 SRAM snapshot")?;
    sram_torn[0x1000 + 162] = 0x00;
    sram_torn[0x1000 + 163] = 0x00;
    let rt = emu::drive_battery(
        core,
        rom,
        32,
        |f| match f {
            6 => BTN_SELECT, // MODEL ON
            10 => BTN_A,     // finish 16..120 after recovering Page A!
            _ => 0,
        },
        &mut sram_torn,
    )?;
    let wt = rt.wram_prefix(0x0380)?;
    if wt[W_SRAM_OK] != 1
        || wt[W_TOK_DONE] != TARGET_TOKS as u8
        || wt[W_REC_STATE..W_REC_STATE + 16] != fref.state
        || &wt[W_TOK_JOURNAL..W_TOK_JOURNAL + TARGET_TOKS] != fref.journal.as_slice()
    {
        return Err(format!(
            "Morning Ferry {expect_board}M torn-write Page B -> Page A recovery diverged!"
        ));
    }

    Ok((fref.state_crc(), fref.journal_crc(), boots))
}

/// Dual-core check `morning-ferry-check --core <libretro.so>` (#145, #158):
/// verifies Morning Ferry on BOTH 4 MiB HiROM and 6 MiB ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("morning-ferry-check requires --core <libretro.so>")?;
    let mut fref = MorningFerryRef::new(0);
    fref.run_all();

    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let capture = flag_path(args, "--capture");
    check_letters(&core, &rom_4m, capture.as_deref())?;
    check_letters(&core, &rom_6m, None)?;
    check_controls(&core, &rom_4m)?;
    check_controls(&core, &rom_6m)?;
    let (s4, j4, boots4) =
        check_ferry_board(&core, &rom_4m, &build_image(repo, false, true)?, 4, &fref)?;
    let (s6, j6, boots6) =
        check_ferry_board(&core, &rom_6m, &build_image(repo, true, true)?, 6, &fref)?;
    if s4 != s6 || j4 != j6 {
        return Err("Morning Ferry 4M vs 6M recurrent state/journal CRC diverged".into());
    }
    Ok(format!(
        "morning-ferry-check 4M:{} 6M:{} OK (120/120 fixture IDs, 8 boots, 334 cut boundaries per board, {boots4}+{boots6} distinct cold trials, 8 field cuts, wrap, 8 malformed records, 6 authored letters, pause and undo, state=${s4:04x} journal=${j4:04x})",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morning_ferry_ref_produces_non_trivial_120_token_journal() {
        let mut r0 = MorningFerryRef::new(0);
        let mut r1 = MorningFerryRef::new(1);
        r0.run_all();
        r1.run_all();
        assert_eq!(r0.journal.len(), 120);
        assert_ne!(r0.journal_crc(), r1.journal_crc());
        assert!(r0.journal.iter().all(|&t| (1..=128).contains(&t)));
    }
}
