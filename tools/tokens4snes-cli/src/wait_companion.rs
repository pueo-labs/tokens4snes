//! Reusable 65816 Wait Companion (#97) + Relocatable Direct-Page DMA Kit (#15) verifier.
//!
//! Builds TWO 32 KiB SlowROM LoROM cartridges from `src/bench_wait_companion.s`:
//! - `COMPANION_OFF`: `story_runtime.inc` on relocated direct page `D=$1200`, no companion OAM/BG3 DMA
//! - `COMPANION_ON`: adds `src/wait_companion.inc` (4bpp 16x32 metasprite OAM DMA + BG3 status row inside VBlank NMI + real model-step hooks)
//!
//! Verified on both Snes9x 1.63 and Mesen-S (`kit-companion-check --core <libretro.so>`):
//! 1) Identical 8-token T2 output and CRC-16 between COMPANION_OFF and COMPANION_ON
//! 2) Measured VBlank NMI peak scanlines (`OPVCT`) and token-time frame cost
//! 3) All 10 companion poses captured in `WC_TRACE_BUF` (including live `L` poke and `B` cancel)
//! 4) Live `B`-cancel during Turn 2 returns zero stale fragment bytes and leaves Turn 1 intact.

use crate::{emu, flag_path, rombuild, sfc};
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-WAIT-COMPANION\0";
const CANARY_VAL: u16 = 0xac35;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_L: u16 = 1 << 10;

// WRAM status block
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_COMP_ON: usize = 0x0201;
const W_TURN1_DONE: usize = 0x0202;
const W_TURN2_CANC: usize = 0x0203;
const W_TOK_COUNT: usize = 0x0205;
const W_STALE_FRAG: usize = 0x0206;
const W_NMI_PEAK: usize = 0x0207;
const W_ELAPSED_F: usize = 0x020c;
const W_TOK_CRC: usize = 0x020e;
const W_TOKS_OUT: usize = 0x0230;
const W_FRAG_DMA_OK: usize = 0x0240;

// Relocated kit direct page $1200 + wait_companion offsets ($20..$29)
const WC_DP_BASE: usize = 0x1200;
const WC_TRACE_POS: usize = WC_DP_BASE + 0x23;
const WC_POKE_CNT: usize = WC_DP_BASE + 0x24;
const WC_DMA_CNT: usize = WC_DP_BASE + 0x26;
const WC_SEEN_MASK: usize = WC_DP_BASE + 0x28;
const WC_TRACE_BUF: usize = 0x1700;

/// Exact Rust integer reference for the 8-token 5-layer generator in `src/bench_wait_companion.s`.
pub(crate) fn expected_tokens() -> [u16; 8] {
    let mut state = 0x1993u16;
    let mut out = [0u16; 8];
    for (gen_idx, slot) in out.iter_mut().enumerate() {
        for layer in 1u16..=5 {
            for _ in 0..64 {
                state = (((state << 2) ^ state).wrapping_add(0x0137)) ^ (gen_idx as u16);
            }
            state = state.wrapping_add(layer);
        }
        *slot = state & 0x01ff;
    }
    out
}

fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

pub(crate) fn expected_crc() -> u16 {
    let toks = expected_tokens();
    let mut buf = [0u8; 16];
    for (i, &t) in toks.iter().enumerate() {
        buf[i * 2..i * 2 + 2].copy_from_slice(&t.to_le_bytes());
    }
    crc16_ccitt(&buf)
}

