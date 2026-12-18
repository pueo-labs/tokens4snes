//! Shape-program writer (#74): bounded `.shp` drawing grammar (<= 256 tokens),
//! fail-closed legality automaton, period SNES BGR555 4-step material ramps,
//! deterministic integer 32x32 rasterizer + 4-connected outline cleanup + 4bpp
//! SNES tile packer, semantic teacher-row verifier (rejecting planted
//! legal-but-wrong reversed or wrong-leg-count shapes), open-ended role-aware
//! learned writer (multiply-free T3Gray, zero stored subject templates), and
//! dual-core native 65816 verifier (`shape-check --core <libretro.so>`).

use crate::model_pkg::{
    check_package, CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest,
    RoundingRule, SealedBinding, TensorFormat, TensorSpec,
};
use crate::scratch::Scratch;
use crate::{emu, flag_path, rombuild, sfc};
use std::path::Path;

// ------------------------------------------------------------ Bounded .shp Token Grammar (< 256 tokens)

pub(crate) const OP_END: u8 = 0x00;
pub(crate) const OP_PAL: u8 = 0x01; // OP_PAL <slot:0..2> <ramp:0..7>
pub(crate) const OP_PART: u8 = 0x02; // OP_PART <part_tag:0..15>
pub(crate) const OP_RECT: u8 = 0x03; // OP_RECT <col:1..15> <x> <y> <w> <h>
pub(crate) const OP_ELLIPSE: u8 = 0x04; // OP_ELLIPSE <col:1..15> <cx> <cy> <rx> <ry>
pub(crate) const OP_POLY3: u8 = 0x05; // OP_POLY3 <col:1..15> <x0> <y0> <x1> <y1> <x2> <y2>
pub(crate) const OP_LINE: u8 = 0x06; // OP_LINE <col:1..15> <x0> <y0> <x1> <y1>
pub(crate) const OP_DOT: u8 = 0x07; // OP_DOT <col:1..15> <x> <y>
pub(crate) const OP_ERASE_RECT: u8 = 0x08; // OP_ERASE_RECT <x> <y> <w> <h>

// Semantic part tags (0..=15).
pub(crate) const PART_BODY: u8 = 0;
pub(crate) const PART_HEAD: u8 = 1;
pub(crate) const PART_TAIL: u8 = 2;
pub(crate) const PART_EAR: u8 = 3;
pub(crate) const PART_FIN: u8 = 4;
pub(crate) const PART_LEG: u8 = 5;
pub(crate) const PART_WING: u8 = 6;
pub(crate) const PART_HANDLE: u8 = 7;
pub(crate) const PART_CROWN: u8 = 8;
pub(crate) const PART_DETAIL: u8 = 9;

pub(crate) const MAX_PROG_BYTES: usize = 128;
pub(crate) const MAX_PRIMS: usize = 24;
pub(crate) const CANVAS_W: usize = 32;
pub(crate) const CANVAS_H: usize = 32;
pub(crate) const MAX_TILES: usize = 16; // 4x4 SNES 4bpp tiles = 512 VRAM bytes

// Period 1991-1995 SNES BGR555 4-step hue-shifted material ramps:
// [outline, shadow, mid, highlight]. Every adjacent step is H6-safe (distinct
// luminance, zero black-merge collapse).
pub(crate) const N_RAMPS: usize = 8;
pub(crate) const RAMP_FUR_WARM: u8 = 0;
pub(crate) const RAMP_SCALE_TEAL: u8 = 1;
pub(crate) const RAMP_WOOD_OAK: u8 = 2;
pub(crate) const RAMP_STONE_SLATE: u8 = 3;
pub(crate) const RAMP_BRASS_GOLD: u8 = 4;
pub(crate) const RAMP_LEAF_PINE: u8 = 5;
pub(crate) const RAMP_CLAY_RED: u8 = 6;
pub(crate) const RAMP_CREAM_SAIL: u8 = 7;

const fn bgr555(r: u16, g: u16, b: u16) -> u16 {
    (r & 31) | ((g & 31) << 5) | ((b & 31) << 10)
}

pub(crate) const MATERIAL_RAMPS: [[u16; 4]; N_RAMPS] = [
    // 0: FUR_WARM (ginger/amber coat)
    [bgr555(7, 3, 2), bgr555(16, 8, 4), bgr555(24, 15, 7), bgr555(30, 24, 15)],
    // 1: SCALE_TEAL (sea-green marine scales)
    [bgr555(2, 6, 7), bgr555(5, 13, 14), bgr555(10, 21, 20), bgr555(20, 28, 26)],
    // 2: WOOD_OAK (warm owl/timber brown)
    [bgr555(5, 3, 2), bgr555(12, 8, 5), bgr555(19, 14, 9), bgr555(26, 21, 15)],
    // 3: STONE_SLATE (harbor iron/slate)
    [bgr555(4, 4, 6), bgr555(10, 11, 14), bgr555(17, 19, 22), bgr555(25, 27, 29)],
    // 4: BRASS_GOLD (gilt brass/crown)
    [bgr555(7, 5, 2), bgr555(16, 12, 4), bgr555(25, 20, 7), bgr555(31, 28, 16)],
    // 5: LEAF_PINE (deep forest/shell green)
    [bgr555(2, 5, 3), bgr555(6, 12, 6), bgr555(11, 19, 10), bgr555(19, 26, 16)],
    // 6: CLAY_RED (terracotta/fox rust)
    [bgr555(7, 2, 2), bgr555(16, 5, 4), bgr555(24, 10, 7), bgr555(30, 19, 14)],
    // 7: CREAM_SAIL (ivory/parchment)
    [bgr555(7, 6, 5), bgr555(15, 14, 11), bgr555(23, 22, 18), bgr555(30, 29, 25)],
];

// Color indices 13..=15 are shared neutral accents (eye ink, cream glint, gilt spark).
pub(crate) const COL_INK: u8 = 13;
pub(crate) const COL_GLINT: u8 = 14;
pub(crate) const COL_GOLD_SPARK: u8 = 15;

// Palette slot base colors: slot 0 -> 1..=4, slot 1 -> 5..=8, slot 2 -> 9..=12.
// Within each 4-color ramp: +0 outline, +1 shadow, +2 mid, +3 highlight.
const fn slot_col(slot: u8, step: u8) -> u8 {
    1 + slot * 4 + step
}

/// `.shp` opcodes as (name, opcode byte, operand byte count), in opcode order.
pub(crate) const SHP_OPCODES: [(&str, u8, u8); 9] = [
    ("END", OP_END, 0),
    ("PAL", OP_PAL, 2),
    ("PART", OP_PART, 1),
    ("RECT", OP_RECT, 5),
    ("ELLIPSE", OP_ELLIPSE, 5),
    ("POLY3", OP_POLY3, 7),
    ("LINE", OP_LINE, 5),
    ("DOT", OP_DOT, 3),
    ("ERASE_RECT", OP_ERASE_RECT, 4),
];

/// Semantic part tags as (name, tag), in tag order.
pub(crate) const SHP_PARTS: [(&str, u8); 10] = [
    ("BODY", PART_BODY),
    ("HEAD", PART_HEAD),
    ("TAIL", PART_TAIL),
    ("EAR", PART_EAR),
    ("FIN", PART_FIN),
    ("LEG", PART_LEG),
    ("WING", PART_WING),
    ("HANDLE", PART_HANDLE),
    ("CROWN", PART_CROWN),
    ("DETAIL", PART_DETAIL),
];

/// Material ramp names as (name, ramp index), in ramp order.
pub(crate) const SHP_RAMPS: [(&str, u8); N_RAMPS] = [
    ("FUR_WARM", RAMP_FUR_WARM),
    ("SCALE_TEAL", RAMP_SCALE_TEAL),
    ("WOOD_OAK", RAMP_WOOD_OAK),
    ("STONE_SLATE", RAMP_STONE_SLATE),
    ("BRASS_GOLD", RAMP_BRASS_GOLD),
    ("LEAF_PINE", RAMP_LEAF_PINE),
    ("CLAY_RED", RAMP_CLAY_RED),
    ("CREAM_SAIL", RAMP_CREAM_SAIL),
];

/// Canonical bytes of the `.shp` bytecode symbol set: the grammar limits, every opcode
/// with its operand count, every part tag, every material ramp with its four BGR555
/// colors, and the three shared accent colors. One LF-terminated, tab-separated line each.
pub(crate) fn shp_symbol_set_bytes() -> Vec<u8> {
    symbol_set_bytes_of(&SHP_OPCODES, &SHP_PARTS, &MATERIAL_RAMPS)
}

fn symbol_set_bytes_of(
    opcodes: &[(&str, u8, u8)],
    parts: &[(&str, u8)],
    ramps: &[[u16; 4]; N_RAMPS],
) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "limit\tmax_prog_bytes\t{MAX_PROG_BYTES}");
    let _ = writeln!(out, "limit\tmax_prims\t{MAX_PRIMS}");
    let _ = writeln!(out, "limit\tcanvas\t{CANVAS_W}\t{CANVAS_H}");
    for &(name, op, operands) in opcodes {
        let _ = writeln!(out, "op\t{op}\t{name}\t{operands}");
    }
    for &(name, tag) in parts {
        let _ = writeln!(out, "part\t{tag}\t{name}");
    }
    for &(name, ramp) in &SHP_RAMPS {
        let c = ramps[usize::from(ramp)];
        let _ = writeln!(
            out,
            "ramp\t{ramp}\t{name}\t{:04x}\t{:04x}\t{:04x}\t{:04x}",
            c[0], c[1], c[2], c[3]
        );
    }
    for (name, col) in [("INK", COL_INK), ("GLINT", COL_GLINT), ("GOLD_SPARK", COL_GOLD_SPARK)] {
        let _ = writeln!(out, "accent\t{col}\t{name}");
    }
    out.into_bytes()
}

// ------------------------------------------------------------ Fail-Closed Legality Automaton

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AutomatonReport {
    pub legal: bool,
    pub n_prims: u8,
    pub n_tokens: u8,
    pub ramps: [u8; 3],
    pub error: Option<String>,
}

/// Fail-closed `.shp` bytecode validator. Mirrors `automaton_validate` in `src/bench_shape.s`.
pub(crate) fn validate_program(prog: &[u8]) -> AutomatonReport {
    let fail = |msg: &str| AutomatonReport {
        legal: false,
        n_prims: 0,
        n_tokens: prog.len().min(255) as u8,
        ramps: [0, 1, 4],
        error: Some(msg.to_string()),
    };
    if prog.is_empty() || prog.len() > MAX_PROG_BYTES {
        return fail("program length out of bounds");
    }
    let mut pc = 0usize;
    let mut n_prims = 0usize;
    let mut ramps = [0u8, 1u8, 4u8];
    let mut saw_end = false;
    while pc < prog.len() {
        let op = prog[pc];
        pc += 1;
        match op {
            OP_END => {
                saw_end = true;
                break;
            }
            OP_PAL => {
                if pc + 2 > prog.len() {
                    return fail("truncated PAL");
                }
                let slot = prog[pc];
                let ramp = prog[pc + 1];
                if slot > 2 || usize::from(ramp) >= N_RAMPS {
                    return fail("PAL slot or ramp out of range");
                }
                ramps[usize::from(slot)] = ramp;
                pc += 2;
            }
            OP_PART => {
                if pc + 1 > prog.len() {
                    return fail("truncated PART");
                }
                if prog[pc] > 15 {
                    return fail("PART tag out of range");
                }
                pc += 1;
            }
            OP_RECT => {
                if pc + 5 > prog.len() {
                    return fail("truncated RECT");
                }
                let (c, x, y, w, h) = (prog[pc], prog[pc + 1], prog[pc + 2], prog[pc + 3], prog[pc + 4]);
                if !(1..=15).contains(&c) || w == 0 || h == 0 || usize::from(x) + usize::from(w) > CANVAS_W || usize::from(y) + usize::from(h) > CANVAS_H {
                    return fail("RECT bounds or palette invalid");
                }
                n_prims += 1;
                pc += 5;
            }
            OP_ELLIPSE => {
                if pc + 5 > prog.len() {
                    return fail("truncated ELLIPSE");
                }
                let (c, cx, cy, rx, ry) = (prog[pc], prog[pc + 1], prog[pc + 2], prog[pc + 3], prog[pc + 4]);
                if !(1..=15).contains(&c) || rx == 0 || ry == 0 || rx > 12 || ry > 12 || usize::from(cx) >= CANVAS_W || usize::from(cy) >= CANVAS_H {
                    return fail("ELLIPSE bounds or palette invalid");
                }
                n_prims += 1;
                pc += 5;
            }
            OP_POLY3 => {
                if pc + 7 > prog.len() {
                    return fail("truncated POLY3");
                }
                let c = prog[pc];
                if !(1..=15).contains(&c) || prog[pc + 1..pc + 7].iter().any(|&v| usize::from(v) >= CANVAS_W) {
                    return fail("POLY3 bounds or palette invalid");
                }
                n_prims += 1;
                pc += 7;
            }
            OP_LINE => {
                if pc + 5 > prog.len() {
                    return fail("truncated LINE");
                }
                let c = prog[pc];
                if !(1..=15).contains(&c) || prog[pc + 1..pc + 5].iter().any(|&v| usize::from(v) >= CANVAS_W) {
                    return fail("LINE bounds or palette invalid");
                }
                n_prims += 1;
                pc += 5;
            }
            OP_DOT => {
                if pc + 3 > prog.len() {
                    return fail("truncated DOT");
                }
                let (c, x, y) = (prog[pc], prog[pc + 1], prog[pc + 2]);
                if !(1..=15).contains(&c) || usize::from(x) >= CANVAS_W || usize::from(y) >= CANVAS_H {
                    return fail("DOT bounds or palette invalid");
                }
                n_prims += 1;
                pc += 3;
            }
            OP_ERASE_RECT => {
                if pc + 4 > prog.len() {
                    return fail("truncated ERASE_RECT");
                }
                let (x, y, w, h) = (prog[pc], prog[pc + 1], prog[pc + 2], prog[pc + 3]);
                if w == 0 || h == 0 || usize::from(x) + usize::from(w) > CANVAS_W || usize::from(y) + usize::from(h) > CANVAS_H {
                    return fail("ERASE_RECT bounds invalid");
                }
                n_prims += 1;
                pc += 4;
            }
            _ => return fail("unknown opcode"),
        }
        if n_prims > MAX_PRIMS {
            return fail("exceeded maximum primitive count");
        }
    }
    if !saw_end {
        return fail("missing END token");
    }
    if n_prims == 0 {
        return fail("program contains zero primitives");
    }
    AutomatonReport {
        legal: true,
        n_prims: n_prims as u8,
        n_tokens: pc as u8,
        ramps,
        error: None,
    }
}

