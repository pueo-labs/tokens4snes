//! Wave 17B (#141 native 65816 Pure-Tool Kernels & #14 Super Agent Studio):
//! - `check_tool_kernels`: verifies native 65816 `src/bench_tool_kernels.s` (add, sub, mul,
//!   div, convert, and unbiased LFSR dice including `$97FF -> $FFFF` rejected draw and
//!   boundary/zero-div/zero-rng rejections) at T0 against `tool_wire::CatalogCall` on both
//!   Snes9x 1.63 and Mesen-S.
//! - `build_studio_rom` / `build_target`: builds playable 32 KiB SlowROM LoROM Super Agent
//!   Studio (`examples/agent_studio/studio.s`, `build --target agent-studio`).
//! - `check`: dual-core `studio-check --core <libretro.so>` verifying:
//!   1. All 16 native 65816 tool-kernel vectors at T0 (exact res, rem, err, out_rng).
//!   2. Super Agent Studio controller replay across all 4 tabs (`SCENE`, `SKILLS`, `CONTEXT`,
//!      `BENCH`): grounded lore lookup (`SRC 1`), missing-source refusal (`FOGHORN`), `B`
//!      cancel with zero side effects, `MODEL OFF` (`SELECT`) identical safety/grounding,
//!      legal `CALC_MUL(37, 12) = 444`, fail-closed rejection of `OUT_OF_CATALOG` and
//!      `SRAM_WRITE`, 256-pos context budget tracking, and on-cart H/V scanline Wave 1 MAC
//!      benchmark across PPU `$211B`, S-CPU `$4202`, and software shift-add!
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::tool_wire::{AssistantState, CatalogCall};
use crate::{emu, flag_path, rombuild, scene_tiles, sfc};
use std::fs;
use std::path::Path;

const KERNEL_MARKER: &[u8] = b"T4S-TOOL-KERNELS\0";
const STUDIO_FONT_MARKER: &[u8] = b"T4S-AGENT-STUDIO-FONT\0";
const CANARY_VAL: u16 = 0xac35;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_DOWN: u16 = 1 << 5;
const BTN_A: u16 = 1 << 8;
const BTN_R: u16 = 1 << 11;

const BENCH_A: [u8; 32] = [
    3, 7, 11, 5, 9, 13, 2, 8, 6, 14, 4, 12, 1, 15, 10, 16,
    5, 9, 3, 11, 7, 15, 4, 12, 8, 2, 14, 6, 13, 1, 16, 10,
];
const BENCH_B: [u8; 32] = [
    4, 6, 8, 10, 12, 3, 5, 7, 9, 11, 13, 2, 14, 6, 8, 4,
    7, 5, 9, 3, 11, 8, 6, 4, 10, 12, 2, 14, 5, 9, 7, 3,
];

fn expected_bench_sum() -> u16 {
    let one: u32 = BENCH_A
        .iter()
        .zip(&BENCH_B)
        .map(|(&a, &b)| u32::from(a) * u32::from(b))
        .sum();
    (one * 8) as u16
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
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0], // ':' (37)
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0], // '-' (38)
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
    out
}

/// 16 deterministic tool-kernel T0 vectors (`[op, a, b, rng]`), covering valid endpoints,
/// rejected LFSR dice draw (`$97FF -> $FFFF`), and invalid boundary/zero-div/zero-rng calls!
fn tool_kernel_vectors() -> [(u16, u16, u16, u16); 16] {
    [
        (0, 1234, 5678, 0xace1),  // 0: ADD ok
        (0, 65535, 1, 0xace1),    // 1: ADD overflow -> err
        (1, 500, 123, 0xace1),    // 2: SUB ok
        (1, 10, 20, 0xace1),      // 3: SUB underflow -> err
        (2, 37, 12, 0xace1),      // 4: MUL ok (444)
        (2, 99, 99, 0xace1),      // 5: MUL max ok (9801)
        (2, 100, 2, 0xace1),      // 6: MUL >99 -> err
        (3, 1000, 7, 0xace1),     // 7: DIV ok (142 R 6)
        (3, 42, 0, 0xace1),       // 8: DIV by zero -> err
        (4, 5, 0, 0xace1),        // 9: CONV 5m -> 500 cm
        (4, 600, 0, 0xace1),      // 10: CONV max 600m -> 60000 cm
        (4, 601, 0, 0xace1),      // 11: CONV >600 -> err
        (5, 2, 6, 0x0001),        // 12: DICE 2d6 seed 1 -> 12, rng $5A00 (#188 witness!)
        (5, 3, 20, 0xace1),       // 13: DICE 3d20 seed $ACE1 -> 24, rng $389C (#188 witness!)
        (5, 1, 6, 0x97ff),        // 14: DICE rejected-draw witness ($97FF -> $FFFF skipped!)
        (5, 2, 6, 0x0000),        // 15: DICE rng==0 -> err
    ]
}

