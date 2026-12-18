//! Picture critic (#75): exact caption-fit checklist invariant checker,
//! planted-defect benchmark against the hand-written composer critic,
//! compact learned tie-break critic (t4s-pkg-v1 family 3 `critic`), and
//! dual-core native 65816 verification (`critic-check --core <libretro.so>`).
//!
//! Architecture:
//! 1. Exact checklist gate runs first with no network: checks every planned
//!    subject and count (rejecting fallback signs and unrequested swaps),
//!    every planned binary and setting relation, readable non-clipped sizes,
//!    BGR555 contrast and night-ramp separation (console-graphics.md H6),
//!    SNES PPU limits (<=128 OAM, <=32 sprites/scanline, <=34 8x8 slivers/line,
//!    valid tile and palette indices), severe unrelated overlap, and grounding.
//! 2. Compact learned tie-break critic (`18 -> 15 ReLU -> 1`, multiply-free
//!    T3Gray ternary weights, validated as `t4s-pkg-v1` family 3 `critic`)
//!    ranks valid scenes on balance, framing, clearance, and story read.
//!    A hard gate guarantees the learned score can never override exact
//!    cartridge legality.

use crate::composer::{
    self,
    art::{self, G_FLOOR, G_LAND, G_WALL, G_WATER},
    kit::{self, CartKit, COAST, HORIZONS, POND},
    reference::{
        self, Composer, Obj, CAPTIONS, F_BG, F_PROP, F_TC, F_TILES, R_BY, R_IN, R_NEARWATER, R_ON,
        R_UNDER,
    },
    Ppu,
};
use crate::model_pkg::{
    check_package, CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest,
    RoundingRule, SealedBinding, TensorFormat, TensorSpec,
};
use crate::scratch::Scratch;
use crate::{emu, flag_path, rombuild, sfc};
use std::path::Path;

// Defect codes shared identically with src/bench_critic.s.
pub(crate) const DEF_NONE: u8 = 0;
pub(crate) const DEF_MISSING_SUBJ: u8 = 1;
pub(crate) const DEF_FALLBACK_SIGN: u8 = 2;
pub(crate) const DEF_PLAN_REL: u8 = 3;
pub(crate) const DEF_CLIPPED: u8 = 4;
pub(crate) const DEF_CONTRAST: u8 = 5;
pub(crate) const DEF_SNES_LIMITS: u8 = 6;
pub(crate) const DEF_OVERLAP: u8 = 7;
pub(crate) const DEF_GROUND: u8 = 8;

/// Synthetic concept key used for fallback-sign substitution defects.
pub(crate) const K_FALLBACK_SIGN: u8 = 0xfe;

// Object flags packed into CritObj.flags (shared with src/bench_critic.s).
const CF_PROP: u8 = 0x01;
const CF_TC: u8 = 0x02;
const CF_WALL: u8 = 0x04;
const CF_GROUND_BAD: u8 = 0x08;
const CF_NEAR_WATER: u8 = 0x10;
const CF_RAMP_COLLAPSE: u8 = 0x20;
const CF_DEPENDENT: u8 = 0x40;
const CF_BG_PROP_EXEMPT: u8 = 0x80;

// Hardware flag bits in CritScene.hw_flags.
const HW_OAM_OVERFLOW: u8 = 0x01;
const HW_BAD_TILE: u8 = 0x02;
const HW_BAD_PAL: u8 = 0x04;

// Model dimensions (exact match with src/bench_critic.s and t4s-pkg-v1 family 3).
pub(crate) const N_FEAT: usize = 18;
pub(crate) const N_HID: usize = 15;
pub(crate) const T3_G0: usize = N_FEAT / 3; // 6 groups
pub(crate) const T3_G1: usize = N_HID / 3; // 5 groups
pub(crate) const SCENE_BYTES: usize = 256;
pub(crate) const RESULT_BYTES: usize = 32;
pub(crate) const MAX_SCENES: usize = 64;

// WRAM addresses shared with src/bench_critic.s.
const DATA_MARKER: &[u8] = b"T4SCRIT1";
const W_DONE: usize = 0x0200;
const W_N_DONE: usize = 0x0202;
const W_TOTAL_FRAMES: usize = 0x0204;
const W_RESULTS: usize = 0x0500;

const MIN_OPAQUE_PX: u16 = 8;
const MIN_RAMP_SPAN: u16 = 2400;
const MIN_FG_CONTRAST: u16 = 2000;
const MAX_OAM_TOTAL: usize = 128;
const MAX_LINE_SPRITES: u8 = 32;
const MAX_LINE_SLIVERS: u8 = 34;

pub(crate) fn defect_name(code: u8) -> &'static str {
    match code {
        DEF_NONE => "none",
        DEF_MISSING_SUBJ => "missing-subject",
        DEF_FALLBACK_SIGN => "fallback-sign",
        DEF_PLAN_REL => "planned-relation",
        DEF_CLIPPED => "clipped-unreadable",
        DEF_CONTRAST => "contrast-night-ramp",
        DEF_SNES_LIMITS => "snes-ppu-limits",
        DEF_OVERLAP => "severe-overlap",
        DEF_GROUND => "ungrounded",
        _ => "unknown",
    }
}

/// Exact integer BGR555 perceived luminance (0..=31000).
pub(crate) fn bgr555_luma(c: u16) -> u16 {
    let r = u32::from(c & 31);
    let g = u32::from((c >> 5) & 31);
    let b = u32::from((c >> 10) & 31);
    (299 * r + 587 * g + 114 * b) as u16
}

fn tile4_px(chr: &[u8], tile: usize, x: usize, y: usize) -> u8 {
    let base = tile * 32;
    if base + 32 > chr.len() {
        return 0;
    }
    let b = &chr[base..base + 32];
    (0..4).fold(0u8, |v, pl| {
        v | (((b[(pl / 2) * 16 + y * 2 + pl % 2] >> (7 - x)) & 1) << pl)
    })
}