// ------------------------------------------------------------ Exact Integer 32x32 Rasterizer + 4bpp Packer

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RasterResult {
    pub legal: bool,
    pub canvas: [u8; CANVAS_W * CANVAS_H],
    pub tiles_4bpp: [u8; MAX_TILES * 32],
    pub nonempty_tiles: u8,
    pub opaque_pixels: u16,
    pub cgram_16: [u16; 16],
}

fn edge_fn(ax: i16, ay: i16, bx: i16, by: i16, px: i16, py: i16) -> i16 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

/// Exact integer rasterizer + 4-connected period outline cleanup + 4bpp SNES bitplane encoder.
/// Mirrors `rasterize_shp`, `outline_cleanup`, and `pack_4bpp_tiles` in `src/bench_shape.s` bit-for-bit.
pub(crate) fn rasterize_program(prog: &[u8]) -> RasterResult {
    let rep = validate_program(prog);
    let mut canvas = [0u8; CANVAS_W * CANVAS_H];
    let mut tiles_4bpp = [0u8; MAX_TILES * 32];
    let mut cgram_16 = [0u16; 16];
    for slot in 0..3 {
        let ramp = MATERIAL_RAMPS[usize::from(rep.ramps[slot])];
        for step in 0..4 {
            cgram_16[1 + slot * 4 + step] = ramp[step];
        }
    }
    cgram_16[usize::from(COL_INK)] = bgr555(3, 3, 4);
    cgram_16[usize::from(COL_GLINT)] = bgr555(31, 30, 27);
    cgram_16[usize::from(COL_GOLD_SPARK)] = bgr555(31, 26, 9);

    if !rep.legal {
        return RasterResult {
            legal: false,
            canvas,
            tiles_4bpp,
            nonempty_tiles: 0,
            opaque_pixels: 0,
            cgram_16,
        };
    }

    let mut pc = 0usize;
    while pc < prog.len() {
        let op = prog[pc];
        pc += 1;
        match op {
            OP_END => break,
            OP_PAL => pc += 2,
            OP_PART => pc += 1,
            OP_RECT => {
                let (c, x0, y0, w, h) = (
                    prog[pc],
                    usize::from(prog[pc + 1]),
                    usize::from(prog[pc + 2]),
                    usize::from(prog[pc + 3]),
                    usize::from(prog[pc + 4]),
                );
                for y in y0..(y0 + h) {
                    for x in x0..(x0 + w) {
                        canvas[y * CANVAS_W + x] = c;
                    }
                }
                pc += 5;
            }
            OP_ELLIPSE => {
                let c = prog[pc];
                let cx = i16::from(prog[pc + 1]);
                let cy = i16::from(prog[pc + 2]);
                let rx = i16::from(prog[pc + 3]);
                let ry = i16::from(prog[pc + 4]);
                let rx2 = (rx as u16) * (rx as u16);
                let ry2 = (ry as u16) * (ry as u16);
                let rhs = rx2 * ry2; // max 144 * 144 = 20,736 <= 65,535 (fits u16!)
                let y0 = (cy - ry).max(0);
                let y1 = (cy + ry).min((CANVAS_H - 1) as i16);
                let x0 = (cx - rx).max(0);
                let x1 = (cx + rx).min((CANVAS_W - 1) as i16);
                for y in y0..=y1 {
                    let dy = (y - cy).unsigned_abs();
                    let dy2_rx2 = dy * dy * rx2;
                    for x in x0..=x1 {
                        let dx = (x - cx).unsigned_abs();
                        let lhs = dx * dx * ry2 + dy2_rx2;
                        if lhs <= rhs {
                            canvas[(y as usize) * CANVAS_W + (x as usize)] = c;
                        }
                    }
                }
                pc += 5;
            }
            OP_POLY3 => {
                let c = prog[pc];
                let (x0, y0) = (i16::from(prog[pc + 1]), i16::from(prog[pc + 2]));
                let (x1, y1) = (i16::from(prog[pc + 3]), i16::from(prog[pc + 4]));
                let (x2, y2) = (i16::from(prog[pc + 5]), i16::from(prog[pc + 6]));
                let min_x = x0.min(x1).min(x2);
                let max_x = x0.max(x1).max(x2);
                let min_y = y0.min(y1).min(y2);
                let max_y = y0.max(y1).max(y2);
                for y in min_y..=max_y {
                    for x in min_x..=max_x {
                        let e0 = edge_fn(x0, y0, x1, y1, x, y);
                        let e1 = edge_fn(x1, y1, x2, y2, x, y);
                        let e2 = edge_fn(x2, y2, x0, y0, x, y);
                        let pos = e0 >= 0 && e1 >= 0 && e2 >= 0;
                        let neg = e0 <= 0 && e1 <= 0 && e2 <= 0;
                        if pos || neg {
                            canvas[(y as usize) * CANVAS_W + (x as usize)] = c;
                        }
                    }
                }
                pc += 7;
            }
            OP_LINE => {
                let c = prog[pc];
                let (mut x0, mut y0) = (i16::from(prog[pc + 1]), i16::from(prog[pc + 2]));
                let (x1, y1) = (i16::from(prog[pc + 3]), i16::from(prog[pc + 4]));
                let dx = (x1 - x0).abs();
                let sx: i16 = if x0 < x1 { 1 } else { -1 };
                let dy = -(y1 - y0).abs();
                let sy: i16 = if y0 < y1 { 1 } else { -1 };
                let mut err = dx + dy;
                loop {
                    canvas[(y0 as usize) * CANVAS_W + (x0 as usize)] = c;
                    if x0 == x1 && y0 == y1 {
                        break;
                    }
                    let e2 = err << 1;
                    if e2 >= dy {
                        err += dy;
                        x0 += sx;
                    }
                    if e2 <= dx {
                        err += dx;
                        y0 += sy;
                    }
                }
                pc += 5;
            }
            OP_DOT => {
                let (c, x, y) = (prog[pc], usize::from(prog[pc + 1]), usize::from(prog[pc + 2]));
                canvas[y * CANVAS_W + x] = c;
                pc += 3;
            }
            OP_ERASE_RECT => {
                let (x0, y0, w, h) = (
                    usize::from(prog[pc]),
                    usize::from(prog[pc + 1]),
                    usize::from(prog[pc + 2]),
                    usize::from(prog[pc + 3]),
                );
                for y in y0..(y0 + h) {
                    for x in x0..(x0 + w) {
                        canvas[y * CANVAS_W + x] = 0;
                    }
                }
                pc += 4;
            }
            _ => break,
        }
    }

    // Pixel-art cleanup: 4-connected ramp-matched dark outline on transparent border pixels.
    let mut cleaned = canvas;
    for y in 0..CANVAS_H {
        for x in 0..CANVAS_W {
            if canvas[y * CANVAS_W + x] != 0 {
                continue;
            }
            let mut nb_col = 0u8;
            if y > 0 && canvas[(y - 1) * CANVAS_W + x] != 0 {
                nb_col = canvas[(y - 1) * CANVAS_W + x];
            } else if y + 1 < CANVAS_H && canvas[(y + 1) * CANVAS_W + x] != 0 {
                nb_col = canvas[(y + 1) * CANVAS_W + x];
            } else if x > 0 && canvas[y * CANVAS_W + x - 1] != 0 {
                nb_col = canvas[y * CANVAS_W + x - 1];
            } else if x + 1 < CANVAS_W && canvas[y * CANVAS_W + x + 1] != 0 {
                nb_col = canvas[y * CANVAS_W + x + 1];
            }
            if (1..=12).contains(&nb_col) {
                cleaned[y * CANVAS_W + x] = ((nb_col - 1) & !3) + 1;
            } else if nb_col >= 13 {
                cleaned[y * CANVAS_W + x] = COL_INK;
            }
        }
    }
    canvas = cleaned;

    let opaque_pixels = canvas.iter().filter(|&&p| p != 0).count() as u16;
    // Pack 4x4 SNES 4bpp tiles (32 bytes per tile).
    let mut nonempty_tiles = 0u8;
    for ty in 0..4usize {
        for tx in 0..4usize {
            let tidx = ty * 4 + tx;
            let base = tidx * 32;
            let mut any_nz = false;
            for ry in 0..8usize {
                let mut p0 = 0u8;
                let mut p1 = 0u8;
                let mut p2 = 0u8;
                let mut p3 = 0u8;
                for rx in 0..8usize {
                    let px = canvas[(ty * 8 + ry) * CANVAS_W + (tx * 8 + rx)];
                    if px != 0 {
                        any_nz = true;
                    }
                    let bit = 1u8 << (7 - rx);
                    if px & 1 != 0 {
                        p0 |= bit;
                    }
                    if px & 2 != 0 {
                        p1 |= bit;
                    }
                    if px & 4 != 0 {
                        p2 |= bit;
                    }
                    if px & 8 != 0 {
                        p3 |= bit;
                    }
                }
                tiles_4bpp[base + ry * 2] = p0;
                tiles_4bpp[base + ry * 2 + 1] = p1;
                tiles_4bpp[base + 16 + ry * 2] = p2;
                tiles_4bpp[base + 16 + ry * 2 + 1] = p3;
            }
            if any_nz {
                nonempty_tiles += 1;
            }
        }
    }

    let legal = opaque_pixels >= 24 && usize::from(nonempty_tiles) <= MAX_TILES;
    RasterResult {
        legal,
        canvas,
        tiles_4bpp,
        nonempty_tiles,
        opaque_pixels,
        cgram_16,
    }
}

// ------------------------------------------------------------ Compositional Geometry Slots & Bytecode Emitter

/// 8 factorized compositional geometry slots predicted directly by the learned
/// 65816 neural network (`8 x 8 x 4 x 4 x 4 x 4 x 4 x 4 = 262,144` valid shapes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShapeSlots {
    pub primary_ramp: u8,   // 0..8
    pub secondary_ramp: u8, // 0..8
    pub body: u8,           // 0=quadruped, 1=marine_oval, 2=avian_upright, 3=vessel
    pub head: u8,           // 0=mammal_head, 1=marine_face, 2=avian_head, 3=vessel_lid_spout
    pub crest: u8,          // 0=none, 1=pointed_ears, 2=dorsal_fin, 3=brass_crown
    pub tail: u8,           // 0=none, 1=curved_furry_tail, 2=forked_fish_tail, 3=short_stub_tail
    pub legs: u8,           // 0=zero_legs, 1=two_legs, 2=four_legs, 3=pedestal_base
    pub detail: u8,         // 0=none, 1=bird_wings, 2=collar_band, 3=side_handle
}

impl ShapeSlots {
    pub fn as_bytes(self) -> [u8; 8] {
        [
            self.primary_ramp,
            self.secondary_ramp,
            self.body,
            self.head,
            self.crest,
            self.tail,
            self.legs,
            self.detail,
        ]
    }
}