fn build_rom(repo: &Path, companion_on: bool) -> Result<Vec<u8>, String> {
    let defs: &[&str] = if companion_on { &["COMPANION_ON"] } else { &[] };
    let mut rom = rombuild::diagnostic(repo, "bench_wait_companion.s", defs, MARKER)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

fn pad_script(f: u32) -> u16 {
    // Turn 1 takes ~8 * 7 = 56 frames (frames 2..58).
    // Poke companion with L at frame 12 during Turn 1; press B at frame 64..78 during Turn 2!
    if (10..=16).contains(&f) {
        BTN_L
    } else if (62..=78).contains(&f) {
        BTN_B
    } else {
        0
    }
}

/// Dual-core check `kit-companion-check --core <libretro.so>`: verifies #97 and #15.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("kit-companion-check requires --core <libretro.so>")?;
    let rom_off = build_rom(repo, false)?;
    let rom_on = build_rom(repo, true)?;
    let want_toks = expected_tokens();
    let want_crc = expected_crc();

    let run_off = emu::drive_pad(&core, &rom_off, None, 95, pad_script)?;
    let run_on = emu::drive_pad(&core, &rom_on, None, 95, pad_script)?;

    let w_off = run_off.wram_prefix(0x1800)?;
    let w_on = run_on.wram_prefix(0x1800)?;

    for (label, w, expect_on) in [("OFF", w_off, 0u8), ("ON", w_on, 1u8)] {
        let canary = u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]);
        let crc = u16::from_le_bytes([w[W_TOK_CRC], w[W_TOK_CRC + 1]]);
        if canary != CANARY_VAL
            || w[W_READY] != 1
            || w[W_COMP_ON] != expect_on
            || w[W_TURN1_DONE] != 1
            || w[W_TURN2_CANC] != 1
            || w[W_TOK_COUNT] != 8
            || w[W_STALE_FRAG] != 0
            || w[W_FRAG_DMA_OK] != 8
            || crc != want_crc
        {
            return Err(format!(
                "Wait Companion {label} failed: ready={} comp={} t1={} t2c={} toks={} stale={} dma={} crc=${crc:04x} want ${want_crc:04x}",
                w[W_READY],
                w[W_COMP_ON],
                w[W_TURN1_DONE],
                w[W_TURN2_CANC],
                w[W_TOK_COUNT],
                w[W_STALE_FRAG],
                w[W_FRAG_DMA_OK]
            ));
        }
        for (i, &want) in want_toks.iter().enumerate() {
            let got = u16::from_le_bytes([w[W_TOKS_OUT + i * 2], w[W_TOKS_OUT + i * 2 + 1]]);
            if got != want {
                return Err(format!(
                    "Wait Companion {label} token[{i}] mismatch: got {got} want {want}"
                ));
            }
        }
    }

    let frames_off = u16::from_le_bytes([w_off[W_ELAPSED_F], w_off[W_ELAPSED_F + 1]]);
    let frames_on = u16::from_le_bytes([w_on[W_ELAPSED_F], w_on[W_ELAPSED_F + 1]]);
    let nmi_peak_off = w_off[W_NMI_PEAK];
    let nmi_peak_on = w_on[W_NMI_PEAK];
    let seen_mask = u16::from_le_bytes([w_on[WC_SEEN_MASK], w_on[WC_SEEN_MASK + 1]]);
    let dma_cnt = u16::from_le_bytes([w_on[WC_DMA_CNT], w_on[WC_DMA_CNT + 1]]);
    let poke_cnt = w_on[WC_POKE_CNT];
    let trace_pos = w_on[WC_TRACE_POS];

    // All 10 poses (bits 0..9 = $03FF): IDLE, L1..L5, SAMPLE, COMMIT, POKE, CANCEL!
    if seen_mask != 0x03ff || poke_cnt != 1 || dma_cnt < 40 || trace_pos < 50 {
        return Err(format!(
            "Wait Companion ON coverage incomplete: seen=${seen_mask:04x} (want $03ff) poke={poke_cnt} dma={dma_cnt} trace={trace_pos}"
        ));
    }
    if nmi_peak_on > 16 {
        return Err(format!(
            "Wait Companion ON VBlank NMI peak {nmi_peak_on} scanlines exceeded budget (<= 16)"
        ));
    }
    if frames_on > frames_off + 2 {
        return Err(format!(
            "Wait Companion ON token frame overhead too large: on={frames_on}f vs off={frames_off}f"
        ));
    }
    // Verify trace entry 0 is IDLE(0) and entry 1 is L1/5(1)
    if w_on[WC_TRACE_BUF] != 0 || w_on[WC_TRACE_BUF + 4] != 1 {
        return Err(format!(
            "Wait Companion trace ordering invalid: e0={} e1={}",
            w_on[WC_TRACE_BUF],
            w_on[WC_TRACE_BUF + 4]
        ));
    }

    Ok(format!(
        "kit-companion-check OFF:{} ON:{} OK (D=$1200 T2 exact CRC ${want_crc:04x}, 8/8 DMA frags, B-cancel stale=0, poses=$03ff [10/10], poke={poke_cnt}, dma={dma_cnt}, NMI peak={nmi_peak_off}/{nmi_peak_on} sl, frames={frames_off}/{frames_on})",
        &sfc::sha256_hex(&rom_off)[..12],
        &sfc::sha256_hex(&rom_on)[..12],
    ))
}

/// Labelled SHA-256 digests of the two cartridges `kit-companion-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![
        ("companion OFF".to_string(), sfc::sha256_hex(&build_rom(repo, false)?)),
        ("companion ON".to_string(), sfc::sha256_hex(&build_rom(repo, true)?)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_companion_expected_tokens_are_in_tok512_range() {
        let toks = expected_tokens();
        assert!(toks.iter().all(|&t| t < 512));
        assert_ne!(expected_crc(), 0);
    }
}