fn ref_exec_vector(op: u16, a: u16, b: u16, rng: u16) -> (u16, u16, u16, u16) {
    let mut st = AssistantState::seeded_default();
    st.rng = rng;
    match op {
        0 => match (CatalogCall::CalcAdd { a, b }).execute(&mut st, true) {
            Ok(_) => (0, a + b, 0, st.rng),
            Err(_) => (1, 0, 0, rng),
        },
        1 => match (CatalogCall::CalcSub { a, b }).execute(&mut st, true) {
            Ok(_) => (0, a - b, 0, st.rng),
            Err(_) => (1, 0, 0, rng),
        },
        2 => match (CatalogCall::CalcMul { a, b }).execute(&mut st, true) {
            Ok(_) => (0, a * b, 0, st.rng),
            Err(_) => (1, 0, 0, rng),
        },
        3 => match (CatalogCall::CalcDiv { a, b }).execute(&mut st, true) {
            Ok(_) => (0, a / b, a % b, st.rng),
            Err(_) => (1, 0, 0, rng),
        },
        4 => match (CatalogCall::ConvMCm { metres: a }).execute(&mut st, true) {
            Ok(_) => (0, a * 100, 0, st.rng),
            Err(_) => (1, 0, 0, rng),
        },
        5 => match (CatalogCall::Dice { count: a, sides: b }).execute(&mut st, true) {
            Ok(s) => (0, s.parse::<u16>().unwrap_or(0), 0, st.rng),
            Err(_) => (1, 0, 0, rng),
        },
        _ => (1, 0, 0, rng),
    }
}