/// Emit canonical `.shp` bytecode from 8 learned compositional slots.
/// Mirrors `emit_shp_program` in `src/bench_shape.s` byte-for-byte.
pub(crate) fn emit_program(s: ShapeSlots) -> Vec<u8> {
    let mut p = Vec::with_capacity(MAX_PROG_BYTES);
    let r0 = s.primary_ramp.min(7);
    let r1 = s.secondary_ramp.min(7);
    let r2 = RAMP_BRASS_GOLD;
    p.extend_from_slice(&[OP_PAL, 0, r0, OP_PAL, 1, r1, OP_PAL, 2, r2]);

    // 1. Legs / base (drawn under body so torso joins cleanly).
    match s.legs {
        1 => {
            p.extend_from_slice(&[
                OP_PART, PART_LEG,
                OP_LINE, slot_col(0, 1), 13, 22, 13, 28,
                OP_LINE, slot_col(0, 1), 18, 22, 18, 28,
            ]);
        }
        2 => {
            p.extend_from_slice(&[
                OP_PART, PART_LEG,
                OP_LINE, slot_col(0, 1), 10, 21, 10, 28,
                OP_LINE, slot_col(0, 1), 13, 21, 13, 28,
                OP_LINE, slot_col(0, 1), 18, 21, 18, 28,
                OP_LINE, slot_col(0, 1), 21, 21, 21, 28,
            ]);
        }
        3 => {
            p.extend_from_slice(&[
                OP_PART, PART_LEG,
                OP_RECT, slot_col(0, 1), 9, 25, 14, 3,
            ]);
        }
        _ => {
            if s.body == 1 {
                // Ventral fin for 0-leg marine body.
                p.extend_from_slice(&[
                    OP_PART, PART_FIN,
                    OP_POLY3, slot_col(0, 1), 13, 22, 16, 26, 19, 22,
                ]);
            }
        }
    }

    // 2. Tail / rear appendage (slot 1 ramp!).
    match s.tail {
        1 => {
            // Curved upright furry cat/fox tail.
            p.extend_from_slice(&[
                OP_PART, PART_TAIL,
                OP_LINE, slot_col(1, 2), 22, 17, 26, 13,
                OP_LINE, slot_col(1, 2), 26, 13, 25, 8,
                OP_LINE, slot_col(1, 3), 23, 17, 27, 13,
            ]);
        }
        2 => {
            // Forked fish tail (triangle + rear fork carve!).
            p.extend_from_slice(&[
                OP_PART, PART_TAIL,
                OP_POLY3, slot_col(1, 2), 21, 17, 29, 10, 29, 24,
                OP_ERASE_RECT, 28, 15, 2, 5,
                OP_DOT, slot_col(1, 3), 26, 14,
            ]);
        }
        3 => {
            // Short stub tail.
            p.extend_from_slice(&[
                OP_PART, PART_TAIL,
                OP_LINE, slot_col(1, 2), 22, 18, 25, 16,
                OP_LINE, slot_col(1, 3), 22, 17, 25, 15,
            ]);
        }
        _ => {}
    }

    // 3. Wings / side handle / collar (drawn around body).
    if s.detail == 1 {
        // Spread bird wings in slot 1 ramp!
        p.extend_from_slice(&[
            OP_PART, PART_WING,
            OP_POLY3, slot_col(1, 2), 11, 15, 3, 9, 6, 20,
            OP_POLY3, slot_col(1, 2), 21, 15, 29, 9, 26, 20,
        ]);
    } else if s.detail == 3 {
        p.extend_from_slice(&[
            OP_PART, PART_HANDLE,
            OP_RECT, slot_col(1, 2), 22, 15, 5, 7,
            OP_ERASE_RECT, 23, 17, 3, 3,
        ]);
    }

    // 4. Primary body (slot 0 ramp!).
    match s.body {
        0 => {
            // Quadruped horizontal torso.
            p.extend_from_slice(&[
                OP_PART, PART_BODY,
                OP_ELLIPSE, slot_col(0, 2), 16, 18, 7, 4,
                OP_ELLIPSE, slot_col(0, 3), 15, 16, 4, 2,
            ]);
        }
        1 => {
            // Streamlined marine oval.
            p.extend_from_slice(&[
                OP_PART, PART_BODY,
                OP_ELLIPSE, slot_col(0, 2), 15, 17, 8, 5,
                OP_ELLIPSE, slot_col(0, 3), 14, 15, 5, 2,
            ]);
        }
        2 => {
            // Upright avian/owl ovoid.
            p.extend_from_slice(&[
                OP_PART, PART_BODY,
                OP_ELLIPSE, slot_col(0, 2), 16, 19, 5, 6,
                OP_ELLIPSE, slot_col(0, 3), 16, 20, 3, 3,
            ]);
        }
        _ => {
            // Vessel / kettle / lantern housing.
            p.extend_from_slice(&[
                OP_PART, PART_BODY,
                OP_RECT, slot_col(0, 2), 10, 15, 12, 10,
                OP_ELLIPSE, slot_col(0, 3), 16, 15, 6, 3,
            ]);
        }
    }

    // 5. Head / face structure.
    match s.head {
        0 => {
            // Mammal head with eye glint.
            p.extend_from_slice(&[
                OP_PART, PART_HEAD,
                OP_ELLIPSE, slot_col(0, 2), 9, 12, 4, 4,
                OP_DOT, COL_INK, 7, 11,
                OP_DOT, COL_GLINT, 8, 10,
            ]);
        }
        1 => {
            // Marine face: eye + gill arc.
            p.extend_from_slice(&[
                OP_PART, PART_HEAD,
                OP_DOT, COL_INK, 10, 16,
                OP_DOT, COL_GLINT, 9, 15,
                OP_LINE, slot_col(0, 1), 13, 15, 13, 19,
            ]);
        }
        2 => {
            // Avian round head with beak & twin eyes.
            p.extend_from_slice(&[
                OP_PART, PART_HEAD,
                OP_ELLIPSE, slot_col(0, 2), 16, 10, 4, 4,
                OP_POLY3, slot_col(2, 2), 15, 11, 17, 11, 16, 14,
                OP_DOT, COL_INK, 14, 9,
                OP_DOT, COL_INK, 18, 9,
            ]);
        }
        _ => {
            // Vessel lid & pouring spout.
            p.extend_from_slice(&[
                OP_PART, PART_HEAD,
                OP_RECT, slot_col(2, 2), 13, 10, 6, 2,
                OP_LINE, slot_col(0, 3), 10, 18, 6, 14,
                OP_LINE, slot_col(0, 2), 10, 19, 6, 15,
            ]);
        }
    }

    // 6. Crest / ears / dorsal fin / brass crown.
    match s.crest {
        1 => {
            // Pointed cat/fox ears on head.
            p.extend_from_slice(&[
                OP_PART, PART_EAR,
                OP_POLY3, slot_col(0, 2), 6, 9, 7, 4, 9, 8,
                OP_POLY3, slot_col(0, 2), 9, 8, 11, 4, 12, 9,
            ]);
        }
        2 => {
            // Dorsal fin on marine back.
            p.extend_from_slice(&[
                OP_PART, PART_FIN,
                OP_POLY3, slot_col(0, 1), 12, 12, 16, 6, 20, 12,
            ]);
        }
        3 => {
            // Brass crown accent on top of head!
            let cx = if s.head == 0 { 9u8 } else { 16u8 };
            let cy = if s.head == 0 { 7u8 } else { 6u8 };
            p.extend_from_slice(&[
                OP_PART, PART_CROWN,
                OP_RECT, slot_col(2, 2), cx - 3, cy, 7, 2,
                OP_DOT, COL_GOLD_SPARK, cx - 3, cy - 1,
                OP_DOT, COL_GOLD_SPARK, cx, cy - 1,
                OP_DOT, COL_GOLD_SPARK, cx + 3, cy - 1,
            ]);
        }
        _ => {}
    }

    // 7. Collar band detail (drawn on top of neck/body).
    if s.detail == 2 {
        p.extend_from_slice(&[
            OP_PART, PART_DETAIL,
            OP_LINE, slot_col(2, 2), 10, 15, 13, 18,
            OP_DOT, COL_GOLD_SPARK, 11, 17,
        ]);
    }

    p.push(OP_END);
    p
}

// ------------------------------------------------------------ Semantic Teacher-Row Verifier (#74)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SemanticExpectation {
    pub want_body: u8,         // 0=quadruped, 1=marine, 2=avian, 3=vessel
    pub want_tail: u8,         // 0=none, 1=curved_cat, 2=forked_fish, 3=short
    pub want_leg_strokes: u8,  // exact leg LINE count in PART_LEG (0, 2, 4)
    pub want_crest: u8,        // 0=any, 1=ears, 2=dorsal_fin, 3=crown
    pub want_wings: bool,
    pub want_primary_ramp: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SemanticCheck {
    pub raster_legal: bool,
    pub semantic_ok: bool,
    pub reason: String,
}

/// Inspect BOTH the parsed `.shp` typed geometry AND rendered 32x32 canvas to verify
/// semantic faithfulness (body morphology, tail fork vs curved line, exact leg count,
/// ears/dorsal fin/crown/wings). Explicitly catches legal-but-wrong teacher shapes!
pub(crate) fn verify_shape_semantics(prog: &[u8], exp: SemanticExpectation) -> SemanticCheck {
    let rep = validate_program(prog);
    let rast = rasterize_program(prog);
    if !rep.legal || !rast.legal {
        return SemanticCheck {
            raster_legal: false,
            semantic_ok: false,
            reason: rep.error.unwrap_or_else(|| "raster budget invalid".into()),
        };
    }

    let mut cur_part = 0xffu8;
    let mut leg_lines = 0u8;
    let mut has_fork_tail = false;
    let mut has_curved_tail = false;
    let mut has_short_tail = false;
    let mut has_ears = false;
    let mut has_dorsal_fin = false;
    let mut has_crown = false;
    let mut has_wings = false;
    let mut body_rx = 0u8;
    let mut body_ry = 0u8;
    let mut body_is_rect = false;

    let mut pc = 0usize;
    while pc < prog.len() {
        let op = prog[pc];
        pc += 1;
        match op {
            OP_END => break,
            OP_PAL => pc += 2,
            OP_PART => {
                cur_part = prog[pc];
                pc += 1;
            }
            OP_RECT => {
                if cur_part == PART_BODY {
                    body_is_rect = true;
                } else if cur_part == PART_CROWN {
                    has_crown = true;
                }
                pc += 5;
            }
            OP_ELLIPSE => {
                if cur_part == PART_BODY && body_rx == 0 {
                    body_rx = prog[pc + 3];
                    body_ry = prog[pc + 4];
                }
                pc += 5;
            }
            OP_POLY3 => {
                match cur_part {
                    PART_TAIL => has_fork_tail = true,
                    PART_EAR => has_ears = true,
                    PART_FIN => has_dorsal_fin = true,
                    PART_WING => has_wings = true,
                    _ => {}
                }
                pc += 7;
            }
            OP_LINE => {
                if cur_part == PART_LEG {
                    leg_lines += 1;
                } else if cur_part == PART_TAIL {
                    let y1 = prog[pc + 4];
                    if y1 <= 12 {
                        has_curved_tail = true;
                    } else {
                        has_short_tail = true;
                    }
                }
                pc += 5;
            }
            OP_DOT => pc += 3,
            OP_ERASE_RECT => pc += 4,
            _ => break,
        }
    }

    // Check rendered body + tail pixels are actually visible on canvas!
    let tail_px: usize = (8..26)
        .flat_map(|y| (22..31).map(move |x| rast.canvas[y * CANVAS_W + x]))
        .filter(|&c| c != 0)
        .count();

    let body_ok = match exp.want_body {
        0 => !body_is_rect && body_rx == 7 && body_ry == 4,
        1 => !body_is_rect && body_rx == 8 && body_ry == 5,
        2 => !body_is_rect && body_rx == 5 && body_ry == 6,
        _ => body_is_rect,
    };
    if !body_ok {
        return SemanticCheck {
            raster_legal: true,
            semantic_ok: false,
            reason: format!(
                "body mismatch (want {}, got rect={body_is_rect} rx={body_rx} ry={body_ry})",
                exp.want_body
            ),
        };
    }
    let tail_ok = match exp.want_tail {
        0 => !has_fork_tail && !has_curved_tail && !has_short_tail,
        1 => has_curved_tail && !has_fork_tail && tail_px >= 6,
        2 => has_fork_tail && !has_curved_tail && tail_px >= 12,
        3 => has_short_tail && !has_fork_tail && !has_curved_tail && tail_px >= 4,
        _ => true,
    };
    if !tail_ok {
        return SemanticCheck {
            raster_legal: true,
            semantic_ok: false,
            reason: format!(
                "tail mismatch (want {}, fork={has_fork_tail} curved={has_curved_tail} short={has_short_tail} tail_px={tail_px})",
                exp.want_tail
            ),
        };
    }
    if leg_lines != exp.want_leg_strokes {
        return SemanticCheck {
            raster_legal: true,
            semantic_ok: false,
            reason: format!("leg count mismatch (want {}, got {leg_lines})", exp.want_leg_strokes),
        };
    }
    let crest_ok = match exp.want_crest {
        1 => has_ears,
        2 => has_dorsal_fin,
        3 => has_crown,
        _ => true,
    };
    if !crest_ok {
        return SemanticCheck {
            raster_legal: true,
            semantic_ok: false,
            reason: format!("crest mismatch (want {})", exp.want_crest),
        };
    }
    if exp.want_wings && !has_wings {
        return SemanticCheck {
            raster_legal: true,
            semantic_ok: false,
            reason: "missing wings".into(),
        };
    }
    if let Some(wr) = exp.want_primary_ramp
        && rep.ramps[0] != wr
    {
        return SemanticCheck {
            raster_legal: true,
            semantic_ok: false,
            reason: format!("primary ramp mismatch (want {wr}, got {})", rep.ramps[0]),
        };
    }
    SemanticCheck {
        raster_legal: true,
        semantic_ok: true,
        reason: "ok".into(),
    }
}

// ------------------------------------------------------------ Open-Ended Role-Aware Feature Extractor

pub(crate) const BUCKETS: usize = 256;
pub(crate) const D_EMB: usize = 24;
pub(crate) const H_HID: usize = 36;
pub(crate) const N_HEADS: usize = 40;
pub(crate) const T3_G0: usize = D_EMB / 3; // 8 groups
pub(crate) const T3_G1: usize = H_HID / 3; // 12 groups

fn djb_init(tag: u8) -> u16 {
    djb_step(5381, tag)
}

fn djb_step(h: u16, b: u8) -> u16 {
    h.wrapping_shl(5).wrapping_add(h) ^ u16::from(b)
}

fn djb_feed(mut h: u16, s: &[u8]) -> u16 {
    for &b in s {
        h = djb_step(h, b);
    }
    h
}

fn djb_fold8(h: u16) -> usize {
    usize::from(((h ^ (h >> 8)) & 0xff) as u8)
}

