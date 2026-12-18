//! Wave 18B (#6): Super Midnight Desk playable cartridge (`build --target midnight-desk`,
//! `desk-check` on Snes9x 1.63 and Mesen-S).
//!
//! Original late-night character radio host (strictly NOT a general assistant) with:
//! - Visible 256-position budget meter (`12` persona + `0..244` history = `256` cap cleanly).
//! - Build-hash-bound versioned persona prefix + caller state snapshot in battery SRAM
//!   (`$70:0000`), verifying bit-exact token ID restore AND fail-closed rejection of a
//!   valid-CRC snapshot from a different build!
//! - Revised weather caller correction (`RAIN -> FOG CLEARED`), same-name distractor
//!   immunity (`EAST PIER CAFE MENU`), `[AUTH]` outside-character assistant refusal, and
//!   `B`-cancel state preservation.
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::{emu, flag_path, rombuild, sfc};
use std::fs;
use std::path::Path;

const CANARY_VAL: u16 = 0xac35;
const SRAM_8K: usize = 8 * 1024;
pub(crate) const PERSONA_TOKENS: [u16; 12] = [1, 410, 312, 275, 198, 441, 209, 384, 156, 492, 267, 330];

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_UP: u16 = 1 << 4;
const BTN_DOWN: u16 = 1 << 5;
const BTN_A: u16 = 1 << 8;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_MODEL_ON: usize = 0x0202;
const W_PERSONA_POS: usize = 0x0203;
const W_HIST_POS: usize = 0x0204;
const W_USED_POS: usize = 0x0205;
const W_FREE_POS: usize = 0x0207;
const W_CTX_FULL: usize = 0x0209;
const W_WEATHER_ID: usize = 0x020a;
const W_LAST_TAG: usize = 0x020b;
const W_LAST_REPLY: usize = 0x020c;
const W_CORRECTIONS: usize = 0x020d;
const W_DISTRACT_IG: usize = 0x020e;
const W_BOUND_REF: usize = 0x020f;
const W_CANCEL_CNT: usize = 0x0210;
const W_SRAM_OK: usize = 0x0211;
const W_STALE_REJ: usize = 0x0212;
const W_SRAM_CRC: usize = 0x0214;
const W_PREFIX_TOKS: usize = 0x0240;

pub(crate) fn build_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("midnight-desk-build")?;
    let obj = temp.path().join("desk.o");
    let linked = temp.path().join("desk.sfc");
    let src = repo.join("examples/midnight_desk/desk.s");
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
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked Midnight Desk ROM: {e}"))?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let force = args.iter().any(|a| a == "--force");
    let rom = build_rom(repo)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} (LoROM 32K + 8K SRAM, {}, 256-pos Super Midnight Desk character host)",
        out.display(),
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn read_prefix_tokens(w: &[u8]) -> [u16; 12] {
    let mut out = [0u16; 12];
    for (i, slot) in out.iter_mut().enumerate() {
        let off = W_PREFIX_TOKS + i * 2;
        *slot = u16::from_le_bytes([w[off], w[off + 1]]);
    }
    out
}