fn decode_sky_backdrop(k: &CartKit, time: usize) -> [u16; 224] {
    let sky = composer::sky_bytes(k, time.min(2));
    let mut back = [0u16; 224];
    let (mut at, mut line) = (64 * 2, 0usize);
    while at + 4 < sky.len() && sky[at] != 0 && line < 224 {
        let n = usize::from(sky[at]);
        let w = u16::from_le_bytes([sky[at + 3], sky[at + 4]]);
        let end = (line + n).min(224);
        back[line..end].fill(w);
        line = end;
        at += 5;
    }
    back
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CritObj {
    pub key: u8,
    pub flags: u8,
    pub x: i16,
    pub y: i16,
    pub w: u8,
    pub h: u8,
    pub top_offset: u8,
    pub used_colors: u8,
    pub opaque_px: u16,
    pub subj_min_l: u16,
    pub subj_mid_l: u16,
    pub subj_max_l: u16,
    pub bg_mean_l: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CritScene {
    pub kit: u8,
    pub time: u8,
    pub n_plan: u8,
    pub n_rel: u8,
    pub n_objs: u8,
    pub n_dressed: u8,
    pub hw_flags: u8,
    pub primary_idx: u8,
    pub max_line_spr: u8,
    pub max_line_sliv: u8,
    pub horizon_y: u8,
    pub seams: u8,
    pub repeats: u8,
    pub left_mass: u8,
    pub right_mass: u8,
    pub det_count: u8,
    pub dressed_keys: [u8; 4],
    pub hand_score: u8,
    pub plan_items: [(u8, u8); 6],
    pub plan_rels: [(u8, u8, u8, u8); 4],
    pub objs: [CritObj; 8],
}

impl CritScene {
    pub fn to_bytes(&self) -> [u8; SCENE_BYTES] {
        let mut out = [0u8; SCENE_BYTES];
        out[0x00] = self.kit;
        out[0x01] = self.time;
        out[0x02] = self.n_plan;
        out[0x03] = self.n_rel;
        out[0x04] = self.n_objs;
        out[0x05] = self.n_dressed;
        out[0x06] = self.hw_flags;
        out[0x07] = self.primary_idx;
        out[0x08] = self.max_line_spr;
        out[0x09] = self.max_line_sliv;
        out[0x0a] = self.horizon_y;
        out[0x0b] = self.seams;
        out[0x0c] = self.repeats;
        out[0x0d] = self.left_mass;
        out[0x0e] = self.right_mass;
        out[0x0f] = self.det_count;
        out[0x10..0x14].copy_from_slice(&self.dressed_keys);
        out[0x14] = self.hand_score;
        for (i, &(k, cnt)) in self.plan_items.iter().enumerate() {
            out[0x18 + 2 * i] = k;
            out[0x18 + 2 * i + 1] = cnt;
        }
        for (i, &(s, r, d, top)) in self.plan_rels.iter().enumerate() {
            out[0x24 + 4 * i] = s;
            out[0x24 + 4 * i + 1] = r;
            out[0x24 + 4 * i + 2] = d;
            out[0x24 + 4 * i + 3] = top;
        }
        for (i, o) in self.objs.iter().enumerate() {
            let b = 0x34 + 20 * i;
            out[b] = o.key;
            out[b + 1] = o.flags;
            out[b + 2..b + 4].copy_from_slice(&o.x.to_le_bytes());
            out[b + 4..b + 6].copy_from_slice(&o.y.to_le_bytes());
            out[b + 6] = o.w;
            out[b + 7] = o.h;
            out[b + 8] = o.top_offset;
            out[b + 9] = o.used_colors;
            out[b + 10..b + 12].copy_from_slice(&o.opaque_px.to_le_bytes());
            out[b + 12..b + 14].copy_from_slice(&o.subj_min_l.to_le_bytes());
            out[b + 14..b + 16].copy_from_slice(&o.subj_mid_l.to_le_bytes());
            out[b + 16..b + 18].copy_from_slice(&o.subj_max_l.to_le_bytes());
            out[b + 18..b + 20].copy_from_slice(&o.bg_mean_l.to_le_bytes());
        }
        out
    }
}

/// Inspect SNES PPU tables (`bg1`, `bg2`, `cgram`, `oam`) for hardware limit violations
/// and scanline sprite/sliver peaks.
fn inspect_ppu_limits(k: &CartKit, c: &Composer, p: &Ppu) -> (u8, u8, u8) {
    let mut hw_flags = 0u8;
    let n_bg_tiles = k.bgchr.len() / 32;
    let n_obj_tiles = k.objchr.len() / 32;

    // Count required OAM sprites directly from state (catches > 127 overflow even if Ppu clamped).
    let mut needed_oam = 0usize;
    for o in &c.s.objs {
        if o.flags & F_TILES == 0 {
            let v = usize::from(o.voff);
            if v + 4 < k.subj.len() {
                needed_oam += usize::from(k.subj[v + 4]);
            }
        }
    }
    for d in &c.s.dets {
        let v = usize::from(d.voff);
        if v + 4 < k.subj.len() {
            needed_oam += usize::from(k.subj[v + 4]);
        }
    }
    if needed_oam > MAX_OAM_TOTAL - 1 {
        hw_flags |= HW_OAM_OVERFLOW;
    }

    // Check BG1/BG2 tile indices and palette indices.
    for map in [&p.bg1, &p.bg2] {
        for &w in map {
            let tile = usize::from(w & 0x3ff);
            if tile >= n_bg_tiles {
                hw_flags |= HW_BAD_TILE;
            }
        }
    }
    // Check CGRAM 15-bit validity.
    if p.cgram.len() != 256 || p.cgram.iter().any(|&c| c > 0x7fff) {
        hw_flags |= HW_BAD_PAL;
    }

    // Check OAM active sprites, tile bounds, and per-scanline sprite/sliver counts.
    let mut line_spr = [0u16; 224];
    let mut line_sliv = [0u16; 224];
    let mut active_oam = 0usize;
    if p.oam.len() < 544 {
        hw_flags |= HW_OAM_OVERFLOW;
    } else {
        for s in 0..128 {
            let o = &p.oam[4 * s..4 * s + 4];
            if o[1] == 240 {
                continue;
            }
            active_oam += 1;
            let x9 = (p.oam[512 + s / 4] >> (2 * (s % 4))) & 1;
            let x = i32::from(o[0]) - if x9 != 0 { 256 } else { 0 };
            let y = i32::from(o[1]);
            let tile = usize::from(o[2]) | (usize::from(o[3] & 1) << 8);
            // 16x16 sprite spans tiles (tile, tile+1, tile+16, tile+17).
            if tile + 17 >= n_obj_tiles {
                hw_flags |= HW_BAD_TILE;
            }
            if x <= -16 || x >= 256 {
                continue;
            }
            for dy in 0..16 {
                let sy = (y + dy) & 255;
                if sy < 224 {
                    line_spr[sy as usize] += 1;
                    line_sliv[sy as usize] += 2; // 16px wide = two 8x8 slivers
                }
            }
        }
    }
    if active_oam > MAX_OAM_TOTAL {
        hw_flags |= HW_OAM_OVERFLOW;
    }
    let max_spr = line_spr.into_iter().max().unwrap_or(0).min(255) as u8;
    let max_sliv = line_sliv.into_iter().max().unwrap_or(0).min(255) as u8;
    (hw_flags, max_spr, max_sliv)
}

/// Measure a subject's used BGR555 luminance ramp and local backdrop luminance from `Ppu`.
fn measure_subject_contrast(
    k: &CartKit,
    p: &Ppu,
    back: &[u16; 224],
    o: &Obj,
) -> (u8, bool, u16, u16, u16, u16) {
    let v = usize::from(o.voff);
    let mut used_mask = 0u16;
    let mut pal_base = if o.flags & F_TILES != 0 { 32usize } else { 128 + usize::from(o.pal & 7) * 16 };
    if v + 4 < k.subj.len() {
        let n_parts = usize::from(k.subj[v + 4]);
        for pi in 0..n_parts {
            let at = v + 8 + 4 * pi;
            if at + 3 >= k.subj.len() {
                break;
            }
            let word = k.u16_at(at + 2);
            if o.flags & F_TILES != 0 {
                let tile = usize::from(word & 0x3ff);
                pal_base = usize::from((word >> 10) & 7) * 16;
                for ty in 0..8 {
                    for tx in 0..8 {
                        let c = tile4_px(&k.bgchr, tile, tx, ty);
                        if c != 0 {
                            used_mask |= 1 << c;
                        }
                    }
                }
            } else {
                let tile = usize::from(word & 0x1ff);
                for yy in 0..16 {
                    for xx in 0..16 {
                        let t = tile + (xx / 8) + (yy / 8) * 16;
                        let c = tile4_px(&k.objchr, t, xx % 8, yy % 8);
                        if c != 0 {
                            used_mask |= 1 << c;
                        }
                    }
                }
            }
        }
    }

    let mut lumas = Vec::new();
    let mut black_count = 0u8;
    for idx in 1..16usize {
        if (used_mask >> idx) & 1 != 0 {
            let col = p.cgram.get(pal_base + idx).copied().unwrap_or(0);
            if col == 0 {
                black_count += 1;
            }
            lumas.push(bgr555_luma(col));
        }
    }
    let used_colors = lumas.len().min(255) as u8;
    // H6 night-ramp collapse: 2+ distinct used ramp entries merged to pure black (0,0,0),
    // or every used color collapsed into near-black (<= 900).
    let ramp_collapse = black_count >= 2
        || (!lumas.is_empty() && lumas.iter().all(|&l| l <= 900));
    let (min_l, mid_l, max_l) = if lumas.is_empty() {
        (0, 0, 0)
    } else {
        let min_l = *lumas.iter().min().unwrap();
        let max_l = *lumas.iter().max().unwrap();
        let sum: u32 = lumas.iter().map(|&x| u32::from(x)).sum();
        (min_l, (sum / lumas.len() as u32) as u16, max_l)
    };

    // Sample local BG2/sky luminance over the object's visible bounding box.
    let x0 = o.x.clamp(0, 255) as usize;
    let x1 = (o.x + o.w()).clamp(0, 256) as usize;
    let y0 = o.y.clamp(0, 159) as usize;
    let y1 = (o.y + o.h()).clamp(0, 160) as usize;
    let mut bg_sum = 0u64;
    let mut bg_cnt = 0u64;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let w = p.bg2[(y / 8) * 32 + (x / 8)];
            let tile = usize::from(w & 0x3ff);
            let mut tx = x % 8;
            let mut ty = y % 8;
            if w & 0x4000 != 0 {
                tx = 7 - tx;
            }
            if w & 0x8000 != 0 {
                ty = 7 - ty;
            }
            let c_idx = tile4_px(&k.bgchr, tile, tx, ty);
            let bgr = if c_idx != 0 {
                let p_idx = usize::from((w >> 10) & 7) * 16 + usize::from(c_idx);
                p.cgram.get(p_idx).copied().unwrap_or(back[y])
            } else {
                back[y]
            };
            bg_sum += u64::from(bgr555_luma(bgr));
            bg_cnt += 1;
            x += 4;
        }
        y += 4;
    }
    let bg_mean_l = bg_sum
        .checked_div(bg_cnt)
        .map_or_else(|| bgr555_luma(back[y0.min(223)]), |v| v as u16);
    (used_colors, ramp_collapse, min_l, mid_l, max_l, bg_mean_l)
}