/// Open-ended, role-aware caption feature bitset (256 bits = 32 bytes).
/// Accepts ANY ASCII text up to 64 bytes with ZERO closed subject catalog!
/// Mirrors `extract_shape_features` in `src/bench_shape.s` bit-for-bit.
pub(crate) fn extract_shape_features(caption: &str) -> [u8; 32] {
    let mut upper = Vec::with_capacity(64);
    for &b in caption.as_bytes().iter().take(64) {
        let u = if b.is_ascii_lowercase() { b - 32 } else { b };
        upper.push(u);
    }
    // Split on non-alphanumeric separators into up to 16 words.
    let mut words: Vec<&[u8]> = Vec::new();
    let mut i = 0usize;
    while i < upper.len() && words.len() < 16 {
        while i < upper.len() && !upper[i].is_ascii_alphanumeric() {
            i += 1;
        }
        let start = i;
        while i < upper.len() && upper[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i > start {
            words.push(&upper[start..i]);
        }
    }

    // Syntactic role split on first connector word (`WITH` or `HAS`).
    let split_idx = words
        .iter()
        .position(|w| *w == b"WITH" || *w == b"HAS")
        .unwrap_or(words.len());

    let mut bits = [0u8; 32];
    let mut set_bit = |b: usize| {
        bits[b >> 3] |= 1 << (b & 7);
    };
    // Always activate intercept bucket 0.
    set_bit(0);

    for (wi, w) in words.iter().enumerate() {
        let is_head = wi < split_idx;
        let role = if is_head {
            b'H'
        } else if wi == split_idx {
            b'C'
        } else {
            b'M'
        };
        let fold_role = |h: u16, head: bool| -> usize {
            let v = djb_fold8(h) & 0x7f;
            if head {
                if v == 0 { 1 } else { v } // 1..=127 exclusively for head-subject role
            } else {
                v | 0x80 // 128..=255 exclusively for modifier / bigram role
            }
        };
        if wi != split_idx {
            // Role-anchored whole word (non-colliding head 1..127 vs modifier 128..255).
            set_bit(fold_role(djb_feed(djb_init(role), w), is_head));
            // Role-anchored prefix 3-gram & suffix 3-gram for smooth open-ended morphology.
            if w.len() >= 3 {
                set_bit(fold_role(djb_feed(djb_init(role ^ 0x20), &w[..3]), is_head));
            }
            if w.len() >= 4 {
                set_bit(fold_role(
                    djb_feed(djb_init(role ^ 0x40), &w[w.len() - 3..]),
                    is_head,
                ));
            }
        }
        // Ordered intra-clause word bigrams only (never bridge across the syntactic connector
        // `WITH`/`HAS`, so `FISH_WITH` never leaks head defaults into the modifier subspace!).
        if wi > 0 && wi != split_idx && wi != split_idx + 1 {
            let mut hb = djb_feed(djb_init(b'B'), words[wi - 1]);
            hb = djb_step(hb, b'_');
            hb = djb_feed(hb, w);
            set_bit(fold_role(hb, is_head));
        }
    }
    bits
}

fn active_buckets(bits: &[u8; 32]) -> Vec<usize> {
    let mut out = Vec::new();
    for (bi, &byte) in bits.iter().enumerate() {
        if byte == 0 {
            continue;
        }
        for bit in 0..8 {
            if (byte >> bit) & 1 != 0 {
                out.push((bi << 3) | bit);
            }
        }
    }
    out
}

// ------------------------------------------------------------ T3Gray Helpers & Learned Shape Model

fn t3_pack_triplet(t0: i8, t1: i8, t2: i8) -> u8 {
    let d = |t: i8| match t {
        -1 => 0u8,
        0 => 1u8,
        _ => 2u8,
    };
    (d(t0) * 9 + d(t1) * 3 + d(t2)) * 2
}

fn t3_build_tables(x: &[i8]) -> Vec<[i16; 27]> {
    let ng = x.len() / 3;
    let mut tables = vec![[0i16; 27]; ng];
    for (g, tbl) in tables.iter_mut().enumerate() {
        let (x0, x1, x2) = (
            i16::from(x[3 * g]),
            i16::from(x[3 * g + 1]),
            i16::from(x[3 * g + 2]),
        );
        for d0 in 0..3 {
            let s0 = match d0 {
                0 => -x0,
                1 => 0,
                _ => x0,
            };
            for d1 in 0..3 {
                let s1 = match d1 {
                    0 => -x1,
                    1 => 0,
                    _ => x1,
                };
                for d2 in 0..3 {
                    let s2 = match d2 {
                        0 => -x2,
                        1 => 0,
                        _ => x2,
                    };
                    tbl[d0 * 9 + d1 * 3 + d2] = s0 + s1 + s2;
                }
            }
        }
    }
    tables
}

#[derive(Clone, Debug)]
pub(crate) struct ShapeWriterModel {
    pub emb: Vec<i8>,          // 256 * 24 = 6,144 B
    pub w1_t3: Vec<u8>,        // 36 * 8 = 288 B (pre-doubled T3Gray)
    pub b1: [i16; H_HID],      // 72 B
    pub whead_t3: Vec<u8>,     // 40 * 12 = 480 B (pre-doubled T3Gray)
    pub bhead: [i16; N_HEADS], // 80 B
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShapeInferTrace {
    pub slots: ShapeSlots,
    pub prog: Vec<u8>,
    pub rast: RasterResult,
    pub logits: [i16; N_HEADS],
}

fn argmax_range(logits: &[i16; N_HEADS], start: usize, len: usize) -> u8 {
    let mut best = 0usize;
    let mut best_v = logits[start];
    for k in 1..len {
        if logits[start + k] > best_v {
            best_v = logits[start + k];
            best = k;
        }
    }
    best as u8
}

impl ShapeWriterModel {
    /// Exact integer forward pass + `.shp` bytecode emission + rasterization + 4bpp tile pack.
    /// Zero retrieval seed! Mirrors `src/bench_shape.s` bit-for-bit.
    pub fn generate(&self, caption: &str) -> ShapeInferTrace {
        let bits = extract_shape_features(caption);
        let active = active_buckets(&bits);
        let mut x0 = [0i16; D_EMB];
        for &b in &active {
            let row = &self.emb[b * D_EMB..(b + 1) * D_EMB];
            for (acc, &w) in x0.iter_mut().zip(row) {
                *acc = acc.wrapping_add(i16::from(w));
            }
        }
        let mut q0 = [0i8; D_EMB];
        for (dst, &acc) in q0.iter_mut().zip(&x0) {
            *dst = (acc >> 1).clamp(-127, 127) as i8;
        }

        let tbl0 = t3_build_tables(&q0);
        let mut q1 = [0i8; H_HID];
        for (r, dst) in q1.iter_mut().enumerate() {
            let mut acc = i32::from(self.b1[r]);
            for (g, tbl) in tbl0.iter().enumerate() {
                let idx = usize::from(self.w1_t3[r * T3_G0 + g] >> 1);
                acc += i32::from(tbl[idx]);
            }
            *dst = if acc <= 0 {
                0
            } else {
                (acc >> 1).min(127) as i8
            };
        }

        let tbl1 = t3_build_tables(&q1);
        let mut logits = [0i16; N_HEADS];
        for (r, dst) in logits.iter_mut().enumerate() {
            let mut acc = i32::from(self.bhead[r]);
            for (g, tbl) in tbl1.iter().enumerate() {
                let idx = usize::from(self.whead_t3[r * T3_G1 + g] >> 1);
                acc += i32::from(tbl[idx]);
            }
            *dst = acc.clamp(-32767, 32767) as i16;
        }

        let slots = ShapeSlots {
            primary_ramp: argmax_range(&logits, 0, 8),
            secondary_ramp: argmax_range(&logits, 8, 8),
            body: argmax_range(&logits, 16, 4),
            head: argmax_range(&logits, 20, 4),
            crest: argmax_range(&logits, 24, 4),
            tail: argmax_range(&logits, 28, 4),
            legs: argmax_range(&logits, 32, 4),
            detail: argmax_range(&logits, 36, 4),
        };
        let prog = emit_program(slots);
        let rast = rasterize_program(&prog);
        ShapeInferTrace {
            slots,
            prog,
            rast,
            logits,
        }
    }

    /// Host integer reference run on the diagnostic witness captions, beside the
    /// nearest-training-program retrieval baseline over `rows`.
    fn witness_summary(&self, rows: &[TrainRow]) -> String {
        let witnesses = diagnostic_witnesses();
        let total = witnesses.len();
        let mut unseen = 0usize;
        let mut legal = 0usize;
        let mut sem_total = 0usize;
        let mut sem_pass = 0usize;
        let mut ret_pass = 0usize;
        for (cap, exp_opt) in witnesses {
            if rows.iter().all(|r| r.caption != cap) {
                unseen += 1;
            }
            let tr = self.generate(cap);
            if tr.rast.legal {
                legal += 1;
            }
            if let Some(exp) = exp_opt {
                sem_total += 1;
                if verify_shape_semantics(&tr.prog, exp).semantic_ok {
                    sem_pass += 1;
                }
                if verify_shape_semantics(&retrieve_nearest_train(rows, cap).prog, exp).semantic_ok {
                    ret_pass += 1;
                }
            }
        }
        format!(
            "host reference on {total} witness captions ({unseen}/{total} absent from the fitted rows): legal {legal}/{total}, semantic {sem_pass}/{sem_total}, nearest-training retrieval {ret_pass}/{sem_total}"
        )
    }

    pub fn validate_t4s_pkg(&self, dir: &Path) -> Result<String, String> {
        self.write_t4s_pkg(dir, &build_dev_training_rows())
    }

    /// Write and check the package. `rows` are the rows the weights were fitted to.
    fn write_t4s_pkg(&self, dir: &Path, rows: &[TrainRow]) -> Result<String, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let mut tensors = Vec::new();
        let mut layers = Vec::new();
        let mut add_t = |name: &str,
                         format: TensorFormat,
                         shape: Vec<usize>,
                         bytes: &[u8]|
         -> Result<(), String> {
            let rel = format!("{name}.bin");
            std::fs::write(dir.join(&rel), bytes).map_err(|e| format!("write {rel}: {e}"))?;
            tensors.push(TensorSpec {
                name: name.to_string(),
                rel_path: rel,
                format,
                shape,
                bytes: bytes.len(),
                sha256: sfc::sha256_hex(bytes),
            });
            Ok(())
        };

        let emb_u8: Vec<u8> = self.emb.iter().map(|&v| v as u8).collect();
        add_t("emb", TensorFormat::I8, vec![BUCKETS, D_EMB], &emb_u8)?;
        layers.push(LayerSpec {
            index: 0,
            op: LayerOp::Embed,
            rows: BUCKETS,
            cols: D_EMB,
            format: TensorFormat::I8,
            shift: 1,
            accum_bound: 64 * 127,
            tensor_name: "emb".into(),
            scale_tensor: None,
        });

        add_t("w1_t3", TensorFormat::T3Gray, vec![H_HID, D_EMB], &self.w1_t3)?;
        let s1: Vec<u8> = (0..H_HID).flat_map(|_| [1u8, 0, 1]).collect();
        add_t("s1", TensorFormat::RowScaleU16U8, vec![H_HID], &s1)?;
        layers.push(LayerSpec {
            index: 1,
            op: LayerOp::T3Proj,
            rows: H_HID,
            cols: D_EMB,
            format: TensorFormat::T3Gray,
            shift: 1,
            accum_bound: (D_EMB as u64) * 127,
            tensor_name: "w1_t3".into(),
            scale_tensor: Some("s1".into()),
        });

        add_t(
            "whead_t3",
            TensorFormat::T3Gray,
            vec![N_HEADS, H_HID],
            &self.whead_t3,
        )?;
        let sh: Vec<u8> = (0..N_HEADS).flat_map(|_| [1u8, 0, 0]).collect();
        add_t("shead", TensorFormat::RowScaleU16U8, vec![N_HEADS], &sh)?;
        layers.push(LayerSpec {
            index: 2,
            op: LayerOp::HeadT3,
            rows: N_HEADS,
            cols: H_HID,
            format: TensorFormat::T3Gray,
            shift: 0,
            accum_bound: (H_HID as u64) * 127,
            tensor_name: "whead_t3".into(),
            scale_tensor: Some("shead".into()),
        });

        let manifest = PackageManifest {
            family: ModelFamily::PicturePlanner,
            name: "shape-program-writer-t3-v1".into(),
            rounding: RoundingRule::FloorShift,
            act_frac_bits: 7,
            logit_frac_bits: 0,
            accum_bits: 16,
            symbol_set_name: "shp-bytecode-v1".into(),
            symbol_set_size: 256,
            symbol_set_sha256: sfc::sha256_hex(&shp_symbol_set_bytes()),
            emit_mode: EmitMode::RomPack,
            recipe: "role-hashed-t3-shape-writer-v1".into(),
            seed: 74,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "sgd".into(),
            schedule: "cosine".into(),
            updates: 42,
            parent_sha256: None,
            corpus_source: "owned-shp-dev-compositional".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: CorpusRole::Synthetic,
            corpus_split_rule: "heldout-role-swap-and-novel-combo".into(),
            corpus_sha256: sfc::sha256_hex(&training_corpus_bytes(rows)),
            teacher_spec: "owned-semantic-verified-shp-v1".into(),
            judge_rubric: "automaton-plus-semantic-parts-v1".into(),
            eval_dev_summary: self.witness_summary(rows),
            eval_sealed_sha256: None,
            sealed: vec![SealedBinding {
                path: "test/sealed/shape-concepts-v1.tsv".into(),
                sha256: "32b3b9e4d0b4bf6b6564a1757a9a234c346c752d2a1e06ec82d5b258a539f6d7".into(),
            }],
            corpus_docs: Vec::new(),
            layers,
            tensors,
        };
        let manifest_path = dir.join("manifest.t4s");
        std::fs::write(&manifest_path, manifest.render())
            .map_err(|e| format!("write manifest: {e}"))?;
        let verified = check_package(&manifest_path)?;
        Ok(verified.manifest_sha256)
    }

    pub fn pack_bank1(&self, captions: &[&str]) -> Result<Vec<u8>, String> {
        if captions.len() > 16 {
            return Err("shape-check supports at most 16 captions per ROM".into());
        }
        let mut bank = vec![0u8; 0x8000];
        bank[0..8].copy_from_slice(b"T4SSHAP1");
        bank[8..10].copy_from_slice(&(captions.len() as u16).to_le_bytes());
        // Layout inside Bank 1:
        // $8010..$9810: EMB[256][24] (6,144 B)
        // $9810..$9930: W1_T3[36][8] (288 B)
        // $9930..$9978: B1[36] (72 B)
        // $9980..$9B60: WHEAD_T3[40][12] (480 B)
        // $9B60..$9BB0: BHEAD[40] (80 B)
        // $9C00..$A000: CAPTIONS[16][64] (1,024 B, NUL-padded)
        for (dst, &src) in bank[0x0010..0x1810].iter_mut().zip(&self.emb) {
            *dst = src as u8;
        }
        bank[0x1810..0x1930].copy_from_slice(&self.w1_t3);
        for (i, &b) in self.b1.iter().enumerate() {
            bank[0x1930 + 2 * i..0x1930 + 2 * i + 2].copy_from_slice(&b.to_le_bytes());
        }
        bank[0x1980..0x1b60].copy_from_slice(&self.whead_t3);
        for (i, &b) in self.bhead.iter().enumerate() {
            bank[0x1b60 + 2 * i..0x1b60 + 2 * i + 2].copy_from_slice(&b.to_le_bytes());
        }
        for (i, cap) in captions.iter().enumerate() {
            let b = cap.as_bytes();
            let n = b.len().min(63);
            let off = 0x1c00 + i * 64;
            bank[off..off + n].copy_from_slice(&b[..n]);
        }
        Ok(bank)
    }
}

// ------------------------------------------------------------ Dev Training Corpus & Retrieval Baseline

#[derive(Clone)]
pub(crate) struct TrainRow {
    pub caption: String,
    pub slots: ShapeSlots,
    pub prog: Vec<u8>,
}

/// Canonical bytes of the rows the writer is fitted to, in fitting order: a u32
/// little-endian row count, then per row a u16 little-endian caption length, the caption,
/// the eight slot bytes, a u16 little-endian program length and the `.shp` program.
pub(crate) fn training_corpus_bytes(rows: &[TrainRow]) -> Vec<u8> {
    let mut out = (rows.len() as u32).to_le_bytes().to_vec();
    for row in rows {
        out.extend_from_slice(&(row.caption.len() as u16).to_le_bytes());
        out.extend_from_slice(row.caption.as_bytes());
        out.extend_from_slice(&row.slots.as_bytes());
        out.extend_from_slice(&(row.prog.len() as u16).to_le_bytes());
        out.extend_from_slice(&row.prog);
    }
    out
}

/// Build the strictly held-out-clean dev training dataset.
/// IMPORTANT: None of the held-out diagnostic witnesses (`CAT WITH FISH TAIL`,
/// `FISH WITH CAT TAIL`, `FELINE WITH FINNED TAIL`, `CAT WITH TWO LEGS`,
/// `CAT WITH CROWN`, `OWL WITH FISH TAIL`, `FOX WITH BIRD WINGS`,
/// `BRASS KETTLE WITH FOUR LEGS`) ever appear in this training corpus!
pub(crate) fn build_dev_training_rows() -> Vec<TrainRow> {
    let mut rows = Vec::new();
    let mut add = |cap: &str, slots: ShapeSlots| {
        let prog = emit_program(slots);
        assert!(validate_program(&prog).legal, "training row {cap} illegal");
        rows.push(TrainRow {
            caption: cap.to_string(),
            slots,
            prog,
        });
    };

    // Base archetype slots.
    let cat = ShapeSlots {
        primary_ramp: RAMP_FUR_WARM,
        secondary_ramp: RAMP_FUR_WARM,
        body: 0,
        head: 0,
        crest: 1,
        tail: 1,
        legs: 2,
        detail: 0,
    };
    let fish = ShapeSlots {
        primary_ramp: RAMP_SCALE_TEAL,
        secondary_ramp: RAMP_SCALE_TEAL,
        body: 1,
        head: 1,
        crest: 2,
        tail: 2,
        legs: 0,
        detail: 0,
    };
    let owl = ShapeSlots {
        primary_ramp: RAMP_WOOD_OAK,
        secondary_ramp: RAMP_CREAM_SAIL,
        body: 2,
        head: 2,
        crest: 0,
        tail: 0,
        legs: 1,
        detail: 1,
    };
    let fox = ShapeSlots {
        primary_ramp: RAMP_CLAY_RED,
        secondary_ramp: RAMP_CLAY_RED,
        body: 0,
        head: 0,
        crest: 1,
        tail: 1,
        legs: 2,
        detail: 0,
    };
    let kettle = ShapeSlots {
        primary_ramp: RAMP_STONE_SLATE,
        secondary_ramp: RAMP_STONE_SLATE,
        body: 3,
        head: 3,
        crest: 0,
        tail: 0,
        legs: 3,
        detail: 3,
    };
    let turtle = ShapeSlots {
        primary_ramp: RAMP_LEAF_PINE,
        secondary_ramp: RAMP_WOOD_OAK,
        body: 0,
        head: 0,
        crest: 0,
        tail: 3,
        legs: 2,
        detail: 0,
    };
    let shark = ShapeSlots {
        primary_ramp: RAMP_STONE_SLATE,
        secondary_ramp: RAMP_STONE_SLATE,
        body: 1,
        head: 1,
        crest: 2,
        tail: 2,
        legs: 0,
        detail: 0,
    };

    let urn = ShapeSlots {
        primary_ramp: RAMP_CLAY_RED,
        secondary_ramp: RAMP_CLAY_RED,
        body: 3,
        head: 3,
        crest: 0,
        tail: 0,
        legs: 3,
        detail: 3,
    };

    // Base concepts + synonyms (no held-out combinations!).
    for cap in ["CAT", "A CAT", "FELINE", "A FELINE", "KITTY", "A KITTY", "GINGER CAT"] {
        add(cap, cat);
    }
    for cap in ["FISH", "A FISH", "CARP", "A CARP", "TEAL FISH", "FINNED FISH"] {
        add(cap, fish);
    }
    for cap in ["SHARK", "A SHARK", "GREY SHARK", "SLATE SHARK"] {
        add(cap, shark);
    }
    for cap in ["OWL", "AN OWL", "BIRD", "A BIRD", "BROWN OWL"] {
        add(cap, owl);
    }
    for cap in ["FOX", "A FOX", "RED FOX", "RUST FOX"] {
        add(cap, fox);
    }
    for cap in ["KETTLE", "A KETTLE", "IRON KETTLE", "SLATE KETTLE", "TEAPOT"] {
        add(cap, kettle);
    }
    for cap in ["URN", "AN URN", "CLAY URN", "RED URN"] {
        add(cap, urn);
    }
    for cap in ["TURTLE", "A TURTLE", "GREEN TURTLE", "POND TURTLE"] {
        add(cap, turtle);
    }

    // Disjoint compositional training rows that teach role-binding (`X WITH Y`)
    // WITHOUT containing any of the held-out witness geometries!
    // Teach `M:FISH TAIL` / `M:FINNED TAIL` on TURTLE, FOX, KETTLE (and winged TURTLE/SHARK so
    // `M:FISH TAIL` never suppresses wings, while NEVER pairing `body=2` avian with `tail=2`!).
    for (cap, base) in [
        ("TURTLE WITH FISH TAIL", turtle),
        ("TURTLE HAS FISH TAIL", turtle),
        ("TURTLE WITH FINNED TAIL", turtle),
        ("FOX WITH FISH TAIL", fox),
        ("FOX HAS FISH TAIL", fox),
        ("FOX WITH FINNED TAIL", fox),
        ("KETTLE WITH FISH TAIL", kettle),
        ("KETTLE WITH FINNED TAIL", kettle),
    ] {
        let mut s = base;
        s.tail = 2;
        s.secondary_ramp = RAMP_SCALE_TEAL;
        add(cap, s);
    }
    for (cap, mut s) in [
        ("WINGED TURTLE WITH FISH TAIL", turtle),
        ("WINGED SHARK WITH FISH TAIL", shark),
    ] {
        s.tail = 2;
        s.detail = 1;
        s.secondary_ramp = RAMP_SCALE_TEAL;
        add(cap, s);
    }

    // Teach `M:CAT TAIL` on OWL, TURTLE, KETTLE, SHARK (NEVER on FISH!).
    for (cap, base) in [
        ("OWL WITH CAT TAIL", owl),
        ("OWL HAS CAT TAIL", owl),
        ("BIRD WITH CAT TAIL", owl),
        ("TURTLE WITH CAT TAIL", turtle),
        ("TURTLE HAS CAT TAIL", turtle),
        ("KETTLE WITH CAT TAIL", kettle),
        ("KETTLE HAS CAT TAIL", kettle),
        ("SHARK WITH CAT TAIL", shark),
        ("SHARK HAS CAT TAIL", shark),
    ] {
        let mut s = base;
        s.tail = 1;
        s.secondary_ramp = RAMP_FUR_WARM;
        add(cap, s);
    }

    // Teach `M:SHORT TAIL` / `M:NO TAIL` so head default tails are cleanly overridable across archetypes.
    for (cap, base) in [
        ("FOX WITH SHORT TAIL", fox),
        ("FOX HAS SHORT TAIL", fox),
        ("OWL WITH SHORT TAIL", owl),
        ("FISH WITH SHORT TAIL", fish),
        ("FISH HAS SHORT TAIL", fish),
        ("CARP WITH SHORT TAIL", fish),
    ] {
        let mut s = base;
        s.tail = 3;
        add(cap, s);
    }
    for (cap, base) in [
        ("FISH WITH NO TAIL", fish),
        ("FOX WITH NO TAIL", fox),
        ("TURTLE WITH NO TAIL", turtle),
    ] {
        let mut s = base;
        s.tail = 0;
        add(cap, s);
    }

    // Teach `M:TWO LEGS` and `M:FOUR LEGS` on FOX, OWL, TURTLE, FISH, KETTLE (NEVER `CAT WITH TWO LEGS` or `BRASS KETTLE WITH FOUR LEGS`!).
    for (cap, base) in [
        ("FOX WITH TWO LEGS", fox),
        ("FOX HAS TWO LEGS", fox),
        ("TURTLE WITH TWO LEGS", turtle),
        ("TURTLE HAS TWO LEGS", turtle),
        ("FISH WITH TWO LEGS", fish),
        ("FISH HAS TWO LEGS", fish),
        ("KETTLE WITH TWO LEGS", kettle),
        ("OWL WITH TWO LEGS", owl),
    ] {
        let mut s = base;
        s.legs = 1;
        add(cap, s);
    }
    // Teach `M:FOUR LEGS` across diverse leg defaults (0, 1, 3 -> 2) using URN for pedestal=3
    // while keeping `BRASS KETTLE WITH FOUR LEGS` strictly held out and novel!
    for (cap, base) in [
        ("OWL WITH FOUR LEGS", owl),
        ("OWL HAS FOUR LEGS", owl),
        ("BIRD WITH FOUR LEGS", owl),
        ("FISH WITH FOUR LEGS", fish),
        ("FISH HAS FOUR LEGS", fish),
        ("CARP WITH FOUR LEGS", fish),
        ("SHARK WITH FOUR LEGS", shark),
        ("FOX WITH FOUR LEGS", fox),
        ("URN WITH FOUR LEGS", urn),
        ("URN HAS FOUR LEGS", urn),
    ] {
        let mut s = base;
        s.legs = 2;
        add(cap, s);
    }

    // Teach `M:CROWN` on FISH, OWL, FOX, KETTLE, TURTLE (NEVER on CAT; held out for single-detail edit!).
    for (cap, base) in [
        ("FISH WITH CROWN", fish),
        ("OWL WITH CROWN", owl),
        ("OWL HAS CROWN", owl),
        ("FOX WITH CROWN", fox),
        ("FOX HAS CROWN", fox),
        ("KETTLE WITH CROWN", kettle),
        ("TURTLE WITH CROWN", turtle),
    ] {
        let mut s = base;
        s.crest = 3;
        add(cap, s);
    }

    // Teach `M:BIRD WINGS` / `M:WINGS` on FISH, TURTLE, SHARK, KETTLE (NEVER on FOX or CAT,
    // so `FOX WITH BIRD WINGS` has 100% novel geometry never seen in training!).
    for (cap, base) in [
        ("FISH WITH BIRD WINGS", fish),
        ("FISH WITH WINGS", fish),
        ("TURTLE WITH BIRD WINGS", turtle),
        ("TURTLE WITH WINGS", turtle),
        ("SHARK WITH BIRD WINGS", shark),
        ("SHARK WITH WINGS", shark),
        ("KETTLE WITH BIRD WINGS", kettle),
    ] {
        let mut s = base;
        s.detail = 1;
        s.secondary_ramp = RAMP_CREAM_SAIL;
        add(cap, s);
    }

    // Teach `M:COLLAR` on FOX, OWL, TURTLE (NOT on CAT!).
    for (cap, base) in [
        ("FOX WITH COLLAR", fox),
        ("OWL WITH COLLAR", owl),
        ("TURTLE WITH COLLAR", turtle),
    ] {
        let mut s = base;
        s.detail = 2;
        add(cap, s);
    }

    // Teach primary material overrides (`BRASS`, `RED`, `GREEN`, `TEAL`, `SLATE`, `CREAM`)
    // on non-held-out archetypes (NOT `BRASS KETTLE WITH FOUR LEGS`!).
    for (cap, mut s, ramp) in [
        ("BRASS OWL", owl, RAMP_BRASS_GOLD),
        ("BRASS FISH", fish, RAMP_BRASS_GOLD),
        ("BRASS KETTLE", kettle, RAMP_BRASS_GOLD),
        ("RED CAT", cat, RAMP_CLAY_RED),
        ("GREEN CAT", cat, RAMP_LEAF_PINE),
        ("TEAL OWL", owl, RAMP_SCALE_TEAL),
        ("SLATE FOX", fox, RAMP_STONE_SLATE),
        ("CREAM CAT", cat, RAMP_CREAM_SAIL),
    ] {
        s.primary_ramp = ramp;
        add(cap, s);
    }

    rows
}

/// Nearest-training-program retrieval baseline (Jaccard overlap over extracted feature bits).
pub(crate) fn retrieve_nearest_train<'a>(rows: &'a [TrainRow], caption: &str) -> &'a TrainRow {
    let q = extract_shape_features(caption);
    let mut best = &rows[0];
    let mut best_score = -1i32;
    for r in rows {
        let rb = extract_shape_features(&r.caption);
        let mut inter = 0i32;
        let mut uni = 0i32;
        for (&a, &b) in q.iter().zip(&rb) {
            inter += (a & b).count_ones() as i32;
            uni += (a | b).count_ones() as i32;
        }
        let sc = inter * 1000 / uni.max(1);
        if sc > best_score {
            best_score = sc;
            best = r;
        }
    }
    best
}