fn build_tool_kernels_rom(repo: &Path, vecs: &[(u16, u16, u16, u16)]) -> Result<Vec<u8>, String> {
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_tool_kernels.s",
        &[],
        KERNEL_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(KERNEL_MARKER.len())
        .position(|w| w == KERNEL_MARKER)
        .ok_or("missing T4S-TOOL-KERNELS marker")?;
    let mut off = at + KERNEL_MARKER.len();
    rom[off..off + 2].copy_from_slice(&(vecs.len() as u16).to_le_bytes());
    off += 2;
    for &(op, a, b, rng) in vecs {
        rom[off..off + 2].copy_from_slice(&op.to_le_bytes());
        rom[off + 2..off + 4].copy_from_slice(&a.to_le_bytes());
        rom[off + 4..off + 6].copy_from_slice(&b.to_le_bytes());
        rom[off + 6..off + 8].copy_from_slice(&rng.to_le_bytes());
        off += 8;
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

fn check_tool_kernels(repo: &Path, core: &Path) -> Result<String, String> {
    let vecs = tool_kernel_vectors();
    let rom = build_tool_kernels_rom(repo, &vecs)?;

    let run = emu::drive(core, &rom, Some((0x0200, 1)), 20, false, None)?;
    let w = run.wram_prefix(0x0400)?;
    if u16::from_le_bytes([w[0x01b0], w[0x01b1]]) != CANARY_VAL {
        return Err("bench_tool_kernels stack canary corrupted".into());
    }
    for (vi, &(op, a, b, rng)) in vecs.iter().enumerate() {
        let want = ref_exec_vector(op, a, b, rng);
        let base = 0x0300 + vi * 16;
        let got = (
            u16::from_le_bytes([w[base], w[base + 1]]),
            u16::from_le_bytes([w[base + 2], w[base + 3]]),
            u16::from_le_bytes([w[base + 4], w[base + 5]]),
            u16::from_le_bytes([w[base + 6], w[base + 7]]),
        );
        if got != want {
            return Err(format!(
                "tool kernel vector {vi} (op={op} a={a} b={b} rng=${rng:04x}) mismatch: got {got:?} vs want {want:?}"
            ));
        }
    }
    Ok(format!(
        "tool-kernels {} OK (16/16 T0 exact: add/sub/mul/div/conv/LFSR-dice incl. $97FF reject + 5 invalid traps)",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Build playable Super Agent Studio ROM (`examples/agent_studio/studio.s`, 32 KiB SlowROM LoROM).
pub(crate) fn build_studio_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("agent-studio-build")?;
    let obj = temp.path().join("studio.o");
    let linked = temp.path().join("studio.sfc");
    let src = repo.join("examples/agent_studio/studio.s");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/lorom32.cfg");

    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("src path not UTF-8")?,
            "-o",
            obj.to_str().ok_or("obj path not UTF-8")?,
            src.to_str().ok_or("src path not UTF-8")?,
        ],
    )?;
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
    let mut rom = fs::read(&linked).map_err(|e| format!("read studio.sfc: {e}"))?;
    let at = rom
        .windows(STUDIO_FONT_MARKER.len())
        .position(|w| w == STUDIO_FONT_MARKER)
        .ok_or("missing T4S-AGENT-STUDIO-FONT marker")?;
    let font = build_font_2bpp();
    let fbase = at + STUDIO_FONT_MARKER.len();
    rom[fbase..fbase + font.len()].copy_from_slice(&font);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let force = args.iter().any(|a| a == "--force");
    let rom = build_studio_rom(repo)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} (LoROM 32 KiB, {}, 4 tabs: Scene/Skills/Context/Wave-1 Bench)",
        out.display(),
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Dual-core check `studio-check --core <libretro.so>`: verifies #141 T0 tool kernels
/// and #14 Super Agent Studio across all 4 tabs on both Snes9x 1.63 and Mesen-S!
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("studio-check requires --core <libretro.so>")?;
    let kern_msg = check_tool_kernels(repo, &core)?;

    let rom = build_studio_rom(repo)?;
    // Scripted pad journey across all 4 tabs:
    // 1. Tab 0 (SCENE): A -> grounded SRC 1 lookup; DOWN x3 -> missing FOGHORN -> A refuses;
    //    B cancels; SELECT -> MODEL OFF -> DOWN (wraps to 0=LAMP) -> A grounded in MODEL OFF!
    // 2. R -> Tab 1 (SKILLS): DOWN -> skill 1 (CALC_MUL) -> A computes 37*12=444;
    //    DOWN -> skill 2 (OUT_OF_CATALOG) -> A refuses; DOWN -> skill 3 (SRAM_WRITE) -> A refuses!
    // 3. R -> Tab 2 (CONTEXT); R -> Tab 3 (BENCH): A runs Wave 1 MAC benchmark (PPU/CPU/SW)!
    let seq: &[u16] = &[
        BTN_A,      // 0: Scene lookup LAMP -> SRC 1 (allowed=1)
        BTN_DOWN,   // 1: req 1
        BTN_DOWN,   // 2: req 2
        BTN_DOWN,   // 3: req 3 (FOGHORN missing)
        BTN_A,      // 4: lookup missing -> refused (refused=1)
        BTN_B,      // 5: cancel (cancel=1)
        BTN_SELECT, // 6: toggle MODEL OFF
        BTN_DOWN,   // 7: wrap to req 0 (LAMP)
        BTN_A,      // 8: grounded lookup in MODEL OFF! (allowed=2)
        BTN_R,      // 9: Tab 1 (SKILLS)
        BTN_DOWN,   // 10: skill 1 (CALC_MUL)
        BTN_A,      // 11: execute CALC_MUL -> 444 (allowed=3)
        BTN_DOWN,   // 12: skill 2 (OUT_OF_CATALOG)
        BTN_A,      // 13: refuse (refused=2)
        BTN_DOWN,   // 14: skill 3 (SRAM_WRITE)
        BTN_A,      // 15: refuse (refused=3)
        BTN_R,      // 16: Tab 2 (CONTEXT)
        BTN_R,      // 17: Tab 3 (BENCH)
        BTN_A,      // 18: run Wave 1 per-MAC H/V scanline benchmark!
    ];
    let run = emu::drive_pad(&core, &rom, None, 120, |f| {
        if f >= 8 && (f - 8).is_multiple_of(4) {
            let idx = ((f - 8) / 4) as usize;
            if idx < seq.len() {
                return seq[idx];
            }
        }
        0
    })?;
    let w = run.wram_prefix(0x0280)?;
    let canary = u16::from_le_bytes([w[0x01b0], w[0x01b1]]);
    let ctx_used = u16::from_le_bytes([w[0x0208], w[0x0209]]);
    let ctx_budget = u16::from_le_bytes([w[0x020a], w[0x020b]]);
    let calc_res = u16::from_le_bytes([w[0x0212], w[0x0213]]);
    let ppu_sum = u16::from_le_bytes([w[0x0216], w[0x0217]]);
    let ppu_lines = u16::from_le_bytes([w[0x0218], w[0x0219]]);
    let cpu_sum = u16::from_le_bytes([w[0x021a], w[0x021b]]);
    let cpu_lines = u16::from_le_bytes([w[0x021c], w[0x021d]]);
    let sw_sum = u16::from_le_bytes([w[0x021e], w[0x021f]]);
    let sw_lines = u16::from_le_bytes([w[0x0220], w[0x0221]]);
    let want_sum = expected_bench_sum();

    if canary != CANARY_VAL
        || w[0x0200] != 1
        || w[0x0201] != 3
        || w[0x0202] != 0 // MODEL OFF verified
        || w[0x0205] != 1 // last scene lookup grounded
        || w[0x0206] != 1 // retained SRC 1
        || ctx_budget != 256
        || ctx_used != 60 // 24 + 3*12
        || w[0x020e] != 1 // cancel_cnt
        || w[0x020f] != 3 // 3 refused calls (missing source + out-of-catalog + SRAM_WRITE)
        || w[0x0210] != 3 // 3 allowed calls (LAMP ON, LAMP OFF, CALC_MUL)
        || calc_res != 444
        || w[0x0214] != 1 // bench_done
        || ppu_sum != want_sum
        || cpu_sum != want_sum
        || sw_sum != want_sum
        || ppu_lines == 0
        || cpu_lines == 0
        || sw_lines <= ppu_lines
    {
        return Err(format!(
            "studio-check failed: tab={} model={} allow={} ref={} can={} calc={calc_res} bench={} sums=({ppu_sum},{cpu_sum},{sw_sum} want {want_sum}) lines=({ppu_lines},{cpu_lines},{sw_lines})",
            w[0x0201], w[0x0202], w[0x0210], w[0x020f], w[0x020e], w[0x0214]
        ));
    }

    Ok(format!(
        "{kern_msg} | studio {} OK (4 tabs, MODEL ON/OFF grounded SRC 1, 3/3 invalid/disallowed calls refused, CALC_MUL=444, ctx {ctx_used}/{ctx_budget}, 256-MAC sum={want_sum} emu scanlines PPU={ppu_lines} CPU={cpu_lines} SW={sw_lines})",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Labelled SHA-256 digests of the two cartridges `studio-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let kernels = build_tool_kernels_rom(repo, &tool_kernel_vectors())?;
    Ok(vec![
        ("bench_tool_kernels".to_string(), sfc::sha256_hex(&kernels)),
        ("agent-studio".to_string(), sfc::sha256_hex(&build_studio_rom(repo)?)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_kernel_reference_vectors_match_known_witnesses() {
        // #188 exact dice witnesses
        assert_eq!(ref_exec_vector(5, 2, 6, 0x0001), (0, 12, 0, 0x5a00));
        assert_eq!(ref_exec_vector(5, 3, 20, 0xace1), (0, 24, 0, 0x389c));
        assert_eq!(ref_exec_vector(2, 37, 12, 0xace1), (0, 444, 0, 0xace1));
        assert_eq!(ref_exec_vector(3, 42, 0, 0xace1), (1, 0, 0, 0xace1));
        assert!(expected_bench_sum() > 0);
    }
}