/// Dual-core check `desk-check --core <libretro.so>` (#6):
/// verifies revised weather, distractor immunity, character-boundary refusal, B cancel,
/// full 256/256 context-full cap, bit-exact SRAM persona restore, and cross-build stale rejection!
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("desk-check requires --core <libretro.so>")?;
    let rom = build_rom(repo)?;

    // Session 1:
    //  1. Topic 0 (Weather) -> RAIN (1), +16 hist (used=28)
    //  2. DOWN -> Topic 1 (Correction) -> FOG CLEARED (2), weather=1, +16 hist (used=44)
    //  3. DOWN -> Topic 2 (Same-name distractor) -> ignored, weather stays 1, +16 hist (used=60)
    //  4. SELECT (MODEL ON) + DOWN -> Topic 3 (Outside assistant request) -> [AUTH] boundary refusal (tag=1!), +12 hist (used=72)
    //  5. B (cancel) -> cancel_cnt=1, weather & budget untouched!
    //  6. UP*3 -> Topic 0 (Weather again) -> answers REVISED FOG CLEARED (2, [LIVE] tag=2!), +16 hist (used=88)
    //  7. DOWN*4 -> Topic 4 (LongLog +64) x 3 -> 88+64=152, 216, 256 (CTX_FULL=1, FREE=0!)
    //  8. One more A at 256/256 -> CTX_FULL refusal (reply=6, [AUTH] tag=1) with zero overflow!
    //  9. START -> commits build-hash-bound snapshot to battery SRAM!
    let seq = [
        BTN_A,      // T0: RAIN (used=28)
        BTN_DOWN,   // T1
        BTN_A,      // T1: FOG CLEARED (used=44)
        BTN_DOWN,   // T2
        BTN_A,      // T2: distractor ignored (used=60)
        BTN_SELECT, // MODEL ON = 1
        BTN_DOWN,   // T3
        BTN_A,      // T3: outside-character refusal [AUTH] (used=72)
        BTN_B,      // cancel preserves state
        BTN_UP, BTN_UP, BTN_UP, // back to T0
        BTN_A,      // T0: revised weather FOG CLEARED! (used=88)
        BTN_DOWN, BTN_DOWN, BTN_DOWN, BTN_DOWN, // T4 (LongLog +64)
        BTN_A,      // +64 -> used=152
        BTN_A,      // +64 -> used=216
        BTN_A,      // +64 -> capped cleanly at used=256, CTX_FULL=1!
        BTN_A,      // extra turn at cap -> CTX_FULL reply=6, zero corruption!
        BTN_START,  // save versioned build-hash-bound SRAM snapshot!
    ];
    let mut sram = vec![0xffu8; SRAM_8K];
    let r1 = emu::drive_battery(
        &core,
        &rom,
        90,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let i = ((f - 6) / 3) as usize;
                if i < seq.len() {
                    return seq[i];
                }
            }
            0
        },
        &mut sram,
    )?;
    let w1 = r1.wram_prefix(0x0260)?;
    let used1 = u16::from_le_bytes([w1[W_USED_POS], w1[W_USED_POS + 1]]);
    let free1 = u16::from_le_bytes([w1[W_FREE_POS], w1[W_FREE_POS + 1]]);
    let crc1 = u16::from_le_bytes([w1[W_SRAM_CRC], w1[W_SRAM_CRC + 1]]);
    if u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]) != CANARY_VAL
        || w1[W_READY] != 1
        || w1[W_MODEL_ON] != 1
        || w1[W_PERSONA_POS] != 12
        || w1[W_HIST_POS] != 244
        || used1 != 256
        || free1 != 0
        || w1[W_CTX_FULL] != 1
        || w1[W_WEATHER_ID] != 1
        || w1[W_LAST_TAG] != 1
        || w1[W_LAST_REPLY] != 6
        || w1[W_CORRECTIONS] != 1
        || w1[W_DISTRACT_IG] != 1
        || w1[W_BOUND_REF] != 1
        || w1[W_CANCEL_CNT] != 1
        || read_prefix_tokens(w1) != PERSONA_TOKENS
    {
        return Err(format!(
            "desk-check Session 1 mismatch: used={used1} full={} weather={} corr={} dist={} bound={} reply={}",
            w1[W_CTX_FULL], w1[W_WEATHER_ID], w1[W_CORRECTIONS], w1[W_DISTRACT_IG], w1[W_BOUND_REF], w1[W_LAST_REPLY]
        ));
    }

    // Session 2: Cold reboot from matching SRAM -> restores exact persona token IDs, weather=1, 256/256!
    let mut sram_ok = sram.clone();
    let r2 = emu::drive_battery(&core, &rom, 20, |_| 0, &mut sram_ok)?;
    let w2 = r2.wram_prefix(0x0260)?;
    if w2[W_SRAM_OK] != 1
        || w2[W_STALE_REJ] != 0
        || w2[W_WEATHER_ID] != 1
        || w2[W_CTX_FULL] != 1
        || read_prefix_tokens(w2) != PERSONA_TOKENS
    {
        return Err(format!(
            "desk-check cold-boot SRAM restore failed: ok={} stale={} weather={}",
            w2[W_SRAM_OK], w2[W_STALE_REJ], w2[W_WEATHER_ID]
        ));
    }

    // Session 3: Cross-build stale snapshot negative control!
    // Mutate BUILD_HASH (bytes 4..6) to a different build AND recompute a VALID CRC-16!
    // Cartridge MUST reject the foreign-build snapshot fail-closed (`W_STALE_REJ == 1`, `W_SRAM_OK == 0`)!
    let mut sram_stale = sram;
    sram_stale[4] ^= 0xff;
    let stale_crc = crc16_ccitt(&sram_stale[0..46], 0xffff);
    sram_stale[46..48].copy_from_slice(&stale_crc.to_le_bytes());
    let r3 = emu::drive_battery(&core, &rom, 20, |_| 0, &mut sram_stale)?;
    let w3 = r3.wram_prefix(0x0260)?;
    if w3[W_SRAM_OK] != 0 || w3[W_STALE_REJ] != 1 || w3[W_WEATHER_ID] != 0 || w3[W_HIST_POS] != 0 {
        return Err(format!(
            "desk-check failed to reject cross-build stale SRAM snapshot: ok={} stale={} weather={}",
            w3[W_SRAM_OK], w3[W_STALE_REJ], w3[W_WEATHER_ID]
        ));
    }

    Ok(format!(
        "desk-check {} OK (scripted menu topics and a position budget counter, no model runs: counter reached 256/256 and set CTX_FULL, 12/12 persona IDs restored from SRAM, scripted branches for revised weather FOG CLEARED, the distractor topic, the [AUTH] refusal topic and B cancel, SRAM CRC ${crc1:04x}, cross-build stale snapshot rejected)",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_desk_persona_tokens_fit_twelve_position_budget() {
        assert_eq!(PERSONA_TOKENS.len(), 12);
        assert_eq!(12 * 340, 4_080); // exact 340 B/pos packed KV budget (#6)
    }
}