/// `exp` from IEEE add, mul, and a power-of-two scale.
///
/// Host `f32::exp` follows libm, and glibc, the Windows CRT, and Apple libm do
/// not agree in the last bits. Those bits move the ternary thresholds over a
/// long run, so the same captions were learning different shapes. This
/// series is the same instruction sequence on every host.
fn stable_exp(x: f32) -> f32 {
    if x <= -80.0 {
        return 0.0;
    }
    if x >= 80.0 {
        return f32::MAX;
    }
    // Exact f32 values of 1/ln(2) and ln(2). Literals longer than f32 trip clippy.
    const INV_LN2: f32 = f32::from_bits(0x3fb8_aa3b);
    const LN2: f32 = f32::from_bits(0x3f31_7218);
    let n = (x * INV_LN2).round_ties_even();
    let t = (x * INV_LN2 - n) * LN2;
    let t2 = t * t;
    let t4 = t2 * t2;
    let series = 1.0
        + t
        + t2 * 0.5
        + t2 * t * (1.0 / 6.0)
        + t4 * (1.0 / 24.0)
        + t4 * t * (1.0 / 120.0)
        + t4 * t2 * (1.0 / 720.0)
        + t4 * t2 * t * (1.0 / 5040.0)
        + t4 * t4 * (1.0 / 40320.0);
    let shift = (n as i32).saturating_add(127);
    if !(1..255).contains(&shift) {
        return if n > 0.0 { f32::MAX } else { 0.0 };
    }
    series * f32::from_bits((shift as u32) << 23)
}

