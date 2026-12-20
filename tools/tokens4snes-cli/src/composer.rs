//! Scene Composer: a caption becomes a scene, built live on the cartridge.
//!
//! The 65816 code in examples/scene_composer plans the caption with a
//! keyword lexicon, blocks out zones, fills BG2 and BG1 with metatiles under
//! edge constraints, places subjects, scatters details and runs a critic
//! that revises its own work. This module packs the kits into ROM banks,
//! keeps the integer reference of the same composer and replays every
//! caption on a libretro core against it.
#[path = "composer_art.rs"]
pub(crate) mod art;
pub(crate) mod color_math;
#[path = "composer_kit.rs"]
pub(crate) mod kit;
#[path = "composer_ref.rs"]
pub(crate) mod reference;

use crate::{emu, flag_path, rombuild, sfc};
use reference::{Composer, CAPTIONS};
use std::fmt::Write as _;
use std::path::Path;

const MARKER: &[u8] = b"SCENE-COMPOSER\0";
const BANK: usize = 0x8000;
/// Tiles in the 2bpp lettering bank: blank, A..Z, 0..9, '.', ':', '>'.
const FONT_TILES: usize = 50;
const SIGNATURE: &str = "WREN";
const SIG_ROW: usize = 18;
const SIG_COL: usize = 26;
pub(crate) const INK: [u8; 3] = [31, 28, 21];
pub(crate) const DIM: [u8; 3] = [18, 17, 16];
/// Pencil for the plan notes and outlines, BG3 palette 1 (colours 4 to 7).
pub(crate) const PENCIL: [u8; 3] = [7, 5, 4];
pub(crate) const PENCIL_SOFT: [u8; 3] = [12, 10, 9];
/// Seconds use NTSC fields: 10905 / 65536 tenths per field is 59.95 fields
/// per second, within 0.25% of the stock 60.0988 Hz.
pub(crate) const TENTHS_STEP: u32 = 10905;

// WRAM addresses shared with examples/scene_composer/composer.s.
pub(crate) const W_DONE: usize = 0x0010;
/// Counts narration rows that ran past column 29 or pages past two rows.
const W_NAR_OVF: usize = 0x0118;
const W_FRAMES: usize = 0x0104;
const W_NSTEP: usize = 0x0200;
const W_CAPTION: usize = 0x0212;
const W_LOG: usize = 0x0400;
const W_STATE: usize = 0xd000;
const ROM_BYTES: usize = 256 * 1024;
const W_READ: usize = 0xa000;

fn text_tile(c: u8) -> u16 {
    match c {
        b'A'..=b'Z' => u16::from(c - b'A' + 1),
        b'0'..=b'9' => u16::from(c - b'0' + 27),
        b'.' => 37,
        b':' => 38,
        b'>' => 39,
        b'\'' => 48,
        b',' => 49,
        _ => 0,
    }
}

fn digits() -> [[u8; 7]; 10] {
    [
        [14, 17, 19, 21, 25, 17, 14],
        [4, 12, 4, 4, 4, 4, 14],
        [14, 17, 1, 2, 4, 8, 31],
        [31, 2, 4, 2, 1, 17, 14],
        [2, 6, 10, 18, 31, 2, 2],
        [31, 16, 30, 1, 1, 17, 14],
        [6, 8, 16, 30, 17, 17, 14],
        [31, 1, 2, 4, 8, 8, 8],
        [14, 17, 17, 14, 17, 17, 14],
        [14, 17, 17, 15, 1, 2, 12],
    ]
}

/// 2bpp lettering: the shared five-by-seven capitals plus original digits.
pub(crate) fn font() -> Vec<u8> {
    let letters = crate::scene_tiles::lettering();
    let mut rows: Vec<[u8; 8]> = Vec::new();
    for g in &letters {
        let mut r = [0u8; 8];
        for y in 0..8 {
            r[y] = g[2 * y];
        }
        rows.push(r);
    }
    for d in digits() {
        let mut r = [0u8; 8];
        for y in 0..7 {
            r[y] = d[y] << 3;
        }
        rows.push(r);
    }
    rows.push(crate::scene_tiles::DOT_ROWS);
    rows.push([0, 0x60, 0x60, 0, 0, 0x60, 0x60, 0]);
    let m = crate::scene_tiles::marks()[2];
    let mut r = [0u8; 8];
    for y in 0..8 {
        r[y] = m[2 * y];
    }
    rows.push(r);
    let mut out = Vec::new();
    for r in &rows {
        for &b in r {
            out.extend([b, 0]);
        }
    }
    // Plan outline in colour 3, the dark pencil under palette 1: corners and edges of a box, clockwise
    // from the top left, skipping the open middle.
    let (h, v) = (0xffu8, 0x18u8);
    let boxes: [[u8; 8]; 8] = [
        [0, 0, 0, 0x1f, 0x18, 0x18, 0x18, 0x18],
        [0, 0, 0, h, 0, 0, 0, 0],
        [0, 0, 0, 0xf8, 0x18, 0x18, 0x18, 0x18],
        [v; 8],
        [v; 8],
        [0x18, 0x18, 0x18, 0x1f, 0, 0, 0, 0],
        [0, 0, 0, h, 0, 0, 0, 0],
        [0x18, 0x18, 0x18, 0xf8, 0, 0, 0, 0],
    ];
    for r in boxes {
        for b in r {
            out.extend([b, b]);
        }
    }
    // Apostrophe and comma in the ink.
    for r in [[0x30, 0x30, 0x20, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0x30, 0x30, 0x20]] {
        for b in r {
            out.extend([b, 0]);
        }
    }
    assert_eq!(out.len(), FONT_TILES * 16);
    out
}