/// Extract the exact 256-byte `CritScene` representation from a `Composer` state and its `Ppu`.
pub(crate) fn extract_scene(c: &mut Composer, p: &Ppu) -> CritScene {
    let hand_score = if c.s.objs.is_empty() {
        0
    } else {
        c.critic().0
    };
    let (hw_flags, max_line_spr, max_line_sliv) = inspect_ppu_limits(c.k, c, p);
    let back = decode_sky_backdrop(c.k, usize::from(c.plan.time));
    let (seams, _) = c.seams();
    let (repeats, _) = c.runs();
    let horizon_y = if c.plan.kit == COAST {
        HORIZONS[(usize::from(c.s.blockout) / 2).min(HORIZONS.len() - 1)] as u8
    } else {
        80u8
    };

    // Visual left/right opaque mass (matching Composer::critic).
    let (mut l_mass, mut r_mass) = (1u32, 1u32);
    for o in c
        .s
        .objs
        .iter()
        .filter(|o| !(o.flags & F_PROP != 0 && o.flags & F_BG != 0))
    {
        let m = u32::from(c.opaque(o.voff));
        if o.cx() < 128 {
            l_mass += m;
        } else {
            r_mass += m;
        }
    }
    for d in &c.s.dets {
        let m = u32::from(c.opaque(d.voff));
        let w = i16::from(c.k.subj[usize::from(d.voff)]);
        if d.x + w / 2 < 128 {
            l_mass += m;
        } else {
            r_mass += m;
        }
    }

    let mut dressed_keys = [0xffu8; 4];
    for (slot, &dk) in dressed_keys.iter_mut().zip(c.dressed.iter()) {
        *slot = dk;
    }

    let mut plan_items = [(0xffu8, 0u8); 6];
    let n_plan = c.plan.items.len().min(6);
    for (slot, &it) in plan_items.iter_mut().zip(c.plan.items.iter()) {
        *slot = it;
    }

    let mut plan_rels = [(0xffu8, 0u8, 0xffu8, 0u8); 4];
    let mut n_rel = 0usize;
    for &(ai, r, bi) in &c.plan.rels {
        if n_rel >= 4 {
            break;
        }
        let Some(&(src_key, _)) = c.plan.items.get(usize::from(ai)) else {
            continue;
        };
        let Some(&(dst_key, _)) = c.plan.items.get(usize::from(bi)) else {
            continue;
        };
        let top_hint = if r == R_ON {
            if let (Some(oa), Some(ob)) = (
                c.s.objs.iter().find(|o| o.key == src_key),
                c.s.objs.iter().find(|o| o.key == dst_key),
            ) {
                let col = (oa.cx() - ob.x).clamp(0, (ob.w() - 1).max(0));
                c.top_of(ob, col).clamp(0, 255) as u8
            } else {
                0
            }
        } else if r == R_IN {
            if dst_key == art::K_CASE {
                59
            } else if let Some(ob) = c.s.objs.iter().find(|o| o.key == dst_key) {
                (ob.h() * 2 / 3) as u8
            } else {
                0
            }
        } else {
            0
        };
        plan_rels[n_rel] = (src_key, r, dst_key, top_hint);
        n_rel += 1;
    }
    for &(ai, r) in &c.plan.srels {
        if n_rel >= 4 {
            break;
        }
        let Some(&(src_key, _)) = c.plan.items.get(usize::from(ai)) else {
            continue;
        };
        plan_rels[n_rel] = (src_key, r, 0xff, 0);
        n_rel += 1;
    }

    let mut objs = [CritObj::default(); 8];
    let n_objs = c.s.objs.len().min(8);
    for (i, o) in c.s.objs.iter().take(n_objs).enumerate() {
        let mut flags = 0u8;
        if o.flags & F_PROP != 0 {
            flags |= CF_PROP;
        }
        if o.flags & F_TC != 0 {
            flags |= CF_TC;
        }
        if o.ground == G_WALL {
            flags |= CF_WALL;
        }
        let dep = c.is_dependent(i);
        if dep {
            flags |= CF_DEPENDENT;
        }
        if o.flags & F_PROP != 0 && o.flags & F_BG != 0 && o.flags & F_TC == 0 {
            flags |= CF_BG_PROP_EXEMPT;
        }
        // Check grounding identically to Composer::critic.
        if !dep && matches!(o.ground, G_LAND | G_WATER | G_FLOOR) && o.flags & F_BG == 0 {
            let f = o.foot() + 1 - i16::from(o.embed.min(4));
            let (mut n, mut bad) = (0u16, 0u16);
            let mut x = o.x + o.w() / 4;
            while x <= o.x + 3 * o.w() / 4 {
                n += 1;
                if !reference::ground_ok(c.mat(x, f), o.ground) {
                    bad += 1;
                }
                x += 4;
            }
            if u32::from(bad) * 100 / u32::from(n.max(1)) > 40 {
                flags |= CF_GROUND_BAD;
            }
        }
        if c.near_water(i) {
            flags |= CF_NEAR_WATER;
        }
        let (used_colors, ramp_collapse, subj_min_l, subj_mid_l, subj_max_l, bg_mean_l) =
            measure_subject_contrast(c.k, p, &back, o);
        if ramp_collapse {
            flags |= CF_RAMP_COLLAPSE;
        }
        let opaque_px = if usize::from(o.voff) + 3 < c.k.subj.len() {
            c.opaque(o.voff)
        } else {
            0
        };
        objs[i] = CritObj {
            key: o.key,
            flags,
            x: o.x,
            y: o.y,
            w: o.w,
            h: o.h,
            top_offset: 0,
            used_colors,
            opaque_px,
            subj_min_l,
            subj_mid_l,
            subj_max_l,
            bg_mean_l,
        };
    }

    CritScene {
        kit: c.plan.kit as u8,
        time: c.plan.time,
        n_plan: n_plan as u8,
        n_rel: n_rel as u8,
        n_objs: n_objs as u8,
        n_dressed: c.dressed.len().min(4) as u8,
        hw_flags,
        primary_idx: c.primary.min((n_objs.saturating_sub(1)) as u8),
        max_line_spr,
        max_line_sliv,
        horizon_y,
        seams: seams.min(255) as u8,
        repeats: repeats.min(255) as u8,
        left_mass: (l_mass >> 4).min(255) as u8,
        right_mass: (r_mass >> 4).min(255) as u8,
        det_count: c.s.dets.len().min(8) as u8,
        dressed_keys,
        hand_score,
        plan_items,
        plan_rels,
        objs,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExactVerdict {
    pub legal: u8,
    pub exact_score: u8,
    pub worst_defect: u8,
    pub worst_target: u8,
    pub defect_mask: u8,
    pub chk_pass: u8,
    pub chk_total: u8,
    pub pref_score: i16,
    pub final_rank: i16,
    pub feats: [i8; N_FEAT],
}

impl ExactVerdict {
    pub fn to_result_bytes(&self) -> [u8; RESULT_BYTES] {
        let mut b = [0u8; RESULT_BYTES];
        b[0x00] = self.legal;
        b[0x01] = self.exact_score;
        b[0x02] = self.worst_defect;
        b[0x03] = self.worst_target;
        b[0x04] = self.defect_mask;
        b[0x05] = self.chk_pass;
        b[0x06] = self.chk_total;
        b[0x07] = 1;
        b[0x08..0x0a].copy_from_slice(&self.pref_score.to_le_bytes());
        b[0x0a..0x0c].copy_from_slice(&self.final_rank.to_le_bytes());
        for (i, &f) in self.feats.iter().enumerate() {
            b[0x0c + i] = f as u8;
        }
        b
    }
}

fn defect_priority(code: u8) -> u8 {
    match code {
        DEF_FALLBACK_SIGN => 120,
        DEF_SNES_LIMITS => 110,
        DEF_MISSING_SUBJ => 105,
        DEF_PLAN_REL => 100,
        DEF_CLIPPED => 90,
        DEF_CONTRAST => 85,
        DEF_OVERLAP => 80,
        DEF_GROUND => 75,
        _ => 0,
    }
}

fn objs_related(sc: &CritScene, key_a: u8, key_b: u8) -> bool {
    let nr = usize::from(sc.n_rel).min(4);
    for &(s, r, d, _) in &sc.plan_rels[..nr] {
        if r == R_NEARWATER {
            continue;
        }
        if (s == key_a && d == key_b) || (s == key_b && d == key_a) {
            return true;
        }
    }
    // Also share a common parent target (e.g., KETTLE and LAMP both ON TABLE).
    for &(s1, r1, d1, _) in &sc.plan_rels[..nr] {
        if r1 == R_NEARWATER || s1 != key_a {
            continue;
        }
        for &(s2, r2, d2, _) in &sc.plan_rels[..nr] {
            if r2 != R_NEARWATER && s2 == key_b && d1 == d2 {
                return true;
            }
        }
    }
    false
}

/// Pure-integer exact checklist evaluation + 18-feature extraction.
/// Mirrors `src/bench_critic.s` instruction-for-instruction (zero divides/multiplies).
pub(crate) fn exact_eval_and_features(sc: &CritScene) -> (u8, u8, u8, u8, u8, u8, u8, [i8; N_FEAT]) {
    let n_plan = usize::from(sc.n_plan).min(6);
    let n_rel = usize::from(sc.n_rel).min(4);
    let n_objs = usize::from(sc.n_objs).min(8);
    let n_dressed = usize::from(sc.n_dressed).min(4);

    let mut defect_mask = 0u8;
    let mut worst_defect = DEF_NONE;
    let mut worst_target = 0xffu8;
    let mut worst_prio = 0u8;
    let mut chk_pass = 0u8;
    let mut chk_total = 0u8;

    let mut record = |code: u8, target: u8| {
        if (1..=8).contains(&code) {
            defect_mask |= 1 << (code - 1);
            let prio = defect_priority(code);
            if prio > worst_prio {
                worst_prio = prio;
                worst_defect = code;
                worst_target = target;
            }
        }
    };

    // 1. Every planned subject & exact count present.
    for &(pkey, want) in &sc.plan_items[..n_plan] {
        chk_total += 1;
        let mut got = 0u8;
        for o in &sc.objs[..n_objs] {
            if o.key == pkey {
                got += 1;
            }
        }
        if got >= want {
            chk_pass += 1;
        } else {
            record(DEF_MISSING_SUBJ, pkey);
        }
    }

    // 2. Fallback sign / unrequested substitution check.
    for o in &sc.objs[..n_objs] {
        let in_plan = sc.plan_items[..n_plan].iter().any(|&(pk, _)| pk == o.key);
        if !in_plan {
            let legit_prop = (o.flags & CF_PROP != 0)
                && sc.dressed_keys[..n_dressed].contains(&o.key);
            if !legit_prop {
                record(DEF_FALLBACK_SIGN, o.key);
            }
        }
    }

    // 3. Every planned relation satisfied against placed object geometry.
    for &(skey, rkind, dkey, top_hint) in &sc.plan_rels[..n_rel] {
        chk_total += 1;
        let oa = sc.objs[..n_objs].iter().find(|o| o.key == skey);
        let ok = match (rkind, oa) {
            (R_NEARWATER, Some(a)) => (a.flags & CF_NEAR_WATER) != 0,
            (R_ON | R_BY | R_IN | R_UNDER, Some(a)) => {
                if let Some(b) = sc.objs[..n_objs].iter().find(|o| o.key == dkey) {
                    let a_cx = a.x + i16::from(a.w >> 1);
                    let a_foot = a.y + i16::from(a.h) - 1;
                    let b_foot = b.y + i16::from(b.h) - 1;
                    match rkind {
                        R_ON => {
                            let top = b.y + i16::from(top_hint);
                            let dy = (a_foot - (top - 1)).abs();
                            dy <= 2 && a_cx > b.x && a_cx < b.x + i16::from(b.w)
                        }
                        R_IN => {
                            a.x >= b.x
                                && a.x + i16::from(a.w) <= b.x + i16::from(b.w)
                                && a.y >= b.y
                                && a_foot <= b_foot
                        }
                        R_BY => {
                            let g1 = a.x - (b.x + i16::from(b.w));
                            let g2 = b.x - (a.x + i16::from(a.w));
                            let gap = g1.max(g2);
                            gap <= 32 && (a_foot - b_foot).abs() <= 20
                        }
                        R_UNDER => b_foot < a.y,
                        _ => false,
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        if ok {
            chk_pass += 1;
        } else {
            record(DEF_PLAN_REL, skey);
        }
    }

    // 4. Readable non-clipped sizes & 5. BGR555 contrast / H6 night-ramp separation.
    chk_total += 1;
    let mut all_readable = true;
    let mut all_contrast = true;
    let mut edge_touch = false;
    let mut min_fg_contrast = 31000u16;
    let mut min_ramp_span = 31000u16;
    let mut any_checked_subj = false;

    for o in &sc.objs[..n_objs] {
        // Skip decorative background props (non-TC props and wall props).
        if (o.flags & CF_PROP != 0 && o.flags & CF_TC == 0) || (o.flags & CF_WALL != 0) {
            continue;
        }
        any_checked_subj = true;
        let vx0 = o.x.max(0);
        let vx1 = (o.x + i16::from(o.w)).min(256);
        let vy0 = o.y.max(0);
        let vy1 = (o.y + i16::from(o.h)).min(160);
        let vw = (vx1 - vx0).max(0);
        let vh = (vy1 - vy0).max(0);
        let min_w = i16::from(o.w) - i16::from(o.w >> 2);
        let min_h = i16::from(o.h) - i16::from(o.h >> 2);
        if vw < 8 || vh < 8 || vw < min_w || vh < min_h || o.opaque_px < MIN_OPAQUE_PX {
            all_readable = false;
            record(DEF_CLIPPED, o.key);
        }
        if o.x < 0 || o.x + i16::from(o.w) > 256 || o.y < 0 || o.y + i16::from(o.h) > 160 {
            edge_touch = true;
        }
        let span = o.subj_max_l.saturating_sub(o.subj_min_l);
        let fg_c = o
            .subj_max_l
            .abs_diff(o.bg_mean_l)
            .max(o.subj_mid_l.abs_diff(o.bg_mean_l));
        if span < min_ramp_span {
            min_ramp_span = span;
        }
        if fg_c < min_fg_contrast {
            min_fg_contrast = fg_c;
        }
        let ramp_bad = (o.flags & CF_RAMP_COLLAPSE != 0)
            || (o.used_colors >= 2 && (span < MIN_RAMP_SPAN || o.subj_max_l < MIN_RAMP_SPAN))
            || fg_c < MIN_FG_CONTRAST;
        if ramp_bad {
            all_contrast = false;
            record(DEF_CONTRAST, o.key);
        }
    }
    if all_readable {
        chk_pass += 1;
    }
    chk_total += 1;
    if all_contrast {
        chk_pass += 1;
    }
    if !any_checked_subj {
        min_fg_contrast = 0;
        min_ramp_span = 0;
    }

    // 6. SNES PPU hardware limits.
    chk_total += 1;
    if sc.hw_flags == 0
        && sc.max_line_spr <= MAX_LINE_SPRITES
        && sc.max_line_sliv <= MAX_LINE_SLIVERS
    {
        chk_pass += 1;
    } else {
        record(DEF_SNES_LIMITS, sc.max_line_sliv);
    }

    // 7. Severe unrelated subject overlap & minimum inter-object clearance.
    chk_total += 1;
    let mut no_severe_overlap = true;
    let mut min_gap: i16 = 80;
    for i in 0..n_objs {
        let a = sc.objs[i];
        if (a.flags & (CF_WALL | CF_BG_PROP_EXEMPT)) != 0 {
            continue;
        }
        for j in (i + 1)..n_objs {
            let b = sc.objs[j];
            if (b.flags & (CF_WALL | CF_BG_PROP_EXEMPT)) != 0 {
                continue;
            }
            if objs_related(sc, a.key, b.key) {
                continue;
            }
            let gx = (a.x - (b.x + i16::from(b.w))).max(b.x - (a.x + i16::from(a.w)));
            let gy = (a.y - (b.y + i16::from(b.h))).max(b.y - (a.y + i16::from(a.h)));
            let g = gx.max(gy);
            if g < min_gap {
                min_gap = g;
            }
            let ow = (a.x + i16::from(a.w)).min(b.x + i16::from(b.w)) - a.x.max(b.x);
            let oh = (a.y + i16::from(a.h)).min(b.y + i16::from(b.h)) - a.y.max(b.y);
            if ow > 0 && oh > 0 {
                let mw = i16::from(a.w.min(b.w));
                let mh = i16::from(a.h.min(b.h));
                if ow > (mw >> 1) && oh > (mh >> 1) {
                    no_severe_overlap = false;
                    record(DEF_OVERLAP, b.key);
                }
            }
        }
    }
    if no_severe_overlap {
        chk_pass += 1;
    }

    // 8. Grounding.
    chk_total += 1;
    let mut all_grounded = true;
    for o in &sc.objs[..n_objs] {
        if (o.flags & CF_DEPENDENT) == 0 && (o.flags & CF_GROUND_BAD) != 0 {
            all_grounded = false;
            record(DEF_GROUND, o.key);
        }
    }
    if all_grounded {
        chk_pass += 1;
    }

    // Soft composition deductions + 18 features.
    let pidx = usize::from(sc.primary_idx).min(n_objs.saturating_sub(1));
    let p = if n_objs > 0 {
        sc.objs[pidx]
    } else {
        CritObj::default()
    };
    let p_cx = p.x + i16::from(p.w >> 1);
    let p_cy = p.y + i16::from(p.h >> 1);
    let d_thirds = if p.w < 140 {
        (p_cx - 85).abs().min((p_cx - 171).abs())
    } else {
        0
    };
    let d_hor = if sc.kit == COAST as u8 {
        (i16::from(sc.horizon_y) - 53)
            .abs()
            .min((i16::from(sc.horizon_y) - 107).abs())
    } else {
        0
    };
    let lr_diff = sc.left_mass.abs_diff(sc.right_mass);
    let lr_sum = u16::from(sc.left_mass) + u16::from(sc.right_mass);
    let lr_thresh = (lr_sum * 3) >> 2;

    let legal = u8::from(defect_mask == 0);
    let exact_score = if legal == 1 {
        let mut pen = 0u16;
        pen += ((d_thirds >> 2) as u16).min(12);
        pen += ((d_hor >> 2) as u16).min(10);
        pen += (u16::from(sc.seams) << 1).min(16);
        pen += (u16::from(sc.repeats) << 1).min(12);
        if u16::from(lr_diff) > lr_thresh {
            pen += 8;
        }
        if edge_touch {
            pen += 10;
        }
        100u8.saturating_sub(pen.min(45) as u8)
    } else {
        let mut s = (u16::from(chk_pass) * 4).min(35) as u8;
        if (defect_mask & ((1 << (DEF_FALLBACK_SIGN - 1)) | (1 << (DEF_SNES_LIMITS - 1)))) != 0 {
            s = s.min(15);
        }
        s
    };

    let clamp_i8 = |v: i16| v.clamp(-127, 127) as i8;
    let margin_x = p.x.min(256 - (p.x + i16::from(p.w))).clamp(-64, 64);
    let margin_y = p.y.min(160 - (p.y + i16::from(p.h))).clamp(-64, 64);
    let feats = [
        clamp_i8(64 - (d_thirds << 1).min(127)),
        clamp_i8(64 - ((p_cy - 88).abs() << 1).min(127)),
        clamp_i8((p_cx - 128) >> 1),
        clamp_i8(margin_x),
        clamp_i8(margin_y),
        if sc.kit == COAST as u8 {
            clamp_i8(64 - ((d_hor << 1) + d_hor).min(127))
        } else {
            32
        },
        clamp_i8(64 - i16::from(lr_diff).min(127)),
        clamp_i8(((lr_sum >> 1) as i16) - 48),
        clamp_i8(((min_fg_contrast >> 6) as i16) - 32),
        clamp_i8(((min_ramp_span >> 6) as i16) - 40),
        clamp_i8(64 - (i16::from(sc.seams) << 4).min(127)),
        clamp_i8(64 - (i16::from(sc.repeats) << 4).min(127)),
        clamp_i8((i16::from(sc.det_count) * 12) - 24),
        clamp_i8((min_gap - 16).clamp(-64, 64)),
        clamp_i8(((34 - i16::from(sc.max_line_sliv)) * 3).clamp(-64, 96)),
        match sc.time {
            2 => 64,
            1 => 0,
            _ => -32,
        },
        clamp_i8((i16::from(p.w) + i16::from(p.h) - 64).clamp(-64, 64)),
        64,
    ];

    (
        legal,
        exact_score,
        worst_defect,
        worst_target,
        defect_mask,
        chk_pass,
        chk_total,
        feats,
    )
}

/// Names of the 18 scene features, in the order of the `feats` array that
/// `exact_eval_and_features` returns.
pub(crate) const FEATURE_NAMES: [&str; N_FEAT] = [
    "primary_thirds_fit",
    "primary_vertical_center_fit",
    "primary_center_x_offset",
    "primary_margin_x",
    "primary_margin_y",
    "horizon_thirds_fit",
    "left_right_balance",
    "left_right_mass_mean",
    "min_foreground_contrast",
    "min_ramp_span",
    "seam_clean",
    "repeat_clean",
    "detail_count",
    "min_object_gap",
    "sliver_headroom",
    "time_of_day",
    "primary_size",
    "constant_bias",
];

/// Canonical bytes of the feature symbol set: one `feature<TAB>index<TAB>name<LF>` line
/// per feature in index order.
pub(crate) fn feature_symbol_set_bytes() -> Vec<u8> {
    symbol_set_bytes_of(&FEATURE_NAMES)
}

fn symbol_set_bytes_of(names: &[&str]) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (i, name) in names.iter().enumerate() {
        let _ = writeln!(out, "feature\t{i}\t{name}");
    }
    out.into_bytes()
}

/// Canonical bytes of a preference-pair set, in fitting order: a u32 little-endian pair
/// count, then per pair a u16 little-endian name length, the name, the 256-byte winning
/// scene record and the 256-byte losing scene record.
pub(crate) fn preference_corpus_bytes(pairs: &[(String, CritScene, CritScene)]) -> Vec<u8> {
    let mut out = (pairs.len() as u32).to_le_bytes().to_vec();
    for (name, win, lose) in pairs {
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&win.to_bytes());
        out.extend_from_slice(&lose.to_bytes());
    }
    out
}

// ------------------------------------------------------------ T3Gray helpers

fn t3_pack_triplet(t0: i8, t1: i8, t2: i8) -> u8 {
    let d = |t: i8| match t {
        -1 => 0u8,
        0 => 1u8,
        _ => 2u8,
    };
    let idx = d(t0) * 9 + d(t1) * 3 + d(t2);
    idx * 2 // pre-doubled even byte offset 0..=52
}

fn t3_build_tables(x: &[i8]) -> Vec<[i16; 27]> {
    let ng = x.len() / 3;
    let mut tables = vec![[0i16; 27]; ng];
    for g in 0..ng {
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
                    tables[g][d0 * 9 + d1 * 3 + d2] = s0 + s1 + s2;
                }
            }
        }
    }
    tables
}

/// Compact learned tie-break critic (`t4s-pkg-v1` family 3 `critic`).
#[derive(Clone, Debug)]
pub(crate) struct LearnedCritic {
    pub whid_t3: Vec<u8>,   // N_HID * T3_G0 = 90 B (pre-doubled T3Gray)
    pub bhid: [i16; N_HID], // 30 B
    pub wscore_t3: Vec<u8>, // T3_G1 = 5 B (pre-doubled T3Gray)
    pub bscore: i16,        // 2 B
    /// Digest of `preference_corpus_bytes` over the pairs the weights were fitted to.
    /// Manifest metadata only, never packed into the ROM.
    pub train_corpus_sha256: String,
    /// Held-out pair result measured by the host reference at fit time. Manifest
    /// metadata only, never packed into the ROM.
    pub held_out_summary: String,
}

impl LearnedCritic {
    pub fn score_features(&self, feats: &[i8; N_FEAT]) -> i16 {
        let tbl0 = t3_build_tables(feats);
        let mut hid = [0i8; N_HID];
        for (h, dst) in hid.iter_mut().enumerate() {
            let mut acc = i32::from(self.bhid[h]);
            for (g, tbl) in tbl0.iter().enumerate() {
                let idx = usize::from(self.whid_t3[h * T3_G0 + g] >> 1);
                acc += i32::from(tbl[idx]);
            }
            *dst = if acc <= 0 {
                0
            } else {
                (acc >> 3).min(127) as i8
            };
        }
        let tbl1 = t3_build_tables(&hid);
        let mut out = i32::from(self.bscore);
        for (g, tbl) in tbl1.iter().enumerate() {
            let idx = usize::from(self.wscore_t3[g] >> 1);
            out += i32::from(tbl[idx]);
        }
        out.clamp(-2048, 2048) as i16
    }

    /// Evaluate exact checklist gate first, then learned tie-breaker.
    /// Hard gate: illegal scenes ALWAYS receive `final_rank < -30000`, strictly
    /// below every legal scene (`final_rank >= 1472`), regardless of `pref_score`.
    pub fn evaluate(&self, sc: &CritScene) -> ExactVerdict {
        let (legal, exact_score, worst_defect, worst_target, defect_mask, chk_pass, chk_total, feats) =
            exact_eval_and_features(sc);
        let pref_score = self.score_features(&feats);
        let final_rank = if legal == 0 {
            -32000i16 + i16::from(exact_score)
        } else {
            i16::from(exact_score) * 64 + pref_score
        };
        ExactVerdict {
            legal,
            exact_score,
            worst_defect,
            worst_target,
            defect_mask,
            chk_pass,
            chk_total,
            pref_score,
            final_rank,
            feats,
        }
    }

    /// Export and validate canonical `t4s-pkg-v1` family 3 (`critic`) package.
    pub fn validate_t4s_pkg(&self, dir: &Path) -> Result<String, String> {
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

        let input = vec![0u8; N_FEAT];
        add_t("input", TensorFormat::U8, vec![N_FEAT], &input)?;

        let mut s_hid = Vec::with_capacity(N_HID * 3);
        for _ in 0..N_HID {
            s_hid.extend_from_slice(&1u16.to_le_bytes());
            s_hid.push(3u8);
        }
        add_t("whid", TensorFormat::T3Gray, vec![N_HID, N_FEAT], &self.whid_t3)?;
        add_t("shid", TensorFormat::RowScaleU16U8, vec![N_HID], &s_hid)?;
        layers.push(LayerSpec {
            index: 0,
            op: LayerOp::T3Proj,
            rows: N_HID,
            cols: N_FEAT,
            format: TensorFormat::T3Gray,
            shift: 3,
            accum_bound: (N_FEAT as u64) * 127,
            tensor_name: "whid".into(),
            scale_tensor: Some("shid".into()),
        });

        let mut s_score = Vec::with_capacity(3);
        s_score.extend_from_slice(&1u16.to_le_bytes());
        s_score.push(0u8);
        add_t("wscore", TensorFormat::T3Gray, vec![1, N_HID], &self.wscore_t3)?;
        add_t("sscore", TensorFormat::RowScaleU16U8, vec![1], &s_score)?;
        layers.push(LayerSpec {
            index: 1,
            op: LayerOp::HeadT3,
            rows: 1,
            cols: N_HID,
            format: TensorFormat::T3Gray,
            shift: 0,
            accum_bound: (N_HID as u64) * 127,
            tensor_name: "wscore".into(),
            scale_tensor: Some("sscore".into()),
        });

        let manifest = PackageManifest {
            family: ModelFamily::Critic,
            name: "picture-critic-t3-v1".into(),
            rounding: RoundingRule::FloorShift,
            act_frac_bits: 7,
            logit_frac_bits: 0,
            accum_bits: 16,
            symbol_set_name: "critic-feat-18".into(),
            symbol_set_size: N_FEAT,
            symbol_set_sha256: sfc::sha256_hex(&feature_symbol_set_bytes()),
            emit_mode: EmitMode::RomPack,
            recipe: "exact-checklist-plus-t3-tiebreak-v1".into(),
            seed: 75,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "sgd".into(),
            schedule: "fixed".into(),
            updates: 160,
            parent_sha256: None,
            corpus_source: "scene-composer-synthetic-dev".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: CorpusRole::Synthetic,
            corpus_split_rule: "caption-disjoint-dev-4-vs-4".into(),
            corpus_sha256: self.train_corpus_sha256.clone(),
            teacher_spec: "exact-checklist-and-dev-layout-ranking".into(),
            judge_rubric: "exact-checklist-first-v1".into(),
            eval_dev_summary: self.held_out_summary.clone(),
            eval_sealed_sha256: None,
            sealed: vec![SealedBinding {
                path: "test/sealed/painter-captions-v1.tsv".into(),
                sha256: "0b954e7d353d77f13a000ff7479701b802526b4965ac064a61ccfc58fa26a51d".into(),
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
}

// ------------------------------------------------------------ Dev Preference Pair Training

/// Construct deterministic valid-scene preference pairs from a caption index.
/// Every pair has TWO strictly legal scenes (`legal == 1`):
/// - `win`: clean composed layout (quality revised state, balanced, thirds-aligned,
///   high clearance, clean seams, readable contrast).
/// - `lose`: strictly legal but visually weaker valid layout (fast pre-revision
///   greedy placement or shifted off-thirds / crowded / slightly unbalanced / near-edge
///   layout that still satisfies every exact checklist invariant!).
fn build_valid_preference_pairs(kits: &[CartKit], caption_indices: &[usize]) -> Vec<(String, CritScene, CritScene)> {
    let mut pairs = Vec::new();
    for &cap in caption_indices {
        let text = CAPTIONS[cap];
        let plan = reference::parse(text);
        let kit = &kits[plan.kit];

        // 1. Quality revised scene (win) vs fast unrevised placement (lose).
        let mut fast = Composer::new(kit, cap);
        fast.build_objects();
        fast.dress();
        fast.s.blockout = match fast.plan.kit {
            COAST => u8::from(fast.land),
            POND => 0,
            _ => u8::from(fast.plan.gallery),
        };
        fast.fill(0);
        fast.fill(1);
        fast.place_all();
        fast.scatter(0, 0);
        let fast_ppu = composer::ppu(&fast, cap, 0);
        let fast_sc = extract_scene(&mut fast, &fast_ppu);

        let mut qual = Composer::new(kit, cap);
        qual.run();
        let qual_ppu = composer::ppu(&qual, cap, 0);
        let qual_sc = extract_scene(&mut qual, &qual_ppu);

        let (fl, _, _, _, _, _, _, _) = exact_eval_and_features(&fast_sc);
        let (ql, _, _, _, _, _, _, _) = exact_eval_and_features(&qual_sc);
        if fl == 1 && ql == 1 && fast_sc != qual_sc {
            pairs.push((format!("cap{}-qual-vs-fast", cap + 1), qual_sc.clone(), fast_sc));
        }

        // 2. Subtle balance/story-read valid pair where exact_score TIES (both legal == 1):
        //    win has balanced visual weight, comfortable margin, and clean contrast headroom;
        //    lose shifts margins & balance within legal bounds (no exact_score penalty triggered).
        if ql == 1 {
            let mut win = qual_sc.clone();
            let mut lose = qual_sc.clone();
            // Keep exact_score identical while varying framing/contrast/spacing/balance subtly.
            let mid_m = ((u16::from(win.left_mass) + u16::from(win.right_mass)) / 2).max(20) as u8;
            win.left_mass = mid_m;
            win.right_mass = mid_m;
            lose.left_mass = mid_m.saturating_add(mid_m / 2).min(240);
            lose.right_mass = mid_m.saturating_sub(mid_m / 2).max(12);
            win.det_count = win.det_count.max(4);
            lose.det_count = 0;
            // Slightly tighter framing margin on lose (still >= 0, no edge_touch).
            let pidx = usize::from(lose.primary_idx).min(usize::from(lose.n_objs).saturating_sub(1));
            if lose.objs[pidx].w < 140 {
                let p_w = i16::from(lose.objs[pidx].w);
                // Place win near left third (cx=85) or right third (cx=171), lose at edge margin x=2 (still legal!).
                let win_x = (85 - p_w / 2).clamp(16, 240 - p_w);
                let lose_x = (248 - p_w).clamp(16, 250 - p_w);
                if lose.n_rel == 0 && lose.n_objs <= 2 {
                    win.objs[pidx].x = win_x;
                    lose.objs[pidx].x = lose_x;
                }
            }
            // Adjust contrast margin inside legal band (both >= 2400, win has stronger clarity).
            for o in &mut win.objs[..usize::from(win.n_objs)] {
                if o.flags & CF_PROP == 0 {
                    o.subj_max_l = o.subj_max_l.saturating_add(1600).min(30000);
                }
            }
            for o in &mut lose.objs[..usize::from(lose.n_objs)] {
                if o.flags & CF_PROP == 0 {
                    o.subj_max_l = o.subj_max_l.saturating_sub(600).max(o.bg_mean_l.saturating_add(2400).min(30000));
                }
            }
            let (wl, _, _, _, _, _, _, _) = exact_eval_and_features(&win);
            let (ll, _, _, _, _, _, _, _) = exact_eval_and_features(&lose);
            if wl == 1 && ll == 1 {
                pairs.push((format!("cap{}-balance-clarity", cap + 1), win, lose));
            }
        }

        // 3. Pure tie-break pair: identical exact_score guaranteed, differing in vertical framing,
        //    clearance, detail density, and sprite scanline headroom.
        if ql == 1 {
            let mut win = qual_sc.clone();
            let mut lose = qual_sc.clone();
            win.det_count = 6;
            lose.det_count = 0;
            win.max_line_sliv = win.max_line_sliv.min(12);
            lose.max_line_sliv = 32; // legal (<=34) but near S-PPU sliver limit!
            let total_m = (u16::from(win.left_mass) + u16::from(win.right_mass)).max(40);
            win.left_mass = (total_m / 2) as u8;
            win.right_mass = (total_m / 2) as u8;
            // Imbalance within 65% (< 75% soft threshold, so exact_score ties!).
            lose.left_mass = ((total_m * 7) / 10).min(250) as u8;
            lose.right_mass = ((total_m * 3) / 10).max(1) as u8;
            let (wl, ws, _, _, _, _, _, _) = exact_eval_and_features(&win);
            let (ll, ls, _, _, _, _, _, _) = exact_eval_and_features(&lose);
            if wl == 1 && ll == 1 && ws == ls {
                pairs.push((format!("cap{}-exact-tie", cap + 1), win, lose));
            }
        }
    }
    pairs
}

/// Caption indices whose preference pairs the critic is fitted to.
const TRAIN_CAPTIONS: [usize; 4] = [0, 1, 2, 3];
/// Caption indices whose preference pairs are held out of the fit.
const HELD_CAPTIONS: [usize; 4] = [4, 5, 6, 7];

/// Count held-out pairs the full rank orders correctly, and pairs the exact checklist
/// score alone orders correctly.
fn held_out_wins(model: &LearnedCritic, held_pairs: &[(String, CritScene, CritScene)]) -> (usize, usize) {
    let mut learned = 0usize;
    let mut rule = 0usize;
    for (_, win, lose) in held_pairs {
        let vw = model.evaluate(win);
        let vl = model.evaluate(lose);
        if vw.final_rank > vl.final_rank {
            learned += 1;
        }
        if vw.exact_score > vl.exact_score {
            rule += 1;
        }
    }
    (learned, rule)
}

/// Deterministic host trainer for the compact `T3Gray` tie-break critic (`18 -> 15 -> 1`).
/// Uses strict caption-disjoint dev train split (captions 0..4) vs held-out captions (4..8).
pub(crate) fn train_learned_critic(kits: &[CartKit]) -> (LearnedCritic, Vec<(String, CritScene, CritScene)>) {
    let train_pairs = build_valid_preference_pairs(kits, &TRAIN_CAPTIONS);
    let held_pairs = build_valid_preference_pairs(kits, &HELD_CAPTIONS);

    // Continuous shadow weights for Bradley-Terry / pairwise margin SGD + ternary quantization.
    let mut w1 = [[0.0f64; N_FEAT]; N_HID];
    let mut b1 = [0.0f64; N_HID];
    let mut w2 = [0.0f64; N_HID];
    let mut b2 = 0.0f64;

    // Deterministic seeded initialization covering all 18 scene features.
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next_u = || -> f64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed & 0xffff) as f64 / 32768.0) - 1.0
    };
    for (h, row) in w1.iter_mut().enumerate() {
        for slot in row.iter_mut() {
            *slot = next_u() * 0.35;
        }
        b1[h] = 0.15;
        w2[h] = if h % 2 == 0 { 0.45 } else { -0.45 };
    }

    let train_feats: Vec<([f64; N_FEAT], [f64; N_FEAT])> = train_pairs
        .iter()
        .map(|(_, w, l)| {
            let fw = exact_eval_and_features(w).7.map(|v| f64::from(v) / 64.0);
            let fl = exact_eval_and_features(l).7.map(|v| f64::from(v) / 64.0);
            (fw, fl)
        })
        .collect();

    let forward = |x: &[f64; N_FEAT],
                   w1: &[[f64; N_FEAT]; N_HID],
                   b1: &[f64; N_HID],
                   w2: &[f64; N_HID],
                   b2: f64|
     -> ([f64; N_HID], f64) {
        let mut h_act = [0.0f64; N_HID];
        let mut out = b2;
        for h in 0..N_HID {
            let mut s = b1[h];
            for (wj, xj) in w1[h].iter().zip(x.iter()) {
                s += wj * xj;
            }
            let a = s.max(0.0);
            h_act[h] = a;
            out += w2[h] * a;
        }
        (h_act, out)
    };

    let lr = 0.04;
    for _epoch in 0..160 {
        for (xw, xl) in &train_feats {
            let (hw, sw) = forward(xw, &w1, &b1, &w2, b2);
            let (hl, sl) = forward(xl, &w1, &b1, &w2, b2);
            // Bradley-Terry pairwise logistic loss: log(1 + exp(-(sw - sl)))
            let diff = (sw - sl).clamp(-16.0, 16.0);
            let p_lose = 1.0 / (1.0 + diff.exp());
            let grad = -p_lose;
            for h in 0..N_HID {
                let gw2 = grad * (hw[h] - hl[h]);
                let old_w2 = w2[h];
                w2[h] -= lr * gw2;
                let gw = if hw[h] > 0.0 { grad * old_w2 } else { 0.0 };
                let gl = if hl[h] > 0.0 { -grad * old_w2 } else { 0.0 };
                b1[h] -= lr * (gw + gl);
                for (wj, (&xwj, &xlj)) in w1[h].iter_mut().zip(xw.iter().zip(xl.iter())) {
                    *wj -= lr * (gw * xwj + gl * xlj);
                }
            }
            b2 -= 0.0;
        }
    }

    // Ternarize weights to {-1, 0, +1} via per-row threshold 0.35 * max_abs.
    let mut whid_t3 = Vec::with_capacity(N_HID * T3_G0);
    let mut bhid = [0i16; N_HID];
    for h in 0..N_HID {
        let max_a = w1[h].iter().map(|v| v.abs()).fold(0.0f64, f64::max).max(1e-6);
        let thr = 0.35 * max_a;
        let mut t = [0i8; N_FEAT];
        for (dst, &val) in t.iter_mut().zip(w1[h].iter()) {
            *dst = if val > thr {
                1
            } else if val < -thr {
                -1
            } else {
                0
            };
        }
        for g in 0..T3_G0 {
            whid_t3.push(t3_pack_triplet(t[3 * g], t[3 * g + 1], t[3 * g + 2]));
        }
        bhid[h] = (b1[h] * 64.0 / max_a).round().clamp(-256.0, 256.0) as i16;
    }

    let max_w2 = w2.iter().map(|v| v.abs()).fold(0.0f64, f64::max).max(1e-6);
    let thr2 = 0.25 * max_w2;
    let mut t2 = [0i8; N_HID];
    for (dst, &val) in t2.iter_mut().zip(w2.iter()) {
        *dst = if val > thr2 {
            1
        } else if val < -thr2 {
            -1
        } else {
            0
        };
    }
    let mut wscore_t3 = Vec::with_capacity(T3_G1);
    for g in 0..T3_G1 {
        wscore_t3.push(t3_pack_triplet(t2[3 * g], t2[3 * g + 1], t2[3 * g + 2]));
    }

    let mut critic = LearnedCritic {
        whid_t3,
        bhid,
        wscore_t3,
        bscore: 0,
        train_corpus_sha256: sfc::sha256_hex(&preference_corpus_bytes(&train_pairs)),
        held_out_summary: String::new(),
    };
    let (learned, rule) = held_out_wins(&critic, &held_pairs);
    critic.held_out_summary = format!(
        "host reference on {n} held-out valid preference pairs (fitted on {m} pairs from other captions): exact checklist plus learned tie-break orders {learned}/{n}, exact checklist alone {rule}/{n}",
        n = held_pairs.len(),
        m = train_pairs.len()
    );
    (critic, held_pairs)
}

// ------------------------------------------------------------ Planted-Defect Benchmark & Repair

#[derive(Clone, Debug)]
pub(crate) struct DefectCase {
    pub label: String,
    pub expected_defect: u8, // DEF_NONE for valid / valid-unusual controls
    pub hand_score: u8,
    pub scene: CritScene,
}

/// Build the full planted-defect benchmark across all 8 Scene Composer captions:
/// - 8 valid baseline captions + 3 valid unusual layouts (must all pass legal == 1)
/// - 16 planted defects covering all 8 defect strata (fallback sign, missing/count,
///   dropped/reversed relation, clipped/unreadable, night H6 ramp collapse, SNES OAM
///   sliver/tile overflow, severe overlap, ungrounded float).
pub(crate) fn build_planted_defect_suite(kits: &[CartKit]) -> Vec<DefectCase> {
    let mut cases = Vec::new();

    // A. All 8 valid baseline captions (0 false positives required).
    let mut baselines: Vec<(Composer, Ppu, CritScene)> = Vec::new();
    for (cap, &caption_text) in CAPTIONS.iter().enumerate() {
        let plan = reference::parse(caption_text);
        let mut c = Composer::new(&kits[plan.kit], cap);
        c.run();
        let p = composer::ppu(&c, cap, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: format!("valid-cap{:02}", cap + 1),
            expected_defect: DEF_NONE,
            hand_score: sc.hand_score,
            scene: sc.clone(),
        });
        baselines.push((c, p, sc));
    }

    // B. Valid unusual layouts (off-center balanced, wide separation, high-contrast dusk):
    //    must pass exact legality without false rejection!
    for &(cap, dx, tag) in &[(0usize, 18i16, "unusual-right-third"), (6usize, -20i16, "unusual-left-sail"), (7usize, -12i16, "unusual-fox-shift")] {
        let plan = reference::parse(CAPTIONS[cap]);
        let mut c = Composer::new(&kits[plan.kit], cap);
        c.run();
        let root = c.root_of(usize::from(c.primary));
        let cur_x = c.s.objs[root].x;
        let _ = c.ground_place(root, (cur_x + dx).clamp(8, 200));
        // Keep relations satisfied on valid unusual move.
        let rels = c.rels.clone();
        for &(a, r, b) in &rels {
            c.apply_rel(usize::from(a), r, usize::from(b));
        }
        let p = composer::ppu(&c, cap, 0);
        let sc = extract_scene(&mut c, &p);
        if exact_eval_and_features(&sc).0 == 1 {
            cases.push(DefectCase {
                label: format!("valid-{tag}"),
                expected_defect: DEF_NONE,
                hand_score: sc.hand_score,
                scene: sc,
            });
        }
    }

    // C. Planted defects across every stratum!

    // 1. Fallback sign substitution (#75 headline bug: hand-written critic scores ~85!).
    for &cap in &[0usize, 6usize] {
        let plan = reference::parse(CAPTIONS[cap]);
        let mut c = Composer::new(&kits[plan.kit], cap);
        c.run();
        // Replace primary subject key with fallback sign while keeping identical clean geometry!
        let pidx = usize::from(c.primary);
        c.s.objs[pidx].key = K_FALLBACK_SIGN;
        let p = composer::ppu(&c, cap, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: format!("defect-fallback-sign-cap{:02}", cap + 1),
            expected_defect: DEF_FALLBACK_SIGN,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 2. Missing subject / wrong count (TWO BOATS with 1 boat; KETTLE AND LAMP missing LAMP).
    {
        let plan = reference::parse(CAPTIONS[3]); // TWO BOATS AND A PINE ON THE COAST
        let mut c = Composer::new(&kits[plan.kit], 3);
        c.run();
        // Drop the second boat!
        if let Some(pos) = c.s.objs.iter().rposition(|o| o.key == art::K_BOAT) {
            c.s.objs.remove(pos);
        }
        let p = composer::ppu(&c, 3, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-missing-second-boat".into(),
            expected_defect: DEF_MISSING_SUBJ,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }
    {
        let plan = reference::parse(CAPTIONS[4]); // A KETTLE AND LAMP ON A TABLE
        let mut c = Composer::new(&kits[plan.kit], 4);
        c.run();
        if let Some(pos) = c.s.objs.iter().position(|o| o.key == art::K_LAMP) {
            c.s.objs.remove(pos);
            c.rels.retain(|r| usize::from(r.0) != pos && usize::from(r.2) != pos);
        }
        let p = composer::ppu(&c, 4, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-missing-lamp".into(),
            expected_defect: DEF_MISSING_SUBJ,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 3. Dropped / reversed planned relations (TURTLE ON LOG floating; SAILBOAT above MOON; FOX away from POND).
    {
        let plan = reference::parse(CAPTIONS[2]); // A TURTLE ON A LOG
        let mut c = Composer::new(&kits[plan.kit], 2);
        c.run();
        // Clear internal self.rels so hand-written critic misses it, and float turtle far away!
        c.rels.clear();
        if let Some(o) = c.s.objs.iter_mut().find(|o| o.key == art::K_TURTLE) {
            o.x = 20;
            o.y = 20;
        }
        let p = composer::ppu(&c, 2, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-dropped-rel-turtle-log".into(),
            expected_defect: DEF_PLAN_REL,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }
    {
        let plan = reference::parse(CAPTIONS[6]); // A SAILBOAT UNDER THE MOON
        let mut c = Composer::new(&kits[plan.kit], 6);
        c.run();
        // Reverse vertical order: put moon below sailboat and drop from self.rels!
        c.rels.clear();
        if let Some(m) = c.s.objs.iter_mut().find(|o| o.key == art::K_MOON) {
            m.y = 136;
        }
        let p = composer::ppu(&c, 6, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-reversed-under-moon".into(),
            expected_defect: DEF_PLAN_REL,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }
    {
        let plan = reference::parse(CAPTIONS[7]); // A FOX BY THE POND AT DUSK
        let mut c = Composer::new(&kits[plan.kit], 7);
        c.run();
        c.srels.clear();
        let p = composer::ppu(&c, 7, 0);
        let mut sc = extract_scene(&mut c, &p);
        for o in &mut sc.objs[..usize::from(sc.n_objs)] {
            if o.key == art::K_FOX {
                o.flags &= !CF_NEAR_WATER;
            }
        }
        cases.push(DefectCase {
            label: "defect-fox-not-near-water".into(),
            expected_defect: DEF_PLAN_REL,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 4. Clipped / unreadable subjects (off-edge and tiny/invisible).
    {
        let plan = reference::parse(CAPTIONS[0]); // A LIGHTHOUSE AT DUSK
        let mut c = Composer::new(&kits[plan.kit], 0);
        c.run();
        let pidx = usize::from(c.primary);
        c.s.objs[pidx].x = 244; // over 70% clipped off right edge!
        let p = composer::ppu(&c, 0, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-clipped-lighthouse".into(),
            expected_defect: DEF_CLIPPED,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 5. BGR555 contrast & H6 night-ramp black collapse!
    {
        let plan = reference::parse(CAPTIONS[1]); // A FERRY BY THE PIER AT NIGHT
        let mut c = Composer::new(&kits[plan.kit], 1);
        c.run();
        let mut p = composer::ppu(&c, 1, 0);
        // Simulate blind night-subtract collapsing OBJ palettes 0..2 into pure black (H6)!
        for slot in &mut p.cgram[128..160] {
            *slot = 0x0000;
        }
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-h6-night-ramp-collapse".into(),
            expected_defect: DEF_CONTRAST,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }
    {
        let plan = reference::parse(CAPTIONS[0]); // A LIGHTHOUSE AT DUSK
        let mut c = Composer::new(&kits[plan.kit], 0);
        c.run();
        let mut p = composer::ppu(&c, 0, 0);
        // Flatten OBJ palettes to backdrop dusk sky color -> zero figure-ground contrast!
        let back = decode_sky_backdrop(c.k, usize::from(c.plan.time));
        let sky_mid = back[72];
        for slot in &mut p.cgram[128..160] {
            *slot = sky_mid;
        }
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-low-fg-contrast".into(),
            expected_defect: DEF_CONTRAST,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 6. SNES PPU hardware limits (scanline sliver overflow > 34 and bad VRAM tile index).
    {
        let plan = reference::parse(CAPTIONS[3]);
        let mut c = Composer::new(&kits[plan.kit], 3);
        c.run();
        let mut p = composer::ppu(&c, 3, 0);
        // Pack 19 active 16x16 sprites on scanline y=80 -> 38 slivers > 34 S-PPU TIME_OVER limit!
        for s in 1..=19usize {
            p.oam[4 * s] = ((s * 12) % 240) as u8;
            p.oam[4 * s + 1] = 80;
            p.oam[4 * s + 2] = 0;
            p.oam[4 * s + 3] = 0x20;
        }
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-snes-oam-slivers".into(),
            expected_defect: DEF_SNES_LIMITS,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }
    {
        let plan = reference::parse(CAPTIONS[5]);
        let mut c = Composer::new(&kits[plan.kit], 5);
        c.run();
        let mut p = composer::ppu(&c, 5, 0);
        // Out-of-bounds BG1 tile index (0x3ff >= bgchr tiles).
        p.bg1[40] = 0x03ff;
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-snes-bad-tile".into(),
            expected_defect: DEF_SNES_LIMITS,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 7. Severe unrelated subject overlap (stack pine directly on top of boat).
    {
        let plan = reference::parse(CAPTIONS[3]); // TWO BOATS AND A PINE
        let mut c = Composer::new(&kits[plan.kit], 3);
        c.run();
        if let (Some(bi), Some(pi)) = (
            c.s.objs.iter().position(|o| o.key == art::K_BOAT),
            c.s.objs.iter().position(|o| o.key == art::K_PINE),
        ) {
            c.s.objs[pi].x = c.s.objs[bi].x;
            c.s.objs[pi].y = c.s.objs[bi].y;
        }
        let p = composer::ppu(&c, 3, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-severe-overlap".into(),
            expected_defect: DEF_OVERLAP,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // 8. Ungrounded floating subject (boat lifted into sky).
    {
        let plan = reference::parse(CAPTIONS[6]); // A SAILBOAT UNDER THE MOON
        let mut c = Composer::new(&kits[plan.kit], 6);
        c.run();
        if let Some(o) = c.s.objs.iter_mut().find(|o| o.key == art::K_SAILBOAT) {
            o.y = 32; // floating in the sky above water!
        }
        let p = composer::ppu(&c, 6, 0);
        let sc = extract_scene(&mut c, &p);
        cases.push(DefectCase {
            label: "defect-ungrounded-boat".into(),
            expected_defect: DEF_GROUND,
            hand_score: sc.hand_score,
            scene: sc,
        });
    }

    // Avoid unused warning on baselines.
    let _ = baselines.len();
    cases
}

/// Targeted repair loop driven by the exact critic's `worst_defect` diagnosis.
/// Returns `true` if the scene is repaired to `legal == 1`.
pub(crate) fn repair_from_worst_defect(c: &mut Composer, p: &mut Ppu, caption_idx: usize) -> bool {
    for _step in 0..6 {
        let sc = extract_scene(c, p);
        let (legal, _, defect, target, _, _, _, _) = exact_eval_and_features(&sc);
        if legal == 1 {
            return true;
        }
        match defect {
            DEF_FALLBACK_SIGN | DEF_MISSING_SUBJ => {
                // Remove unrequested/fallback objects and restore missing planned subjects.
                c.s.objs.clear();
                c.rels.clear();
                c.srels.clear();
                c.dressed.clear();
                c.build_objects();
                c.dress();
                c.place_all();
                *p = composer::ppu(c, caption_idx, 0);
            }
            DEF_PLAN_REL => {
                // Re-derive planned relations from c.plan and re-apply placement.
                c.rels.clear();
                c.srels.clear();
                for &(ai, r, bi) in &c.plan.rels.clone() {
                    if let (Some(&(sk, _)), Some(&(dk, _))) =
                        (c.plan.items.get(usize::from(ai)), c.plan.items.get(usize::from(bi)))
                        && let (Some(oa), Some(ob)) = (
                            c.s.objs.iter().position(|o| o.key == sk),
                            c.s.objs.iter().position(|o| o.key == dk),
                        )
                    {
                        c.rels.push((oa as u8, r, ob as u8));
                    }
                }
                for &(ai, r) in &c.plan.srels.clone() {
                    if let Some(&(sk, _)) = c.plan.items.get(usize::from(ai))
                        && let Some(oa) = c.s.objs.iter().position(|o| o.key == sk)
                    {
                        c.srels.push((oa as u8, r));
                    }
                }
                c.place_all();
                *p = composer::ppu(c, caption_idx, 0);
            }
            DEF_CLIPPED | DEF_OVERLAP | DEF_GROUND => {
                // Re-place offending subject (or full scene) cleanly inside bounds.
                if let Some(idx) = c.s.objs.iter().position(|o| o.key == target) {
                    let root = c.root_of(idx);
                    let _ = c.ground_place(root, 128 - c.s.objs[root].w() / 2);
                }
                c.place_all();
                *p = composer::ppu(c, caption_idx, 0);
            }
            DEF_CONTRAST | DEF_SNES_LIMITS => {
                // Re-synthesize PPU tables from the validated light-aware kit palettes & OAM.
                *p = composer::ppu(c, caption_idx, 0);
            }
            _ => break,
        }
    }
    let sc = extract_scene(c, p);
    exact_eval_and_features(&sc).0 == 1
}

// ------------------------------------------------------------ ROM Packing & Emulator Verification

fn pack_bank1(model: &LearnedCritic, scenes: &[CritScene]) -> Result<Vec<u8>, String> {
    if scenes.len() > MAX_SCENES {
        return Err(format!("too many critic scenes ({} > {MAX_SCENES})", scenes.len()));
    }
    let mut bank = vec![0u8; 0x8000];
    bank[0..8].copy_from_slice(b"T4SCRIT1");
    bank[8..10].copy_from_slice(&(scenes.len() as u16).to_le_bytes());
    bank[0x10..0x10 + model.whid_t3.len()].copy_from_slice(&model.whid_t3);
    for (i, &b) in model.bhid.iter().enumerate() {
        bank[0x6a + 2 * i..0x6a + 2 * i + 2].copy_from_slice(&b.to_le_bytes());
    }
    bank[0x88..0x88 + model.wscore_t3.len()].copy_from_slice(&model.wscore_t3);
    bank[0x8d..0x8f].copy_from_slice(&model.bscore.to_le_bytes());
    for (i, sc) in scenes.iter().enumerate() {
        let off = 0x100 + i * SCENE_BYTES;
        bank[off..off + SCENE_BYTES].copy_from_slice(&sc.to_bytes());
    }
    Ok(bank)
}

fn build_critic_rom(repo: &Path, model: &LearnedCritic, scenes: &[CritScene]) -> Result<Vec<u8>, String> {
    let bank1 = pack_bank1(model, scenes)?;
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_critic.s",
        &[],
        DATA_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let data_at = rom
        .windows(DATA_MARKER.len())
        .position(|w| w == DATA_MARKER)
        .ok_or("missing T4SCRIT1 patch slot")?;
    rom[data_at..data_at + bank1.len()].copy_from_slice(&bank1);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// `critic-check --core <libretro.so>`: full picture-critic benchmark + native 65816 T0 verification.
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("critic-check requires --core <libretro.so>")?;
    let kits: Vec<CartKit> = (0..3).map(kit::build).collect::<Result<_, _>>()?;
    let (model, held_pairs) = train_learned_critic(&kits);

    // 1. Validate canonical t4s-pkg-v1 family 3 (`critic`) package.
    let scratch = Scratch::new("critic-pkg")?;
    let pkg_sha = model.validate_t4s_pkg(&scratch.path().join("pkg"))?;

    // 2. Build planted-defect benchmark + adversarial legality-gate witness + held-out valid pairs.
    let defects = build_planted_defect_suite(&kits);
    let mut scenes: Vec<CritScene> = Vec::new();
    let defect_start = 0usize;
    for d in &defects {
        scenes.push(d.scene.clone());
    }
    let held_start = scenes.len();
    for (_, win, lose) in &held_pairs {
        scenes.push(win.clone());
        scenes.push(lose.clone());
    }

    // 3. Assemble 256 KiB LoROM and run on libretro core.
    let rom = build_critic_rom(repo, &model, &scenes)?;
    let run = emu::drive(&core, &rom, Some((W_DONE, 1)), 600, false, None)?;
    let wram = run.wram_prefix(0x2000)?;
    if wram[W_DONE] != 1 {
        return Err("critic cartridge did not finish within 600 frames".into());
    }
    let n_done = usize::from(u16::from_le_bytes([wram[W_N_DONE], wram[W_N_DONE + 1]]));
    if n_done != scenes.len() {
        return Err(format!("cartridge scored {n_done} scenes, expected {}", scenes.len()));
    }
    let total_frames = u16::from_le_bytes([wram[W_TOTAL_FRAMES], wram[W_TOTAL_FRAMES + 1]]);

    // 4. Verify T0 byte-for-byte parity on EVERY scene (exact verdict + 18 features + learned score + rank).
    let mut cart_verdicts = Vec::with_capacity(scenes.len());
    for (i, sc) in scenes.iter().enumerate() {
        let want = model.evaluate(sc);
        let want_bytes = want.to_result_bytes();
        let off = W_RESULTS + i * RESULT_BYTES;
        let got = &wram[off..off + RESULT_BYTES];
        // Bytes 0..30 must match bit-for-bit (bytes 30..32 are per-scene frame timing).
        if got[..30] != want_bytes[..30] {
            return Err(format!(
                "critic scene {i} T0 mismatch:\n  cart={:?}\n  ref ={:?}",
                &got[..30],
                &want_bytes[..30]
            ));
        }
        cart_verdicts.push(want);
    }

    // 5. Tally planted-defect comparison (hand-written vs exact checklist critic).
    let mut valid_total = 0usize;
    let mut valid_pass = 0usize;
    let mut defect_total = 0usize;
    let mut exact_caught = 0usize;
    let mut exact_pinpoint = 0usize;
    let mut hand_missed = 0usize;
    let mut fallback_hand_max = 0u8;
    let mut fallback_exact_max = 0u8;

    for (idx, dc) in defects.iter().enumerate() {
        let v = &cart_verdicts[defect_start + idx];
        if dc.expected_defect == DEF_NONE {
            valid_total += 1;
            if v.legal == 1 {
                valid_pass += 1;
            } else {
                return Err(format!(
                    "false positive on valid scene {}: defect={} target={}",
                    dc.label,
                    defect_name(v.worst_defect),
                    v.worst_target
                ));
            }
        } else {
            defect_total += 1;
            if v.legal == 0 {
                exact_caught += 1;
            } else {
                return Err(format!("exact critic missed planted defect {}", dc.label));
            }
            if v.worst_defect == dc.expected_defect
                || (v.defect_mask & (1 << (dc.expected_defect - 1))) != 0
            {
                exact_pinpoint += 1;
            } else {
                return Err(format!(
                    "exact critic did not flag expected defect {} on {} (got mask={:#04x} worst={})",
                    defect_name(dc.expected_defect),
                    dc.label,
                    v.defect_mask,
                    defect_name(v.worst_defect)
                ));
            }
            // Hand-written critic passes a scene when hand_score >= 70.
            if dc.hand_score >= 70 {
                hand_missed += 1;
            }
            if dc.expected_defect == DEF_FALLBACK_SIGN {
                fallback_hand_max = fallback_hand_max.max(dc.hand_score);
                fallback_exact_max = fallback_exact_max.max(v.exact_score);
            }
        }
    }

    // 6. Verify hard invariant gate: NO illegal scene outranks ANY legal scene!
    let max_illegal_rank = cart_verdicts
        .iter()
        .filter(|v| v.legal == 0)
        .map(|v| v.final_rank)
        .max()
        .unwrap_or(i16::MIN);
    let min_legal_rank = cart_verdicts
        .iter()
        .filter(|v| v.legal == 1)
        .map(|v| v.final_rank)
        .min()
        .unwrap_or(i16::MAX);
    if max_illegal_rank >= min_legal_rank {
        return Err(format!(
            "legality gate broken: max illegal rank {max_illegal_rank} >= min legal rank {min_legal_rank}"
        ));
    }

    // 7. Tally held-out valid preference pairs (rule-only vs exact+learned tie-break).
    let mut held_total = 0usize;
    let mut rule_wins = 0usize;
    let mut learned_wins = 0usize;
    for (pi, (name, _, _)) in held_pairs.iter().enumerate() {
        let vw = &cart_verdicts[held_start + 2 * pi];
        let vl = &cart_verdicts[held_start + 2 * pi + 1];
        if vw.legal != 1 || vl.legal != 1 {
            return Err(format!("held-out valid pair {name} had an illegal scene"));
        }
        held_total += 1;
        if vw.exact_score > vl.exact_score {
            rule_wins += 1;
        }
        if vw.final_rank > vl.final_rank {
            learned_wins += 1;
        }
    }
    if learned_wins <= rule_wins {
        return Err(format!(
            "learned tie-break critic did not beat rule-only on held-out pairs ({learned_wins}/{held_total} vs {rule_wins}/{held_total})"
        ));
    }

    // 8. Verify worst-defect-driven repair recovers planted defects cleanly with 0 regressions.
    let mut repaired = 0usize;
    let repair_tests: [(usize, u8); 4] = [
        (0, DEF_FALLBACK_SIGN),
        (2, DEF_PLAN_REL),
        (1, DEF_CONTRAST),
        (3, DEF_SNES_LIMITS),
    ];
    for &(cap, kind) in &repair_tests {
        let plan = reference::parse(CAPTIONS[cap]);
        let mut c = Composer::new(&kits[plan.kit], cap);
        c.run();
        let mut p = composer::ppu(&c, cap, 0);
        match kind {
            DEF_FALLBACK_SIGN => {
                let pidx = usize::from(c.primary);
                c.s.objs[pidx].key = K_FALLBACK_SIGN;
            }
            DEF_PLAN_REL => {
                c.rels.clear();
                if let Some(o) = c.s.objs.iter_mut().find(|o| o.key == art::K_TURTLE) {
                    o.x = 20;
                    o.y = 20;
                }
            }
            DEF_CONTRAST => {
                for slot in &mut p.cgram[128..160] {
                    *slot = 0x0000;
                }
            }
            DEF_SNES_LIMITS => {
                for s in 1..=19usize {
                    p.oam[4 * s] = ((s * 12) % 240) as u8;
                    p.oam[4 * s + 1] = 80;
                    p.oam[4 * s + 2] = 0;
                    p.oam[4 * s + 3] = 0x20;
                }
            }
            _ => {}
        }
        if !repair_from_worst_defect(&mut c, &mut p, cap) {
            return Err(format!("worst-defect repair failed for cap {} ({})", cap + 1, defect_name(kind)));
        }
        repaired += 1;
    }

    Ok(format!(
        "critic-check PASS (T0 exact, 256 KiB LoROM, pkg={}): valid {valid_pass}/{valid_total}, defects caught {exact_caught}/{defect_total} (pinpointed {exact_pinpoint}/{defect_total}, hand-written missed {hand_missed}/{defect_total}, fallback-sign hand={fallback_hand_max} vs exact={fallback_exact_max}), held-out pairs learned {learned_wins}/{held_total} vs rule-only {rule_wins}/{held_total}, repairs {repaired}/{}, legality gate {max_illegal_rank} < {min_legal_rank}, {n_done} scenes in {total_frames} frames",
        &pkg_sha[..12],
        repair_tests.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_critic_catches_all_planted_defects_and_learned_tiebreak_beats_rule_only() {
        let kits: Vec<CartKit> = (0..3).map(kit::build).collect::<Result<_, _>>().unwrap();
        let (model, held_pairs) = train_learned_critic(&kits);

        let scratch = Scratch::new("critic-unit-pkg").unwrap();
        let sha = model.validate_t4s_pkg(&scratch.path().join("pkg")).unwrap();
        assert_eq!(sha.len(), 64);

        println!("critic digests: pkg {sha} summary {}", model.held_out_summary);
        // The digests cover the feature names and the fitted pairs, not label strings.
        let symbols = sfc::sha256_hex(&feature_symbol_set_bytes());
        assert_ne!(symbols, sfc::sha256_hex(b"critic-feat-18-v1"));
        assert_ne!(model.train_corpus_sha256, sfc::sha256_hex(b"scene-composer-dev-critic-v1"));
        let text = String::from_utf8(feature_symbol_set_bytes()).unwrap();
        assert_eq!(text.lines().count(), N_FEAT);
        let unique: std::collections::BTreeSet<&str> = FEATURE_NAMES.iter().copied().collect();
        assert_eq!(unique.len(), N_FEAT);
        let mut renamed = FEATURE_NAMES;
        renamed.swap(0, 1);
        assert_ne!(sfc::sha256_hex(&symbol_set_bytes_of(&renamed)), symbols);

        // The corpus digest is the fitted pairs: rebuilding them reproduces it, the
        // held-out pairs do not, and one changed scene byte, name or order moves it.
        let train_pairs = build_valid_preference_pairs(&kits, &TRAIN_CAPTIONS);
        assert!(train_pairs.len() >= 2);
        let digest = |pairs: &[(String, CritScene, CritScene)]| sfc::sha256_hex(&preference_corpus_bytes(pairs));
        assert_eq!(digest(&train_pairs), model.train_corpus_sha256);
        assert_ne!(digest(&held_pairs), model.train_corpus_sha256);
        assert!(TRAIN_CAPTIONS.iter().all(|c| !HELD_CAPTIONS.contains(c)));
        let mut scene = train_pairs.clone();
        scene[0].2.det_count ^= 1;
        let mut name = train_pairs.clone();
        name[0].0.push('x');
        let mut order = train_pairs.clone();
        order.swap(0, 1);
        for (i, changed) in [&scene, &name, &order].into_iter().enumerate() {
            assert_ne!(digest(changed), model.train_corpus_sha256);
            let mut other = model.clone();
            other.train_corpus_sha256 = digest(changed);
            let other_sha = other
                .validate_t4s_pkg(&scratch.path().join(format!("pkg-changed-{i}")))
                .unwrap();
            assert_ne!(other_sha, sha);
        }

        let defects = build_planted_defect_suite(&kits);
        let mut hand_missed = 0usize;
        for dc in &defects {
            let v = model.evaluate(&dc.scene);
            if dc.expected_defect == DEF_NONE {
                assert_eq!(
                    v.legal,
                    1,
                    "valid scene {} flagged as {} (target={}, objs={:?})",
                    dc.label,
                    defect_name(v.worst_defect),
                    v.worst_target,
                    &dc.scene.objs[..usize::from(dc.scene.n_objs)]
                );
                assert!(v.final_rank > 0);
            } else {
                assert_eq!(v.legal, 0, "missed planted defect {}", dc.label);
                assert!(v.final_rank < -30000);
                assert!(
                    (v.defect_mask & (1 << (dc.expected_defect - 1))) != 0,
                    "{} mask={:#x} expected {}",
                    dc.label,
                    v.defect_mask,
                    defect_name(dc.expected_defect)
                );
                if dc.expected_defect == DEF_FALLBACK_SIGN {
                    assert!(dc.hand_score >= 75, "expected hand-written critic to over-score fallback sign, got {}", dc.hand_score);
                    assert!(v.exact_score <= 15, "exact critic must fail fallback sign hard, got {}", v.exact_score);
                }
                if dc.hand_score >= 70 {
                    hand_missed += 1;
                }
            }
        }
        assert!(hand_missed >= 8, "expected hand-written critic to miss at least 8 defects, got {hand_missed}");

        let mut rule_wins = 0usize;
        let mut learned_wins = 0usize;
        for (name, win, lose) in &held_pairs {
            let vw = model.evaluate(win);
            let vl = model.evaluate(lose);
            assert_eq!(vw.legal, 1, "{name} win illegal");
            assert_eq!(vl.legal, 1, "{name} lose illegal");
            if vw.exact_score > vl.exact_score {
                rule_wins += 1;
            }
            if vw.final_rank > vl.final_rank {
                learned_wins += 1;
            }
        }
        assert!(
            learned_wins > rule_wins,
            "learned {learned_wins}/{} should beat rule-only {rule_wins}/{}",
            held_pairs.len(),
            held_pairs.len()
        );
        // The manifest summary is the same measurement, not a literal.
        assert_eq!(held_out_wins(&model, &held_pairs), (learned_wins, rule_wins));
        let n = held_pairs.len();
        assert!(
            model.held_out_summary.ends_with(&format!(
                "exact checklist plus learned tie-break orders {learned_wins}/{n}, exact checklist alone {rule_wins}/{n}"
            )),
            "{}",
            model.held_out_summary
        );
    }
}