/// Deterministic QAT/SGD host trainer producing the compact multiply-free `T3Gray`
/// 65816 shape-program writer (`6,784 B` ROM weights).
pub(crate) fn train_shape_writer(rows: &[TrainRow]) -> ShapeWriterModel {
    let mut seed = 0x517c_c1b7_2722_0a95u64;
    let mut next_f = || -> f32 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (((seed & 0xffff) as f32) / 32768.0) - 1.0
    };

    let mut emb_f = vec![0.0f32; BUCKETS * D_EMB];
    let mut w1_f = vec![0.0f32; H_HID * D_EMB];
    let mut wh_f = vec![0.0f32; N_HEADS * H_HID];
    let mut bh_f = [0.0f32; N_HEADS];

    for b in 0..BUCKETS {
        for c in 0..D_EMB {
            // Disentangled role subspaces inside the shared 24-dim embedding:
            // head buckets (0..127, including intercept 0) populate dims 0..12;
            // modifier buckets (128..255) populate dims 12..24 (zero when no modifier!).
            let allow = (b < 128 && c < 12) || (b >= 128 && c >= 12);
            emb_f[b * D_EMB + c] = if allow { next_f() * 0.25 } else { 0.0 };
        }
    }
    let mut b1_f = [0.0f32; H_HID];
    for b in b1_f.iter_mut().take(12) {
        *b = 0.25;
    }
    for r in 0..H_HID {
        for c in 0..D_EMB {
            // 12 head hidden units (0..12) + 24 modifier override units (12..36):
            // modifier stream has 2x ternary capacity so any modifier cleanly overrides head defaults!
            let allow = (r < 12 && c < 12) || (r >= 12 && c >= 12);
            w1_f[r * D_EMB + c] = if allow { next_f() * 0.45 } else { 0.0 };
        }
    }
    let wh_allow = |r: usize, c: usize| -> bool {
        // Head stream (c < 12) predicts all 8 slots; modifier stream (c >= 12) overrides
        // appendage/modifier slots (secondary_ramp, crown=27, tail, legs, detail) without
        // erasing the head subject's own body/head/ears/fin/primary_ramp!
        if c < 12 {
            true
        } else {
            !((0..8).contains(&r) || (16..27).contains(&r))
        }
    };
    for r in 0..N_HEADS {
        for c in 0..H_HID {
            // Zero-init modifier stream (c >= 12) so after head warmup, modifiers receive
            // gradient ONLY on slots they actually override (ControlNet/residual zero-init!).
            wh_f[r * H_HID + c] = if c < 12 { next_f() * 0.35 } else { 0.0 };
        }
    }

    let prepared: Vec<(Vec<usize>, [usize; 8], bool)> = rows
        .iter()
        .map(|r| {
            let act = active_buckets(&extract_shape_features(&r.caption));
            let has_mod = act.iter().any(|&b| b >= 128);
            let s = r.slots;
            let targets = [
                usize::from(s.primary_ramp),
                8 + usize::from(s.secondary_ramp),
                16 + usize::from(s.body),
                20 + usize::from(s.head),
                24 + usize::from(s.crest),
                28 + usize::from(s.tail),
                32 + usize::from(s.legs),
                36 + usize::from(s.detail),
            ];
            (act, targets, has_mod)
        })
        .collect();

    let groups: [(usize, usize); 8] = [
        (0, 8),
        (8, 8),
        (16, 4),
        (20, 4),
        (24, 4),
        (28, 4),
        (32, 4),
        (36, 4),
    ];

    // Phase 1: continuous training with STE-friendly ternary regularization.
    // Phase 2: straight-through quantized ternary fine-tuning on W1 and WHEAD so quantized
    // T3Gray weights match float predictions cleanly!
    let mut w1_q = vec![0i8; H_HID * D_EMB];
    let mut wh_q = vec![0i8; N_HEADS * H_HID];

    // Quantize each row's head and modifier streams independently so high-frequency head
    // weights never threshold-zero lower-frequency modifier override weights.
    let quant_rows_split = |src: &[f32], dst: &mut [i8], rows_n: usize, cols_n: usize, split_c: usize| {
        for r in 0..rows_n {
            for (c0, c1) in [(0, split_c), (split_c, cols_n)] {
                let sl = &src[r * cols_n + c0..r * cols_n + c1];
                let max_a = sl.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
                let thr = 0.28 * max_a;
                for (d, &v) in dst[r * cols_n + c0..r * cols_n + c1].iter_mut().zip(sl) {
                    *d = if v > thr {
                        1
                    } else if v < -thr {
                        -1
                    } else {
                        0
                    };
                }
            }
        }
    };

    // Two-stage QAT training:
    // Stage 1 (ep 0..90): train head stream (0..12) alone on unmodified base rows through full
    //   ternary QAT (ep >= 40) so base defaults converge to exact quantized logits.
    // Stage 2 (ep 90..300): freeze quantized head stream (0..12) and train zero-initialized
    //   modifier residual stream (12..36) on all rows (QAT ep >= 150) so modifiers learn pure
    //   overrides with zero spurious drift onto unchanged slots!
    let total_epochs = 300usize;
    let mut order: Vec<usize> = (0..prepared.len()).collect();
    for ep in 0..total_epochs {
        for i in (1..order.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let j = (seed as usize) % (i + 1);
            order.swap(i, j);
        }
        let stage2 = ep >= 90;
        let head_qat = ep >= 40;
        let mod_qat = ep >= 150;
        let lr = if !stage2 {
            if ep < 40 { 0.14 } else { 0.05 }
        } else if ep < 150 {
            0.12
        } else if ep < 215 {
            0.055
        } else {
            0.025
        };
        if head_qat {
            quant_rows_split(&w1_f, &mut w1_q, H_HID, D_EMB, 12);
            quant_rows_split(&wh_f, &mut wh_q, N_HEADS, H_HID, 12);
        }

        for &idx in &order {
            let (act, targets, has_mod) = &prepared[idx];
            if !stage2 && *has_mod {
                continue;
            }
            let mut x0 = [0.0f32; D_EMB];
            for &b in act {
                let row = &emb_f[b * D_EMB..(b + 1) * D_EMB];
                for (a, &w) in x0.iter_mut().zip(row) {
                    *a += w;
                }
            }
            for a in &mut x0 {
                *a = (*a * 0.5).clamp(-1.0, 1.0);
            }

            let mut h_pre = [0.0f32; H_HID];
            let mut h_act = [0.0f32; H_HID];
            for r in 0..H_HID {
                if !stage2 && r >= 12 {
                    continue;
                }
                let use_q = if r < 12 { head_qat } else { mod_qat };
                let mut s = b1_f[r];
                if use_q {
                    for (c, &xv) in x0.iter().enumerate() {
                        s += f32::from(w1_q[r * D_EMB + c]) * xv;
                    }
                } else {
                    for (c, &xv) in x0.iter().enumerate() {
                        s += w1_f[r * D_EMB + c] * xv;
                    }
                }
                s *= 0.5;
                h_pre[r] = s;
                h_act[r] = s.clamp(0.0, 1.0);
            }

            let mut logits = [0.0f32; N_HEADS];
            for r in 0..N_HEADS {
                let mut s = bh_f[r];
                for (c, &hv) in h_act.iter().enumerate() {
                    if !stage2 && c >= 12 {
                        continue;
                    }
                    let use_q = if c < 12 { head_qat } else { mod_qat };
                    let w = if use_q {
                        f32::from(wh_q[r * H_HID + c])
                    } else {
                        wh_f[r * H_HID + c]
                    };
                    s += w * hv;
                }
                logits[r] = s;
            }

            let temp = if (stage2 && mod_qat) || (!stage2 && head_qat) {
                0.85
            } else {
                1.0
            };
            let mut d_logits = [0.0f32; N_HEADS];
            for (gi, &(st, len)) in groups.iter().enumerate() {
                let tgt = targets[gi];
                let max_l = logits[st..st + len]
                    .iter()
                    .fold(f32::NEG_INFINITY, |m, &v| m.max(v));
                let mut sum = 0.0f32;
                let mut exps = [0.0f32; 8];
                for k in 0..len {
                    let e = stable_exp((logits[st + k] - max_l) * temp);
                    exps[k] = e;
                    sum += e;
                }
                for k in 0..len {
                    let p = exps[k] / sum;
                    d_logits[st + k] = (p - if st + k == tgt { 1.0 } else { 0.0 }) * temp;
                }
            }

            let mut d_h = [0.0f32; H_HID];
            for r in 0..N_HEADS {
                let dl = d_logits[r];
                if !stage2 {
                    bh_f[r] = (bh_f[r] - lr * dl).clamp(-4.0, 4.0);
                }
                for c in 0..H_HID {
                    if !wh_allow(r, c) {
                        continue;
                    }
                    if (!stage2 && c >= 12) || (stage2 && c < 12) {
                        continue;
                    }
                    let use_q = if c < 12 { head_qat } else { mod_qat };
                    let w_eff = if use_q {
                        f32::from(wh_q[r * H_HID + c])
                    } else {
                        wh_f[r * H_HID + c]
                    };
                    d_h[c] += dl * w_eff;
                    let l1 = if c >= 12 { 5e-4 * wh_f[r * H_HID + c].signum() } else { 0.0 };
                    wh_f[r * H_HID + c] =
                        (wh_f[r * H_HID + c] - lr * (dl * h_act[c] + 1e-4 * wh_f[r * H_HID + c] + l1))
                            .clamp(-1.5, 1.5);
                }
            }

            let mut d_x0 = [0.0f32; D_EMB];
            for r in 0..H_HID {
                if (!stage2 && r >= 12) || (stage2 && r < 12) {
                    continue;
                }
                let g_act = if h_pre[r] > 0.0 && h_pre[r] < 1.0 {
                    0.5
                } else {
                    0.05
                };
                let dh = d_h[r] * g_act;
                if r < 12 {
                    b1_f[r] = (b1_f[r] - lr * dh).clamp(-2.0, 2.0);
                }
                let use_q = if r < 12 { head_qat } else { mod_qat };
                for c in 0..D_EMB {
                    let allow = (r < 12 && c < 12) || (r >= 12 && c >= 12);
                    if !allow {
                        continue;
                    }
                    let w_eff = if use_q {
                        f32::from(w1_q[r * D_EMB + c])
                    } else {
                        w1_f[r * D_EMB + c]
                    };
                    d_x0[c] += dh * w_eff;
                    w1_f[r * D_EMB + c] =
                        (w1_f[r * D_EMB + c] - lr * (dh * x0[c] + 1e-4 * w1_f[r * D_EMB + c]))
                            .clamp(-1.5, 1.5);
                }
            }

            for &b in act {
                if (!stage2 && b >= 128) || (stage2 && b < 128) {
                    continue;
                }
                let row = &mut emb_f[b * D_EMB..(b + 1) * D_EMB];
                let emb_lr = if b >= 128 { lr * 1.4 } else { lr * 0.7 };
                for (c, (w, &dx)) in row.iter_mut().zip(&d_x0).enumerate() {
                    let allow = (b < 128 && c < 12) || (b >= 128 && c >= 12);
                    if allow {
                        *w = (*w - emb_lr * (dx + 1e-4 * *w)).clamp(-1.0, 1.0);
                    }
                }
            }
        }
    }

    quant_rows_split(&w1_f, &mut w1_q, H_HID, D_EMB, 12);
    quant_rows_split(&wh_f, &mut wh_q, N_HEADS, H_HID, 12);

    let emb: Vec<i8> = emb_f
        .iter()
        .map(|&v| (v * 127.0).round().clamp(-127.0, 127.0) as i8)
        .collect();
    let mut w1_t3 = Vec::with_capacity(H_HID * T3_G0);
    for r in 0..H_HID {
        for g in 0..T3_G0 {
            let base = r * D_EMB + 3 * g;
            w1_t3.push(t3_pack_triplet(w1_q[base], w1_q[base + 1], w1_q[base + 2]));
        }
    }
    let mut b1 = [0i16; H_HID];
    for (dst, &v) in b1.iter_mut().zip(&b1_f) {
        *dst = (v * 127.0).round().clamp(-1024.0, 1024.0) as i16;
    }
    let mut whead_t3 = Vec::with_capacity(N_HEADS * T3_G1);
    for r in 0..N_HEADS {
        for g in 0..T3_G1 {
            let base = r * H_HID + 3 * g;
            whead_t3.push(t3_pack_triplet(wh_q[base], wh_q[base + 1], wh_q[base + 2]));
        }
    }
    let mut bhead = [0i16; N_HEADS];
    for (dst, &v) in bhead.iter_mut().zip(&bh_f) {
        *dst = (v * 127.0).round().clamp(-1024.0, 1024.0) as i16;
    }

    ShapeWriterModel {
        emb,
        w1_t3,
        b1,
        whead_t3,
        bhead,
    }
}