pub(crate) fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut out = vec![];
    let mut line = String::new();
    for w in s.split_whitespace() {
        if line.len() + w.len() + 1 > n && !line.is_empty() {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

fn put_text(map: &mut [u16], row: usize, col: usize, text: &str) {
    for (i, b) in text.bytes().enumerate() {
        map[row * 32 + col + i] = text_tile(b);
    }
}

/// Menu rows: two-line captions keep a blank row between entries.
fn menu() -> (Vec<u16>, Vec<u8>) {
    let mut map = vec![0u16; 1024];
    put_text(&mut map, 2, 2, "SCENE COMPOSER");
    let mut rows = Vec::new();
    let mut row = 5;
    for c in CAPTIONS {
        rows.push(row as u8);
        for line in wrap(c, 26) {
            put_text(&mut map, row, 4, &line);
            row += 1;
        }
        row += 1;
    }
    assert!(row <= 26, "menu does not fit");
    put_text(&mut map, 25, 2, "UP DOWN TO CHOOSE  A TO PAINT");
    (map, rows)
}

fn color(c: [u8; 3]) -> u16 {
    u16::from(c[0]) | u16::from(c[1]) << 5 | u16::from(c[2]) << 10
}

fn bytes_line(out: &mut String, label: &str, data: &[u8]) {
    let _ = writeln!(out, "{label}:");
    for chunk in data.chunks(32) {
        let list: Vec<String> = chunk.iter().map(|b| format!("${b:02x}")).collect();
        let _ = writeln!(out, "    .byte {}", list.join(","));
    }
}

fn string_table(out: &mut String, label: &str, items: &[String]) {
    let _ = writeln!(out, "{label}:");
    for i in 0..items.len() {
        let _ = writeln!(out, "    .addr {label}_{i}");
    }
    for (i, s) in items.iter().enumerate() {
        let _ = writeln!(out, "{label}_{i}: .byte \"{s}\",0");
    }
}

struct Image {
    rom: Vec<u8>,
    kits: Vec<kit::CartKit>,
}

/// Lay kit blobs into LoROM banks after the code bank. No blob crosses a bank.
fn image(repo: &Path) -> Result<Image, String> {
    image_with(repo, &[])
}

/// The same cartridge assembled with extra ca65 symbols.
fn image_with(repo: &Path, defines: &[&str]) -> Result<Image, String> {
    let kits: Vec<kit::CartKit> = (0..3).map(kit::build).collect::<Result<_, _>>()?;
    let mut banks: Vec<Vec<u8>> = Vec::new();
    let mut dir = String::from("kit_dir:\n");
    for k in &kits {
        let blobs: [&[u8]; 13] = [
            &k.meta[0], &k.meta[1], &k.buck[0], &k.buck[1], &k.bids[0], &k.bids[1], &k.adj[0], &k.adj[1],
            &k.block, &k.subj, &k.pal, &k.bgchr, &k.objchr,
        ];
        let mut addrs = Vec::new();
        for b in blobs {
            if b.len() > BANK {
                return Err("composer blob exceeds a bank".into());
            }
            let slot = banks.iter().position(|bank| bank.len() + b.len() <= BANK).unwrap_or_else(|| {
                banks.push(Vec::new());
                banks.len() - 1
            });
            let at = banks[slot].len();
            banks[slot].extend_from_slice(b);
            // Keep word tables aligned.
            if banks[slot].len() % 2 == 1 {
                banks[slot].push(0);
            }
            addrs.push(format!("${:02x}{:04x}", slot + 1, 0x8000 + at));
        }
        let _ = writeln!(dir, "    .faraddr {}", addrs.join(","));
        let _ = writeln!(dir, "    .word {}", k.bgchr.len());
        let _ = writeln!(dir, "    .byte {}, 0, 0, 0, 0, 0, 0", k.n_block);
    }
    // The header in composer.s names a 256 KiB ROM.
    let size = ROM_BYTES;
    if (banks.len() + 1) * BANK > size {
        return Err(format!("Scene Composer data needs {} banks, more than 256 KiB", banks.len() + 1));
    }
    let mut inc = String::from("; Generated by the tokens4snes CLI from tools/tokens4snes-cli/src/composer*.rs.\n");
    inc.push_str(&dir);
    let mut lex = Vec::new();
    for (w, _) in reference::LEXICON {
        lex.extend(w.bytes());
        lex.push(0);
    }
    lex.push(0);
    bytes_line(&mut inc, "lex_text", &lex);
    bytes_line(&mut inc, "lex_code", &reference::LEXICON.iter().map(|w| w.1).collect::<Vec<_>>());
    bytes_line(&mut inc, "home_kit", &reference::HOME);
    string_table(&mut inc, "cap_text", &CAPTIONS.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let mut lines = Vec::new();
    for c in CAPTIONS {
        let mut w = wrap(c, 28);
        w.resize(2, String::new());
        lines.extend(w);
    }
    string_table(&mut inc, "cap_line", &lines);
    string_table(&mut inc, "name_text", &art::NAMES.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let (map, rows) = menu();
    bytes_line(&mut inc, "menu_map", &map.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    bytes_line(&mut inc, "menu_rows", &rows);
    let _ = writeln!(inc, "FONT_BYTES = {}", FONT_TILES * 16);
    bytes_line(&mut inc, "font_chr", &font());
    bytes_line(&mut inc, "char_map", &(0..=255u8).map(|b| text_tile(b) as u8).collect::<Vec<_>>());
    bytes_line(&mut inc, "pop_tab", &(0..=255u8).map(|b| b.count_ones() as u8).collect::<Vec<_>>());
    bytes_line(&mut inc, "nz_tab", &(0..=255u8).map(|b| u8::from(b & 15 != 0) + u8::from(b >> 4 != 0)).collect::<Vec<_>>());
    let mut fixed = Vec::new();
    for c in [kit::PANEL, INK, DIM, INK] {
        fixed.extend(color(c).to_le_bytes());
    }
    let mut blk = [[0u8; 3]; 16];
    for m in 1..6 {
        blk[m] = kit::BLOCKOUT_COLORS[m];
        blk[5 + m] = kit::BLOCKOUT_COLORS[m].map(|v| v.saturating_sub(3));
    }
    for c in blk {
        fixed.extend(color(c).to_le_bytes());
    }
    for c in art::PAINTER_PAL {
        fixed.extend(color(c).to_le_bytes());
    }
    for c in [kit::PANEL, PENCIL, PENCIL_SOFT, PENCIL] {
        fixed.extend(color(c).to_le_bytes());
    }
    bytes_line(&mut inc, "fixed_colors", &fixed);
    let mut rom = rombuild::diagnostic_with_include(
        repo,
        "examples/scene_composer/composer.s",
        defines,
        MARKER,
        Some(("composer_data.inc", &inc)),
    )?;
    if rom.len() != BANK {
        return Err("composer code bank is not 32 KiB".into());
    }
    for b in &banks {
        let mut page = b.clone();
        page.resize(BANK, 0xff);
        rom.extend(page);
    }
    rom.resize(size, 0xff);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(Image { rom, kits })
}

// ------------------------------------------------------------ reference PPU

/// What the cartridge should leave in VRAM maps, CGRAM and OAM.
pub(crate) struct Ppu {
    pub bg1: Vec<u16>,
    pub bg2: Vec<u16>,
    pub bg3: Vec<u16>,
    pub cgram: Vec<u16>,
    pub oam: Vec<u8>,
}

pub(crate) fn sky_bytes(k: &kit::CartKit, time: usize) -> &[u8] {
    &k.pal[time * kit::PAL_TIME..(time + 1) * kit::PAL_TIME]
}

pub(crate) fn ppu(c: &Composer, caption: usize, frames: u16) -> Ppu {
    ppu_for_text(c, CAPTIONS[caption], frames)
}

pub(crate) fn ppu_for_text(c: &Composer, caption_text: &str, frames: u16) -> Ppu {
    let k = c.k;
    let mut bg2 = vec![0u16; 1024];
    let mut bg1 = vec![0u16; 1024];
    for (l, map) in [&mut bg2, &mut bg1].into_iter().enumerate() {
        for (cell, &m) in c.s.g[l].iter().enumerate() {
            let (cx, cy) = (cell % 16 * 2, cell / 16 * 2);
            for q in 0..4 {
                map[(cy + q / 2) * 32 + cx + q % 2] = if m == reference::NONE { 0 } else { k.word(l, m, q) };
            }
        }
    }
    let mut oam = vec![0u8; 544];
    let mut idx = 1usize;
    let mut add = |oam: &mut Vec<u8>, x: i16, y: i16, tile: u16, pal: u8| {
        if idx >= 128 || x <= -16 || x >= 256 || y <= -16 || y >= 160 {
            return;
        }
        oam[4 * idx] = x as u8;
        oam[4 * idx + 1] = y as u8;
        oam[4 * idx + 2] = tile as u8;
        oam[4 * idx + 3] = 0x20 | pal << 1 | (tile >> 8) as u8 & 1;
        if x < 0 {
            oam[512 + idx / 4] |= 1 << (2 * (idx % 4));
        }
        idx += 1;
    };
    let parts = |voff: u16| -> Vec<(u8, u8, u16)> {
        let v = usize::from(voff);
        (0..usize::from(k.subj[v + 4]))
            .map(|p| {
                let at = v + 8 + 4 * p;
                (k.subj[at], k.subj[at + 1], k.u16_at(at + 2))
            })
            .collect()
    };
    for o in &c.s.objs {
        if o.flags & reference::F_TILES != 0 {
            for (tx, ty, w) in parts(o.voff) {
                let (x, y) = ((o.x >> 3) + i16::from(tx), (o.y >> 3) + i16::from(ty));
                if (0..32).contains(&x) && (0..20).contains(&y) {
                    bg1[y as usize * 32 + x as usize] = w;
                }
            }
        }
    }
    for o in c.s.objs.iter().rev() {
        if o.flags & reference::F_TILES == 0 {
            for (dx, dy, t) in parts(o.voff) {
                add(&mut oam, o.x + i16::from(dx), o.y + i16::from(dy), t, o.pal);
            }
        }
    }
    for d in &c.s.dets {
        for (dx, dy, t) in parts(d.voff) {
            add(&mut oam, d.x + i16::from(dx), d.y + i16::from(dy), t, d.pal);
        }
    }
    for s in 0..128 {
        if s == 0 || s >= idx {
            oam[4 * s] = 0;
            oam[4 * s + 1] = 240;
            oam[4 * s + 2] = 0;
            oam[4 * s + 3] = 0;
        }
    }
    let mut bg3 = vec![0u16; 1024];
    let mut lines = wrap(caption_text, 28);
    lines.resize(2, String::new());
    put_text(&mut bg3, 20, 2, &lines[0]);
    put_text(&mut bg3, 21, 2, &lines[1]);
    let critics = c.steps.iter().filter(|s| s.kind == reference::S_CRITIC).count();
    put_text(&mut bg3, 22, 2, &format!("DONE IN {} STEPS", c.steps.len().saturating_sub(1)));
    put_text(&mut bg3, 23, 2, &format!("KEPT {} OF {} FIXES", c.kept, critics));
    put_text(&mut bg3, 25, 2, "TOTAL");
    put_text(&mut bg3, 25, 8, &timer_text(frames));
    put_text(&mut bg3, 25, 14, "S");
    put_text(&mut bg3, 25, 17, &format!("SCORE {}", c.score));
    // The host's signature in the lower right of the canvas, in front.
    put_text(&mut bg3, SIG_ROW, SIG_COL, SIGNATURE);
    for t in &mut bg3[SIG_ROW * 32 + SIG_COL..SIG_ROW * 32 + SIG_COL + SIGNATURE.len()] {
        *t |= 0x2000;
    }
    let mut cgram = vec![0u16; 256];
    let sky = sky_bytes(k, usize::from(c.plan.time));
    let word = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    for i in 0..32 {
        cgram[32 + i] = word(sky, 2 * i);
        cgram[128 + i] = word(sky, 64 + 2 * i);
    }
    cgram[0] = color(kit::PANEL);
    cgram[1] = color(INK);
    cgram[2] = color(DIM);
    cgram[3] = color(INK);
    cgram[5] = color(PENCIL);
    cgram[6] = color(PENCIL_SOFT);
    cgram[7] = color(PENCIL);
    let mut blk = [[0u8; 3]; 16];
    for m in 1..6 {
        blk[m] = kit::BLOCKOUT_COLORS[m];
        blk[5 + m] = kit::BLOCKOUT_COLORS[m].map(|v| v.saturating_sub(3));
    }
    for (i, c) in blk.iter().enumerate() {
        cgram[64 + i] = color(*c);
    }
    for (i, c) in art::PAINTER_PAL.iter().enumerate() {
        cgram[240 + i] = color(*c);
    }
    Ppu { bg1, bg2, bg3, cgram, oam }
}

/// The timer's five columns: hundreds, tens, units, point, tenths.
pub(crate) fn timer_text(frames: u16) -> String {
    let tenths = (u32::from(frames) * TENTHS_STEP) >> 16;
    let (h, t, u, f) = (tenths / 1000 % 10, tenths / 100 % 10, tenths / 10 % 10, tenths % 10);
    let mut s = String::new();
    s.push(if h == 0 { ' ' } else { char::from(b'0' + h as u8) });
    s.push(if h == 0 && t == 0 { ' ' } else { char::from(b'0' + t as u8) });
    s.push(char::from(b'0' + u as u8));
    s.push('.');
    s.push(char::from(b'0' + f as u8));
    s
}

/// Draw the reference PPU state the way Mode 1 shows it.
/// The layer that owns a pixel of the finished frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Backdrop,
    Far,
    Near,
    Sprite,
    Text,
}

/// One pixel: its 15-bit colour, the layer on top, and the far layer's
/// colour underneath when that layer is opaque there.
#[derive(Clone, Copy)]
pub(crate) struct LayerPx {
    pub color: u16,
    pub layer: Layer,
    pub far: Option<u16>,
}

pub(crate) fn render(k: &kit::CartKit, p: &Ppu, time: usize) -> emu::RgbImage {
    let c8 = |w: u16| [((w & 31) * 255 / 31) as u8, ((w >> 5 & 31) * 255 / 31) as u8, ((w >> 10 & 31) * 255 / 31) as u8];
    let rgb = layers(k, p, time).iter().map(|px| c8(px.color)).collect();
    emu::RgbImage { width: 256, height: 224, rgb }
}

/// The frame as 256 x 224 pixels with their layers.
pub(crate) fn layers(k: &kit::CartKit, p: &Ppu, time: usize) -> Vec<LayerPx> {
    let font = font();
    let tile4 = |chr: &[u8], t: usize, x: usize, y: usize| -> u8 {
        let b = &chr[t * 32..t * 32 + 32];
        (0..4).fold(0, |v, pl| v | ((b[(pl / 2) * 16 + y * 2 + pl % 2] >> (7 - x)) & 1) << pl)
    };
    let bg_px = |map: &[u16], x: usize, y: usize| -> Option<u16> {
        let w = map[(y / 8) * 32 + x / 8];
        let t = usize::from(w & 0x3ff);
        let (mut tx, mut ty) = (x % 8, y % 8);
        if w & 0x4000 != 0 {
            tx = 7 - tx;
        }
        if w & 0x8000 != 0 {
            ty = 7 - ty;
        }
        if t * 32 + 32 > k.bgchr.len() {
            return None;
        }
        let c = tile4(&k.bgchr, t, tx, ty);
        (c != 0).then(|| p.cgram[usize::from(w >> 10 & 7) * 16 + usize::from(c)])
    };
    // Backdrop per line from the HDMA sky table.
    let sky = sky_bytes(k, time);
    let mut back = vec![0u16; 224];
    let (mut at, mut line) = (64 * 2, 0usize);
    while sky[at] != 0 && line < 224 {
        let n = usize::from(sky[at]);
        let w = u16::from_le_bytes([sky[at + 3], sky[at + 4]]);
        back[line..(line + n).min(224)].fill(w);
        line += n;
        at += 5;
    }
    let mut rgb = vec![LayerPx { color: 0, layer: Layer::Backdrop, far: None }; 256 * 224];
    for y in 0..224 {
        for x in 0..256 {
            let mut px = LayerPx { color: back[y], layer: Layer::Backdrop, far: None };
            if let Some(v) = bg_px(&p.bg2, x, y) {
                px = LayerPx { color: v, layer: Layer::Far, far: Some(v) };
            }
            if let Some(v) = bg_px(&p.bg1, x, y) {
                px.color = v;
                px.layer = Layer::Near;
            }
            rgb[y * 256 + x] = px;
        }
    }
    for s in (1..128).rev() {
        let o = &p.oam[4 * s..4 * s + 4];
        if o[1] == 240 {
            continue;
        }
        let x9 = (p.oam[512 + s / 4] >> (2 * (s % 4))) & 1;
        let x = i32::from(o[0]) - if x9 != 0 { 256 } else { 0 };
        let y = i32::from(o[1]);
        let tile = usize::from(o[2]) | usize::from(o[3] & 1) << 8;
        let pal = usize::from(o[3] >> 1 & 7);
        for yy in 0..16 {
            for xx in 0..16 {
                let t = tile + (xx / 8) + (yy / 8) * 16;
                let c = tile4(&k.objchr, t, xx % 8, yy % 8);
                let (sx, sy) = (x + xx as i32, (y + yy as i32) & 255);
                if c != 0 && (0..256).contains(&sx) && sy < 224 {
                    let at = sy as usize * 256 + sx as usize;
                    rgb[at].color = p.cgram[128 + pal * 16 + usize::from(c)];
                    rgb[at].layer = Layer::Sprite;
                }
            }
        }
    }
    for y in 0..224 {
        for x in 0..256 {
            let t = usize::from(p.bg3[(y / 8) * 32 + x / 8] & 0x3ff);
            if t > 0 && t < FONT_TILES && font[t * 16 + (y % 8) * 2] & (0x80 >> (x % 8)) != 0 {
                rgb[y * 256 + x].color = p.cgram[1];
                rgb[y * 256 + x].layer = Layer::Text;
            }
        }
    }
    rgb
}

/// `build --target scene-composer` and `composer-check --core <libretro.so>`.
pub(crate) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    let finishes = args.iter().any(|s| s == "--finishes");
    let img = if finishes { color_math::finish_image(repo)? } else { image(repo)? };
    let digest = sfc::sha256_hex(&img.rom);
    if !check {
        let default = if finishes { "build/scene-finishes.sfc" } else { "build/scene-composer.sfc" };
        let file = flag_path(args, "--out").unwrap_or_else(|| repo.join(default));
        if file.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|a| a == "--dry-run") {
            rombuild::publish_file(&file, &img.rom, args.iter().any(|a| a == "--force"))?;
        }
        return Ok(format!(
            "Scene Composer, {} KiB LoROM, {} captions, SHA256 {digest}",
            img.rom.len() / 1024,
            CAPTIONS.len()
        ));
    }
    check_core(args, &img, &digest)
}

/// The menu needs about 50 fields to appear. Down is held for two fields
/// per step, then A is held for two fields.
const PAD_START: u32 = 90;

fn press_field(caption: usize) -> u32 {
    PAD_START + 10 * caption as u32
}

pub(crate) fn image_bytes(repo: &Path) -> Result<Vec<u8>, String> {
    Ok(image(repo)?.rom)
}

pub(crate) fn caption_pad(caption: usize) -> impl Fn(u32) -> u16 {
    const DOWN: u16 = 1 << 5;
    const A: u16 = 1 << 8;
    move |f: u32| {
        let press = press_field(caption);
        if (PAD_START..press).contains(&f) && (f - PAD_START) % 10 < 2 {
            DOWN
        } else if (press..press + 2).contains(&f) {
            A
        } else {
            0
        }
    }
}

struct Run {
    frames: u16,
    completed: u32,
    steps: Vec<(reference::Step, u16)>,
    wram: Vec<u8>,
    image: Option<emu::RgbImage>,
    /// The frame as the core returned it, before cropping.
    raw: Option<emu::EmuFrame>,
}

fn replay(core: &Path, rom: &[u8], caption: usize) -> Result<Run, String> {
    let run = emu::drive_pad(core, rom, Some((W_DONE, 1)), 60 * 600, caption_pad(caption))?;
    let w = run.wram_prefix(0x10000)?.to_vec();
    let word = |at: usize| u16::from_le_bytes([w[at], w[at + 1]]);
    let n = usize::from(word(W_NSTEP));
    let mut steps = Vec::new();
    for s in 0..n.min(64) {
        let r = &w[W_LOG + 16 * s..W_LOG + 16 * s + 16];
        let step = reference::Step {
            kind: r[0],
            issue: r[1],
            obj: r[2],
            kept: r[3],
            before: r[4],
            after: r[5],
            hash: u16::from_le_bytes([r[6], r[7]]),
            placements: u16::from_le_bytes([r[10], r[11]]),
            backtracks: u16::from_le_bytes([r[12], r[13]]),
            evals: u16::from_le_bytes([r[14], r[15]]),
        };
        steps.push((step, u16::from_le_bytes([r[8], r[9]])));
    }
    let image = run.frame.as_ref().map(emu::crop_black);
    Ok(Run { frames: word(W_FRAMES), completed: run.frames, steps, wram: w, image, raw: run.frame })
}

/// Save a frame every half second of the build, from the menu press to the
/// final panel, as PNG files numbered in field order.
fn sequence(core: &Path, rom: &[u8], caption: usize, frames: u32, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let start = press_field(caption);
    let fields: Vec<u32> = (start..start + frames + 90).step_by(30).collect();
    let mut n = 0;
    emu::drive_pad_checkpoints(core, rom, caption_pad(caption), &fields, 0x200, |run| {
        if let Some(frame) = run.frame.as_ref() {
            let path = dir.join(format!("caption-{:02}-{:03}.png", caption + 1, n));
            std::fs::write(&path, emu::encode_png(&emu::crop_black(frame))?).map_err(|e| e.to_string())?;
        }
        n += 1;
        Ok(())
    })
}

fn compare(name: &str, got: &[u8], want: &[u8]) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{name} length {} differs from {}", got.len(), want.len()));
    }
    let diff: Vec<usize> = (0..got.len()).filter(|&i| got[i] != want[i]).collect();
    if let Some(&i) = diff.first() {
        let more: Vec<String> = diff.iter().take(12).map(|&k| format!("{k}:{:02x}/{:02x}", got[k], want[k])).collect();
        return Err(format!(
            "{name} differs in {} bytes, first at byte {i}: cartridge ${:02x}, reference ${:02x} [{}]",
            diff.len(),
            got[i],
            want[i],
            more.join(" ")
        ));
    }
    Ok(())
}