/// Verify that planted legal-but-wrong teacher shapes (body/tail reversed + wrong leg count)
/// pass raster/automaton legality and FAIL semantic acceptance, while matched correct rows
/// pass BOTH (#74 required check).
pub(crate) fn verify_planted_teacher_filter() -> Result<(), String> {
    let want_cat_fish = SemanticExpectation {
        want_body: 0,
        want_tail: 2,
        want_leg_strokes: 4,
        want_crest: 1,
        want_wings: false,
        want_primary_ramp: Some(RAMP_FUR_WARM),
    };
    let good_cat_fish = emit_program(ShapeSlots {
        primary_ramp: RAMP_FUR_WARM,
        secondary_ramp: RAMP_SCALE_TEAL,
        body: 0,
        head: 0,
        crest: 1,
        tail: 2,
        legs: 2,
        detail: 0,
    });
    // Planted reversed body/tail teacher row (legal .shp, renders cleanly, wrong meaning!).
    let bad_reversed = emit_program(ShapeSlots {
        primary_ramp: RAMP_SCALE_TEAL,
        secondary_ramp: RAMP_FUR_WARM,
        body: 1,
        head: 1,
        crest: 2,
        tail: 1,
        legs: 0,
        detail: 0,
    });
    // Planted wrong-leg-count teacher row (legal .shp, 2 legs instead of 4!).
    let bad_two_legs = emit_program(ShapeSlots {
        primary_ramp: RAMP_FUR_WARM,
        secondary_ramp: RAMP_SCALE_TEAL,
        body: 0,
        head: 0,
        crest: 1,
        tail: 2,
        legs: 1,
        detail: 0,
    });

    let c_good = verify_shape_semantics(&good_cat_fish, want_cat_fish);
    if !c_good.raster_legal || !c_good.semantic_ok {
        return Err(format!("matched correct teacher row failed: {}", c_good.reason));
    }
    let c_rev = verify_shape_semantics(&bad_reversed, want_cat_fish);
    if !c_rev.raster_legal || c_rev.semantic_ok {
        return Err("planted reversed teacher row must pass raster legality and fail semantics".into());
    }
    let c_legs = verify_shape_semantics(&bad_two_legs, want_cat_fish);
    if !c_legs.raster_legal || c_legs.semantic_ok {
        return Err("planted wrong-leg-count teacher row must pass raster legality and fail semantics".into());
    }
    Ok(())
}

// ------------------------------------------------------------ Native 65816 Dual-Core Verification (`shape-check`)

const DATA_MARKER: &[u8] = b"T4SSHAP1";
const W_DONE: usize = 0x0200;
const W_FRAMES: usize = 0x0202;
const W_LEGAL: usize = 0x0204;
const W_PROG_LEN: usize = 0x0205;
const W_NONEMPTY: usize = 0x0206;
const W_OPAQUE: usize = 0x0208;
const W_SLOTS: usize = 0x0210; // 8 bytes
const W_PROG: usize = 0x0500; // up to 128 bytes
const W_CANVAS: usize = 0x1000; // 1024 bytes (32x32)
const W_TILES: usize = 0x1400; // 512 bytes (16 SNES 4bpp tiles)

fn build_shape_rom(repo: &Path, model: &ShapeWriterModel, caption: &str) -> Result<Vec<u8>, String> {
    let bank1 = model.pack_bank1(&[caption])?;
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_shape.s",
        &[],
        DATA_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let data_at = rom
        .windows(DATA_MARKER.len())
        .position(|w| w == DATA_MARKER)
        .ok_or("missing T4SSHAP1 patch slot")?;
    rom[data_at..data_at + bank1.len()].copy_from_slice(&bank1);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

fn run_caption_on_core(
    core: &Path,
    repo: &Path,
    model: &ShapeWriterModel,
    caption: &str,
) -> Result<(ShapeInferTrace, u16, String), String> {
    let rom = build_shape_rom(repo, model, caption)?;
    let rom_sha = sfc::sha256_hex(&rom);
    let want = model.generate(caption);
    let run = emu::drive(core, &rom, Some((W_DONE, 1)), 240, false, None)?;
    let wram = run.wram_prefix(0x2000)?;
    if wram[W_DONE] != 1 {
        return Err(format!("{caption:?}: shape cartridge did not finish within 240 frames"));
    }
    if wram[W_LEGAL] != u8::from(want.rast.legal) {
        return Err(format!(
            "{caption:?}: legality mismatch cart={} ref={}",
            wram[W_LEGAL], want.rast.legal
        ));
    }
    if &wram[W_SLOTS..W_SLOTS + 8] != want.slots.as_bytes().as_slice() {
        return Err(format!(
            "{caption:?}: slots mismatch cart={:?} ref={:?}",
            &wram[W_SLOTS..W_SLOTS + 8],
            want.slots.as_bytes()
        ));
    }
    let plen = usize::from(wram[W_PROG_LEN]);
    if plen != want.prog.len() || &wram[W_PROG..W_PROG + plen] != want.prog.as_slice() {
        return Err(format!(
            "{caption:?}: .shp bytecode mismatch (cart len {plen}, ref len {})",
            want.prog.len()
        ));
    }
    if &wram[W_CANVAS..W_CANVAS + CANVAS_W * CANVAS_H] != want.rast.canvas.as_slice() {
        let first = (0..CANVAS_W * CANVAS_H)
            .find(|&i| wram[W_CANVAS + i] != want.rast.canvas[i])
            .unwrap();
        return Err(format!(
            "{caption:?}: 32x32 canvas mismatch at ({},{}): cart={} ref={}",
            first % CANVAS_W,
            first / CANVAS_W,
            wram[W_CANVAS + first],
            want.rast.canvas[first]
        ));
    }
    if &wram[W_TILES..W_TILES + MAX_TILES * 32] != want.rast.tiles_4bpp.as_slice() {
        return Err(format!("{caption:?}: 512-byte 4bpp SNES VRAM tiles mismatch"));
    }
    let nonempty = wram[W_NONEMPTY];
    let opaque = u16::from_le_bytes([wram[W_OPAQUE], wram[W_OPAQUE + 1]]);
    if nonempty != want.rast.nonempty_tiles || opaque != want.rast.opaque_pixels {
        return Err(format!(
            "{caption:?}: tile/opaque count mismatch cart=({nonempty},{opaque}) ref=({},{})",
            want.rast.nonempty_tiles, want.rast.opaque_pixels
        ));
    }
    let frames = u16::from_le_bytes([wram[W_FRAMES], wram[W_FRAMES + 1]]);
    Ok((want, frames, rom_sha))
}

/// The #74 diagnostic witness captions with their semantic expectations. Eight are
/// never in the training rows, `CAT` is the edit-pair base and `ZORB QUUX` is a
/// nonsense control with no expectation.
fn diagnostic_witnesses() -> [(&'static str, Option<SemanticExpectation>); 10] {
    [
        // Role-binding swap pair (NEVER in training!):
        (
            "CAT WITH FISH TAIL",
            Some(SemanticExpectation {
                want_body: 0,
                want_tail: 2,
                want_leg_strokes: 4,
                want_crest: 1,
                want_wings: false,
                want_primary_ramp: Some(RAMP_FUR_WARM),
            }),
        ),
        (
            "FISH WITH CAT TAIL",
            Some(SemanticExpectation {
                want_body: 1,
                want_tail: 1,
                want_leg_strokes: 0,
                want_crest: 2,
                want_wings: false,
                want_primary_ramp: Some(RAMP_SCALE_TEAL),
            }),
        ),
        // Meaning-preserving paraphrase:
        (
            "FELINE WITH FINNED TAIL",
            Some(SemanticExpectation {
                want_body: 0,
                want_tail: 2,
                want_leg_strokes: 4,
                want_crest: 1,
                want_wings: false,
                want_primary_ramp: Some(RAMP_FUR_WARM),
            }),
        ),
        // Part-count distinction pair:
        (
            "CAT WITH TWO LEGS",
            Some(SemanticExpectation {
                want_body: 0,
                want_tail: 1,
                want_leg_strokes: 2,
                want_crest: 1,
                want_wings: false,
                want_primary_ramp: Some(RAMP_FUR_WARM),
            }),
        ),
        // Single-detail edit preservation pair (`CAT` vs `CAT WITH CROWN`):
        (
            "CAT",
            Some(SemanticExpectation {
                want_body: 0,
                want_tail: 1,
                want_leg_strokes: 4,
                want_crest: 1,
                want_wings: false,
                want_primary_ramp: Some(RAMP_FUR_WARM),
            }),
        ),
        (
            "CAT WITH CROWN",
            Some(SemanticExpectation {
                want_body: 0,
                want_tail: 1,
                want_leg_strokes: 4,
                want_crest: 3,
                want_wings: false,
                want_primary_ramp: Some(RAMP_FUR_WARM),
            }),
        ),
        // Novel cross-family compositions NEVER in training:
        (
            "OWL WITH FISH TAIL",
            Some(SemanticExpectation {
                want_body: 2,
                want_tail: 2,
                want_leg_strokes: 2,
                want_crest: 0,
                want_wings: true,
                want_primary_ramp: Some(RAMP_WOOD_OAK),
            }),
        ),
        (
            "FOX WITH BIRD WINGS",
            Some(SemanticExpectation {
                want_body: 0,
                want_tail: 1,
                want_leg_strokes: 4,
                want_crest: 1,
                want_wings: true,
                want_primary_ramp: Some(RAMP_CLAY_RED),
            }),
        ),
        (
            "BRASS KETTLE WITH FOUR LEGS",
            Some(SemanticExpectation {
                want_body: 3,
                want_tail: 0,
                want_leg_strokes: 4,
                want_crest: 0,
                want_wings: false,
                want_primary_ramp: Some(RAMP_BRASS_GOLD),
            }),
        ),
        // Open-ended nonsense control (must emit valid legal geometry without crashing):
        ("ZORB QUUX", None),
    ]
}

/// `shape-check --core <libretro.so>`: full #74 shape-program writer & dual-core 65816 verifier.
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("shape-check requires --core <libretro.so>")?;

    // 1. Verify fail-closed semantic teacher filter rejects planted legal-but-wrong rows.
    verify_planted_teacher_filter()?;

    // 2. Train owned compositional T3Gray shape writer & validate t4s-pkg-v1 manifest.
    let train_rows = build_dev_training_rows();
    let model = train_shape_writer(&train_rows);
    let scratch = Scratch::new("shape-pkg")?;
    let pkg_sha = model.validate_t4s_pkg(&scratch.path().join("pkg"))?;

    // 3. Run every #74 held-out diagnostic witness natively on 65816 (ZERO retrieval seed!).
    let witnesses = diagnostic_witnesses();

    let mut traces = Vec::with_capacity(witnesses.len());
    let mut max_frames = 0u16;
    let mut sem_pass = 0usize;
    let mut sem_total = 0usize;
    let mut ret_sem_pass = 0usize;
    let mut novel_count = 0usize;

    for (cap, exp_opt) in witnesses {
        let (tr, frames, _) = run_caption_on_core(&core, repo, &model, cap)?;
        max_frames = max_frames.max(frames);
        if !tr.rast.legal {
            return Err(format!("{cap:?}: generated shape failed automaton/raster legality"));
        }
        if let Some(exp) = exp_opt {
            sem_total += 1;
            let chk = verify_shape_semantics(&tr.prog, exp);
            if !chk.semantic_ok {
                return Err(format!("{cap:?}: learned shape failed semantic check: {}", chk.reason));
            }
            sem_pass += 1;

            // Compare against nearest-training-program retrieval baseline on the same caption!
            let ret = retrieve_nearest_train(&train_rows, cap);
            if verify_shape_semantics(&ret.prog, exp).semantic_ok {
                ret_sem_pass += 1;
            }
            // Count genuinely novel geometry (not equal to ANY complete training shape!).
            if train_rows.iter().all(|r| r.prog != tr.prog) {
                novel_count += 1;
            }
        }
        traces.push(tr);
    }

    // 4. Verify role-binding swap produces distinct bytecode AND distinct rendered 4bpp tiles!
    let cat_fish = &traces[0];
    let fish_cat = &traces[1];
    if cat_fish.prog == fish_cat.prog || cat_fish.rast.tiles_4bpp == fish_cat.rast.tiles_4bpp {
        return Err("CAT WITH FISH TAIL and FISH WITH CAT TAIL collapsed to identical geometry/tiles".into());
    }
    let tile_diffs = cat_fish
        .rast
        .tiles_4bpp
        .iter()
        .zip(&fish_cat.rast.tiles_4bpp)
        .filter(|(a, b)| a != b)
        .count();
    if tile_diffs < 80 {
        return Err(format!("role-swap 4bpp tile difference too small ({tile_diffs} B)"));
    }

    // 5. Verify fixed-seed single-detail edit (`CAT` vs `CAT WITH CROWN`) preserves body/head/tail/legs!
    let base_cat = &traces[4];
    let crown_cat = &traces[5];
    if base_cat.slots.body != crown_cat.slots.body
        || base_cat.slots.head != crown_cat.slots.head
        || base_cat.slots.tail != crown_cat.slots.tail
        || base_cat.slots.legs != crown_cat.slots.legs
        || base_cat.slots.crest == crown_cat.slots.crest
    {
        return Err("single-detail edit CAT -> CAT WITH CROWN did not preserve base geometry".into());
    }

    // 6. Verify exact same-input repeat determinism on the emulator!
    let (repeat_tr, _, _) = run_caption_on_core(&core, repo, &model, "CAT WITH FISH TAIL")?;
    if repeat_tr.prog != cat_fish.prog || repeat_tr.rast.tiles_4bpp != cat_fish.rast.tiles_4bpp {
        return Err("same-input repeat differed on emulator".into());
    }

    Ok(format!(
        "shape-check PASS (T0 exact, 256 KiB LoROM, pkg={}): legal 10/10, semantic {sem_pass}/{sem_total} (retrieval {ret_sem_pass}/{sem_total}), novel geometry {novel_count}/{sem_total}, role-swap 4bpp diff {tile_diffs}/512 B, single-detail edit preserved, repeat exact, planted teacher filter 2/2 rejected, max {max_frames} frames",
        &pkg_sha[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_exp_is_one_at_zero_and_orders_the_softmax_range() {
        assert_eq!(stable_exp(0.0), 1.0);
        assert!((stable_exp(1.0) - 2.7182817).abs() < 1.0e-5);
        assert!(stable_exp(-20.0) < stable_exp(-1.0));
        assert!(stable_exp(-1.0) < stable_exp(0.0));
        assert_eq!(stable_exp(-80.0), 0.0);
    }

    #[test]
    fn automaton_rejects_malformed_programs_and_teacher_filter_catches_planted_errors() {
        // Empty, missing END, out-of-range palette, out-of-bounds rect, unknown opcode.
        assert!(!validate_program(&[]).legal);
        assert!(!validate_program(&[OP_DOT, 1, 5, 5]).legal);
        assert!(!validate_program(&[OP_PAL, 3, 0, OP_DOT, 1, 5, 5, OP_END]).legal);
        assert!(!validate_program(&[OP_PAL, 0, 9, OP_DOT, 1, 5, 5, OP_END]).legal);
        assert!(!validate_program(&[OP_RECT, 2, 28, 28, 8, 8, OP_END]).legal);
        assert!(!validate_program(&[0x7f, OP_END]).legal);
        assert!(!validate_program(&[OP_PAL, 0, 1, OP_END]).legal); // zero primitives

        verify_planted_teacher_filter().unwrap();
    }

    #[test]
    fn learned_shape_writer_solves_role_swap_paraphrase_count_edit_and_novel_combos_without_retrieval() {
        let train_rows = build_dev_training_rows();
        let model = train_shape_writer(&train_rows);
        let scratch = Scratch::new("shape-unit-pkg").unwrap();
        let sha = model.validate_t4s_pkg(&scratch.path().join("pkg")).unwrap();
        assert_eq!(sha.len(), 64);

        println!("shape digests: pkg {sha} summary {}", model.witness_summary(&train_rows));
        // The digests cover the bytecode grammar and the fitted rows, not label strings.
        let symbols = sfc::sha256_hex(&shp_symbol_set_bytes());
        assert_ne!(symbols, sfc::sha256_hex(b"shp-bytecode-v1"));
        let corpus = sfc::sha256_hex(&training_corpus_bytes(&train_rows));
        assert_ne!(corpus, sfc::sha256_hex(b"owned-shp-dev-train-v1"));
        assert_eq!(corpus, sfc::sha256_hex(&training_corpus_bytes(&build_dev_training_rows())));

        // The opcode table is the grammar the automaton accepts: every training program
        // walks to its END with the table's operand counts, every part tag it uses is
        // named, and the first byte past the table is rejected.
        for (i, &(_, op, _)) in SHP_OPCODES.iter().enumerate() {
            assert_eq!(usize::from(op), i);
        }
        for (i, &(_, tag)) in SHP_PARTS.iter().enumerate() {
            assert_eq!(usize::from(tag), i);
        }
        for (i, &(_, ramp)) in SHP_RAMPS.iter().enumerate() {
            assert_eq!(usize::from(ramp), i);
        }
        assert!(!validate_program(&[SHP_OPCODES.len() as u8, OP_END]).legal);
        for row in &train_rows {
            let mut pc = 0usize;
            loop {
                let op = row.prog[pc];
                let (_, _, operands) = SHP_OPCODES[usize::from(op)];
                if op == OP_PART {
                    assert!(usize::from(row.prog[pc + 1]) < SHP_PARTS.len(), "{}", row.caption);
                }
                pc += 1 + usize::from(operands);
                if op == OP_END {
                    break;
                }
            }
            assert_eq!(pc, row.prog.len(), "{}", row.caption);
        }
        // One changed operand count, part name or ramp color moves the symbol digest.
        let mut ops = SHP_OPCODES;
        ops[3].2 = 4;
        let mut parts = SHP_PARTS;
        parts[0].0 = "TORSO";
        let mut ramps = MATERIAL_RAMPS;
        ramps[0][0] ^= 1;
        for changed in [
            symbol_set_bytes_of(&ops, &SHP_PARTS, &MATERIAL_RAMPS),
            symbol_set_bytes_of(&SHP_OPCODES, &parts, &MATERIAL_RAMPS),
            symbol_set_bytes_of(&SHP_OPCODES, &SHP_PARTS, &ramps),
        ] {
            assert_ne!(sfc::sha256_hex(&changed), symbols);
        }
        // One changed caption, slot or program byte, or a reordering, moves the corpus
        // digest, and the package manifest digest follows it.
        let mut word = train_rows.clone();
        word[0].caption.push('S');
        let mut slot = train_rows.clone();
        slot[0].slots.detail ^= 1;
        let mut prog = train_rows.clone();
        prog[0].prog[1] ^= 1;
        let mut order = train_rows.clone();
        order.swap(0, 1);
        for (i, changed) in [&word, &slot, &prog, &order].into_iter().enumerate() {
            assert_ne!(sfc::sha256_hex(&training_corpus_bytes(changed)), corpus);
            let other = model
                .write_t4s_pkg(&scratch.path().join(format!("pkg-changed-{i}")), changed)
                .unwrap();
            assert_ne!(other, sha);
        }
        // The manifest summary is measured on the host reference, not a literal.
        let summary = model.witness_summary(&train_rows);
        assert!(
            summary.starts_with("host reference on 10 witness captions (9/10 absent from the fitted rows): legal 10/10, semantic 9/9, "),
            "{summary}"
        );

        // Verify ZERO held-out witness captions exist in the training corpus!
        let held = [
            "CAT WITH FISH TAIL",
            "FISH WITH CAT TAIL",
            "FELINE WITH FINNED TAIL",
            "CAT WITH TWO LEGS",
            "CAT WITH CROWN",
            "OWL WITH FISH TAIL",
            "FOX WITH BIRD WINGS",
            "BRASS KETTLE WITH FOUR LEGS",
        ];
        for h in held {
            assert!(
                train_rows.iter().all(|r| r.caption != h),
                "held-out caption {h} leaked into training!"
            );
        }

        let cf = model.generate("CAT WITH FISH TAIL");
        let fc = model.generate("FISH WITH CAT TAIL");
        assert!(cf.rast.legal && fc.rast.legal);
        assert_ne!(cf.prog, fc.prog);
        assert_ne!(cf.rast.tiles_4bpp, fc.rast.tiles_4bpp);
        assert!(
            verify_shape_semantics(
                &cf.prog,
                SemanticExpectation {
                    want_body: 0,
                    want_tail: 2,
                    want_leg_strokes: 4,
                    want_crest: 1,
                    want_wings: false,
                    want_primary_ramp: Some(RAMP_FUR_WARM),
                }
            )
            .semantic_ok,
            "CAT WITH FISH TAIL slots={:?}",
            cf.slots
        );
        assert!(
            verify_shape_semantics(
                &fc.prog,
                SemanticExpectation {
                    want_body: 1,
                    want_tail: 1,
                    want_leg_strokes: 0,
                    want_crest: 2,
                    want_wings: false,
                    want_primary_ramp: Some(RAMP_SCALE_TEAL),
                }
            )
            .semantic_ok,
            "FISH WITH CAT TAIL slots={:?}",
            fc.slots
        );

        // Paraphrase preserves structure!
        let para = model.generate("FELINE WITH FINNED TAIL");
        assert!(
            verify_shape_semantics(
                &para.prog,
                SemanticExpectation {
                    want_body: 0,
                    want_tail: 2,
                    want_leg_strokes: 4,
                    want_crest: 1,
                    want_wings: false,
                    want_primary_ramp: Some(RAMP_FUR_WARM),
                }
            )
            .semantic_ok,
            "FELINE WITH FINNED TAIL slots={:?}",
            para.slots
        );

        // Part-count witness!
        let two_leg = model.generate("CAT WITH TWO LEGS");
        assert_eq!(two_leg.slots.legs, 1, "CAT WITH TWO LEGS slots={:?}", two_leg.slots);

        // Single-detail edit preservation (`CAT` vs `CAT WITH CROWN`)!
        let base_cat = model.generate("CAT");
        let crown_cat = model.generate("CAT WITH CROWN");
        assert_eq!(base_cat.slots.body, crown_cat.slots.body);
        assert_eq!(base_cat.slots.head, crown_cat.slots.head);
        assert_eq!(base_cat.slots.tail, crown_cat.slots.tail);
        assert_eq!(base_cat.slots.legs, crown_cat.slots.legs);
        assert_eq!(crown_cat.slots.crest, 3);

        // Novel cross-family compositions beat nearest-training retrieval!
        for (cap, exp) in [
            (
                "OWL WITH FISH TAIL",
                SemanticExpectation {
                    want_body: 2,
                    want_tail: 2,
                    want_leg_strokes: 2,
                    want_crest: 0,
                    want_wings: true,
                    want_primary_ramp: Some(RAMP_WOOD_OAK),
                },
            ),
            (
                "FOX WITH BIRD WINGS",
                SemanticExpectation {
                    want_body: 0,
                    want_tail: 1,
                    want_leg_strokes: 4,
                    want_crest: 1,
                    want_wings: true,
                    want_primary_ramp: Some(RAMP_CLAY_RED),
                },
            ),
            (
                "BRASS KETTLE WITH FOUR LEGS",
                SemanticExpectation {
                    want_body: 3,
                    want_tail: 0,
                    want_leg_strokes: 4,
                    want_crest: 0,
                    want_wings: false,
                    want_primary_ramp: Some(RAMP_BRASS_GOLD),
                },
            ),
        ] {
            let tr = model.generate(cap);
            let chk = verify_shape_semantics(&tr.prog, exp);
            assert!(chk.semantic_ok, "{cap}: {} (slots={:?})", chk.reason, tr.slots);
            // Verify retrieval fails on these novel compositions!
            let ret = retrieve_nearest_train(&train_rows, cap);
            assert!(
                !verify_shape_semantics(&ret.prog, exp).semantic_ok,
                "{cap}: retrieval unexpectedly solved held-out combo"
            );
            assert!(train_rows.iter().all(|r| r.prog != tr.prog), "{cap}: copied training shape!");
        }

        // Open-ended nonsense control still passes legality without crashing!
        let nons = model.generate("ZORB QUUX");
        assert!(nons.rast.legal);
    }
}