fn check_core(args: &[String], img: &Image, digest: &str) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("composer-check needs --core")?;
    let only: Option<usize> = crate::flag_value(args, "--caption").and_then(|v| v.parse().ok());
    let mut report = format!("Scene Composer {digest}\n");
    for (caption, &text) in CAPTIONS.iter().enumerate() {
        if only.is_some_and(|o| o != caption) {
            continue;
        }
        let plan = reference::parse(text);
        let mut r = Composer::new(&img.kits[plan.kit], caption);
        let score = r.run();
        let run = replay(&core, &img.rom, caption)?;
        if let (Some(dir), Some(frame)) = (flag_path(args, "--frames"), run.image.as_ref()) {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("cart-{:02}.png", caption + 1)), emu::encode_png(frame)?).map_err(|e| e.to_string())?;
        }
        if let Some(dir) = flag_path(args, "--sequence") {
            sequence(&core, &img.rom, caption, u32::from(run.frames), &dir)?;
        }
        let chosen = usize::from(u16::from_le_bytes([run.wram[W_CAPTION], run.wram[W_CAPTION + 1]]));
        if chosen != caption {
            return Err(format!("the menu chose caption {chosen}, expected {caption}"));
        }
        let overflow = u16::from_le_bytes([run.wram[W_NAR_OVF], run.wram[W_NAR_OVF + 1]]);
        if overflow != 0 {
            return Err(format!("{}: {overflow} narration rows ran past the panel", CAPTIONS[caption]));
        }
        let first_diff = (0..run.steps.len().max(r.steps.len())).find(|&i| run.steps.get(i).map(|s| &s.0) != r.steps.get(i));
        if let Some(i) = first_diff {
            return Err(format!(
                "{}: step {i} differs ({} steps on the cartridge, {} in the reference)\n cartridge {:?}\n reference {:?}",
                CAPTIONS[caption],
                run.steps.len(),
                r.steps.len(),
                run.steps.get(i).map(|s| s.0),
                r.steps.get(i)
            ));
        }
        compare("state", &run.wram[W_STATE..W_STATE + reference::STATE_BYTES], &r.s.bytes())?;
        let p = ppu(&r, caption, run.frames);
        if let Some(dir) = flag_path(args, "--frames") {
            let png = render(r.k, &p, usize::from(r.plan.time));
            let path = dir.join(format!("reference-{:02}.png", caption + 1));
            std::fs::write(&path, emu::encode_png(&png)?).map_err(|e| e.to_string())?;
        }
        let le = |v: &[u16]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let cg: Vec<u16> = (0..256)
            .map(|i| u16::from_le_bytes([run.wram[W_READ + 0x1800 + 2 * i], run.wram[W_READ + 0x1801 + 2 * i]]) & 0x7fff)
            .collect();
        let checks = [
            compare("BG1 shadow", &run.wram[0x1000..0x1000 + 1280], &le(&p.bg1)[..1280]),
            compare("BG2 shadow", &run.wram[0x1800..0x1800 + 1280], &le(&p.bg2)[..1280]),
            compare("BG1 map", &run.wram[W_READ..W_READ + 2048], &le(&p.bg1)),
            compare("BG2 map", &run.wram[W_READ + 0x800..W_READ + 0x1000], &le(&p.bg2)),
            compare("BG3 map", &run.wram[W_READ + 0x1000..W_READ + 0x1800], &le(&p.bg3)),
            compare("CGRAM", &le(&cg), &le(&p.cgram)),
            compare("OAM shadow", &run.wram[0x0a00..0x0a00 + 544], &p.oam),
            compare("OAM", &run.wram[W_READ + 0x1a00..W_READ + 0x1a00 + 544], &p.oam),
        ];
        let errors: Vec<String> = checks.into_iter().filter_map(Result::err).collect();
        if !errors.is_empty() {
            return Err(format!("{}: {}", CAPTIONS[caption], errors.join("\n")));
        }
        let _ = writeln!(
            report,
            "{:02} {:34} score {:3} steps {:2} (log records {:2}) fields {:5} = {:6.2} s at 60.0988 Hz, timer {} s",
            caption + 1,
            CAPTIONS[caption],
            score,
            // The panel's count: every record but the closing FINAL summary.
            r.steps.len() - 1,
            r.steps.len(),
            run.frames,
            f64::from(run.frames) / 60.0988,
            timer_text(run.frames).trim()
        );
    }
    report.push_str("Every step hash, the final state, BG1, BG2 and BG3 maps, CGRAM and OAM matched the Rust reference. Times are emulator fields from the A press to the final frame (parity tier: emulator, not hardware).");
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Narration rows hold 28 characters (columns 2 to 29) and a page two
    /// rows. Every row the show composes, with the longest subject name in
    /// each name slot, must fit, and every word must be one the font draws.
    #[test]
    fn narration_rows_fit_the_panel() {
        let src = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scene_composer/compose_paint.inc"),
        )
        .unwrap();
        let mut msg = std::collections::HashMap::new();
        for line in src.lines() {
            if let Some((label, rest)) = line.split_once(": .byte \"")
                && label.starts_with("msg_")
            {
                let text = rest.split('"').next().unwrap();
                assert!(text.bytes().all(|b| b == b' ' || text_tile(b) != 0), "{label} has a character the font lacks");
                msg.insert(label.to_string(), text.to_string());
            }
        }
        let name = art::NAMES.iter().map(|n| n.len()).max().unwrap();
        for (label, text) in &msg {
            assert!(text.len() <= 28, "{label} is {} characters", text.len());
        }
        // Rows built from pieces: N is the longest name, other entries
        // are labels.
        let rows: &[&[&str]] = &[
            &["N", "msg_support"],
            &["msg_the", "N", "msg_sits_on"],
            &["msg_the", "N", "msg_goes_in"],
            &["msg_the", "N", "msg_sits_high"],
            &["msg_the", "N", "msg_keeps"],
            &["msg_the", "N", "msg_up_high"],
            &["msg_the", "N", "msg_goes_on"],
            &["N", "msg_dot"],
            &["msg_in_goes", "N", "msg_on_the"],
            &["msg_third_right", "msg_star"],
            &["msg_third_left", "msg_star"],
            &["msg_side_mid", "msg_to_balance"],
            &["msg_a", "N", "msg_sets"],
            &["msg_slide", "N", "msg_over_dot"],
            &["msg_set", "N", "msg_again"],
            &["msg_touches", "msg_right_dot"],
        ];
        for row in rows {
            let width: usize = row
                .iter()
                .map(|p| if *p == "N" { name } else { msg.get(*p).unwrap_or_else(|| panic!("no {p}")).len() })
                .sum();
            assert!(width <= 28, "{row:?} is {width} characters");
        }
    }

    #[test]
    fn reference_runs_every_caption() {
        let kits: Vec<kit::CartKit> = (0..3).map(|k| kit::build(k).unwrap()).collect();
        for (c, &text) in CAPTIONS.iter().enumerate() {
            let plan = reference::parse(text);
            let mut r = Composer::new(&kits[plan.kit], c);
            let score = r.run();
            assert!(score > 50, "{text} scored {score}");
            assert_eq!(r.steps.first().unwrap().kind, reference::S_PLAN);
            assert_eq!(r.steps.last().unwrap().kind, reference::S_FINAL);
            if let Ok(dir) = std::env::var("COMPOSER_FRAMES") {
                let p = ppu(&r, c, 600);
                let png = render(&kits[plan.kit], &p, usize::from(plan.time));
                std::fs::write(format!("{dir}/ref-{:02}.png", c + 1), emu::encode_png(&png).unwrap()).unwrap();
            }
        }
    }

    #[test]
    fn timer_matches_its_field_rate() {
        assert_eq!(timer_text(0), "  0.0");
        assert_eq!(timer_text(601), " 10.0");
        assert_eq!(timer_text(600), "  9.9");
        assert_eq!(timer_text(6010), "100.0");
    }

    #[test]
    fn planner_reads_every_caption() {
        let p = reference::parse("A BELL IN A MUSEUM CASE");
        assert!(p.gallery && p.kit == kit::INTERIOR && p.rels == vec![(0, reference::R_IN, 1)]);
        let p = reference::parse("A FOX BY THE POND AT DUSK");
        assert_eq!((p.kit, p.time, p.srels.clone()), (kit::POND, 1, vec![(0, reference::R_NEARWATER)]));
        let p = reference::parse("TWO BOATS AND A PINE ON THE COAST");
        assert_eq!(p.items, vec![(art::K_BOAT, 2), (art::K_PINE, 1)]);
        assert!(p.rels.is_empty());
        let p = reference::parse("A SAILBOAT UNDER THE MOON");
        assert_eq!((p.time, p.rels.clone()), (2, vec![(0, reference::R_UNDER, 1)]));
    }
}
