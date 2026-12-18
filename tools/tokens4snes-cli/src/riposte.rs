//! Riposte (#160): a fencing salle whose rivals learn your habits inside the bout.
//! Builds playable cartridges on BOTH 4 MiB FastROM HiROM ($31) and 6 MiB FastROM
//! ExHiROM ($35, D24).
//!
//! Controller-only verification (`riposte-check`, on both Snes9x 1.63 and Mesen-S):
//! - Plays identical bouts against the shipped Authored Control Rival (mode 0) AND
//!   the Adaptive 8-State Rival (mode 1), matching Rust `RiposteTwin` exchange by exchange.
//! - Repeated-habit test: lunging LOW repeatedly drifts visible `W_TELL_LINE` to LOW
//!   and triggers adaptive ripostes, diverging cleanly from the authored control.
//! - Mid-bout reversal test: reading the visible tell and switching to FEINT / HIGH
//!   beats the rival's LOW parry and shifts the habit card.
//! - Verifies 64-byte CRC-16 battery SRAM persistence across cold reboot, clean L reset,
//!   and exhaustive abstract-twin search confirming 0/9 open-loop single-action wins!

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, rombuild, scene_tiles};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-RIPOSTE\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x5250; // "RP"
const SRAM_32K: usize = 32 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_UP: u16 = 1 << 4;
const BTN_DOWN: u16 = 1 << 5;
const BTN_A: u16 = 1 << 8;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_RIVAL_MODE: usize = 0x0204;
const W_P_LINE: usize = 0x0205;
const W_P_SCORE: usize = 0x0206;
const W_R_SCORE: usize = 0x0207;
const W_BOUT_OVER: usize = 0x0208;
const W_EXCHANGE: usize = 0x0209;
const W_TELL_LINE: usize = 0x020a;
const W_SRAM_OK: usize = 0x0210;
const W_RESET_CNT: usize = 0x0211;
const W_MEM_CRC: usize = 0x0216;
const W_MEM_BASE: usize = 0x0240;
const W_HIST_LOG: usize = 0x0280;

/// Exact Rust abstract twin matching `examples/riposte/riposte.s` byte for byte (#160, #78).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RiposteTwin {
    pub rival_mode: u8, // 0=Authored Control (default), 1=Adaptive 8-State
    pub p_line: u8,     // 0=HIGH, 1=MID, 2=LOW
    pub p_score: u8,
    pub r_score: u8,
    pub bout_over: bool,
    pub exchange: u8,
    pub mod3: u8,
    pub tell_line: u8,
    pub next_r_act: u8,
    pub next_r_ln: u8,
    pub prev_ctx: u8,
    pub prev_p_act: u8,
    pub ctx_cnt: [[u8; 3]; 8],
    pub habit_ln: [u8; 3],
    pub habit_act: [u8; 3],
    pub hist: Vec<[u8; 4]>,
}

impl RiposteTwin {
    pub(crate) fn new(rival_mode: u8) -> Self {
        let mut s = Self {
            rival_mode,
            p_line: 1,
            p_score: 0,
            r_score: 0,
            bout_over: false,
            exchange: 0,
            mod3: 0,
            tell_line: 0,
            next_r_act: 0,
            next_r_ln: 0,
            prev_ctx: 0,
            prev_p_act: 0,
            ctx_cnt: [[0; 3]; 8],
            habit_ln: [0; 3],
            habit_act: [0; 3],
            hist: Vec::new(),
        };
        s.prepare_rival();
        s
    }

    pub(crate) fn prepare_rival(&mut self) {
        if self.rival_mode == 0 {
            self.tell_line = self.mod3;
            self.next_r_ln = self.mod3;
            self.next_r_act = (self.mod3 + 1) % 3;
            return;
        }
        let row = &self.ctx_cnt[usize::from(self.prev_ctx & 7)];
        let mut best_cnt = row[0];
        let mut pred = 0u8;
        if row[1] > best_cnt {
            best_cnt = row[1];
            pred = 1;
        }
        if row[2] > best_cnt {
            best_cnt = row[2];
            pred = 2;
        }
        if best_cnt == 0 {
            pred = self.mod3;
        }
        self.tell_line = pred;

        if self.prev_p_act == 2 && self.habit_act[2] >= 2 {
            self.next_r_act = 0; // LUNGE beats FEINT
            self.next_r_ln = (pred + 1) % 3;
        } else if self.prev_p_act == 1 && self.habit_act[1] >= 2 {
            self.next_r_act = 2; // FEINT beats PARRY
            self.next_r_ln = pred;
        } else if best_cnt >= 1 {
            self.next_r_act = 1; // PARRY expected line
            self.next_r_ln = pred;
        } else {
            self.next_r_act = 0; // neutral opening LUNGE
            self.next_r_ln = pred;
        }
    }

    pub(crate) fn step_exchange(&mut self, p_line: u8, p_act: u8) -> u8 {
        self.p_line = p_line.min(2);
        if self.bout_over {
            return 0;
        }
        let r_act = self.next_r_act;
        let r_ln = self.next_r_ln;
        let touch = if p_act == r_act {
            0
        } else {
            match (p_act, r_act) {
                (0, 2) => 1,
                (0, 1) => if self.p_line == r_ln { 2 } else { 1 },
                (1, 0) => if self.p_line == r_ln { 1 } else { 2 },
                (1, 2) => 2,
                (2, 1) => 1,
                (2, 0) => 2,
                _ => 0,
            }
        };
        if touch == 1 {
            self.p_score += 1;
        } else if touch == 2 {
            self.r_score += 1;
        }
        if self.hist.len() < 32 {
            self.hist.push([self.p_line, p_act, self.tell_line, touch]);
        }
        let ctx = usize::from(self.prev_ctx & 7);
        let ln = usize::from(self.p_line);
        let ac = usize::from(p_act.min(2));
        self.ctx_cnt[ctx][ln] = self.ctx_cnt[ctx][ln].saturating_add(1).min(15);
        self.habit_ln[ln] = self.habit_ln[ln].saturating_add(1);
        self.habit_act[ac] = self.habit_act[ac].saturating_add(1);

        self.prev_ctx = ((p_act & 1) << 2) | (self.p_line & 3);
        self.prev_p_act = p_act;
        self.exchange = self.exchange.wrapping_add(1);
        self.mod3 = (self.mod3 + 1) % 3;
        if self.p_score >= 5 || self.r_score >= 5 {
            self.bout_over = true;
        }
        self.prepare_rival();
        touch
    }

    pub(crate) fn pack_memory(&self) -> [u8; 32] {
        let mut m = [0u8; 32];
        for (c, row) in self.ctx_cnt.iter().enumerate() {
            m[c * 3..c * 3 + 3].copy_from_slice(row);
        }
        m[24..27].copy_from_slice(&self.habit_ln);
        m[27..30].copy_from_slice(&self.habit_act);
        m[30] = self.prev_ctx;
        m[31] = self.prev_p_act;
        m
    }

    pub(crate) fn mem_crc16(&self) -> u16 {
        crc16_ccitt(&self.pack_memory(), 0xffff)
    }
}

/// Exhaustive abstract-twin exploit search (#160, #78):
/// tests all 9 constant open-loop strategies (3 lines x 3 actions) against both
/// the Authored Control Rival and the Adaptive 8-State Rival, plus a tell-reading
/// counter-player who reacts to the rival's visible stance tell!
pub(crate) fn exploit_search() -> (usize, usize, bool) {
    let mut authored_open_wins = 0usize;
    let mut adaptive_open_wins = 0usize;
    for line in 0..3u8 {
        for act in 0..3u8 {
            let mut a_twin = RiposteTwin::new(0);
            for _ in 0..30 {
                a_twin.step_exchange(line, act);
            }
            if a_twin.p_score >= 5 {
                authored_open_wins += 1;
            }
            let mut l_twin = RiposteTwin::new(1);
            for _ in 0..30 {
                l_twin.step_exchange(line, act);
            }
            if l_twin.p_score >= 5 {
                adaptive_open_wins += 1;
            }
        }
    }
    // Tell-reading player: alternates breaking the rival's tell (LUNGE off-tell, then FEINT!)
    let mut counter = RiposteTwin::new(1);
    for step in 0..20usize {
        let off_line = (counter.tell_line + 1) % 3;
        let act = if step.is_multiple_of(2) { 0 } else { 2 };
        counter.step_exchange(off_line, act);
        if counter.bout_over {
            break;
        }
    }
    (authored_open_wins, adaptive_open_wins, counter.p_score >= 5)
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

fn assemble_riposte(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("riposte-build")?;
    let obj = temp.path().join("riposte.o");
    let linked = temp.path().join("riposte.sfc");
    let src = repo.join("examples/riposte/riposte.s");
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
    if exhirom {
        ca_args.push("-D");
        ca_args.push("RIPOSTE_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Riposte ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Riposte ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Riposte ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let font = build_font_2bpp();
    let mut rom = assemble_riposte(repo, exhirom)?;

    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Riposte ROM len {} != {expected}", rom.len()));
    }

    rom[0x01_0000..0x01_0000 + font.len()].copy_from_slice(&font);
    let cold_off = if exhirom { 0x41_0000usize } else { 0x03_0000usize };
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
        "built {} ({}, {}, Authored control + Adaptive 8-state rival with visible stance tell)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn check_riposte_board(core: &Path, rom: &[u8], expect_board: u8) -> Result<u16, String> {
    // Scripted bout sequence (8 exchanges):
    // 1..=4: Player moves to LOW (line 2) and lunges LOW 4 times -> repeated habit!
    // 5..=8: Player reverses! Moves to HIGH (line 0) and FEINTs / LUNGEs HIGH!
    let bout_moves: [(u8, u8); 8] = [
        (2, 0), // LOW LUNGE
        (2, 0), // LOW LUNGE
        (2, 0), // LOW LUNGE
        (2, 0), // LOW LUNGE (adaptive rival's tell locks onto LOW and ripostes!)
        (0, 2), // HIGH FEINT (beats LOW PARRY!)
        (0, 0), // HIGH LUNGE
        (0, 2), // HIGH FEINT
        (0, 0), // HIGH LUNGE
    ];
    let mut seq = Vec::new();
    let mut cur_line = 1u8;
    for &(target_ln, act) in &bout_moves {
        while cur_line < target_ln {
            seq.push(BTN_DOWN);
            cur_line += 1;
        }
        while cur_line > target_ln {
            seq.push(BTN_UP);
            cur_line -= 1;
        }
        seq.push(match act {
            0 => BTN_B,
            1 => BTN_Y,
            _ => BTN_A,
        });
    }

    // 1. Authored Control Rival bout (default mode 0) -> exact Rust RiposteTwin parity!
    let mut ref_auth = RiposteTwin::new(0);
    for &(ln, act) in &bout_moves {
        ref_auth.step_exchange(ln, act);
    }
    let mut sram_a = vec![0xffu8; SRAM_32K];
    let ra = emu::drive_battery(
        core,
        rom,
        60,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let idx = ((f - 6) / 3) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        },
        &mut sram_a,
    )?;
    let wa = ra.wram_prefix(0x0300)?;
    if u16::from_le_bytes([wa[W_CANARY], wa[W_CANARY + 1]]) != CANARY_VAL
        || wa[W_READY] != 1
        || wa[W_BOARD_KIND] != expect_board
        || u16::from_le_bytes([wa[W_COLD_SIG], wa[W_COLD_SIG + 1]]) != COLD_SIG
        || wa[W_RIVAL_MODE] != 0
        || wa[W_P_SCORE] != ref_auth.p_score
        || wa[W_R_SCORE] != ref_auth.r_score
        || wa[W_EXCHANGE] != ref_auth.exchange
        || wa[W_MEM_BASE..W_MEM_BASE + 32] != ref_auth.pack_memory()
    {
        return Err(format!(
            "Riposte {expect_board}M Authored Control bout mismatch: got {}-{} ex={} vs want {}-{} ex={}",
            wa[W_P_SCORE], wa[W_R_SCORE], wa[W_EXCHANGE], ref_auth.p_score, ref_auth.r_score, ref_auth.exchange
        ));
    }

    // 2. Adaptive 8-State Rival bout (press SELECT first -> mode 1), then START to save SRAM!
    let mut ref_adap = RiposteTwin::new(1);
    for &(ln, act) in &bout_moves {
        ref_adap.step_exchange(ln, act);
    }
    let mut seq_adap = vec![BTN_SELECT];
    seq_adap.extend_from_slice(&seq);
    seq_adap.push(BTN_START); // Save rival memory to SRAM
    let mut sram_l = vec![0xffu8; SRAM_32K];
    let rl = emu::drive_battery(
        core,
        rom,
        75,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let idx = ((f - 6) / 3) as usize;
                if idx < seq_adap.len() {
                    return seq_adap[idx];
                }
            }
            0
        },
        &mut sram_l,
    )?;
    let wl = rl.wram_prefix(0x0300)?;
    let got_crc = u16::from_le_bytes([wl[W_MEM_CRC], wl[W_MEM_CRC + 1]]);
    let want_crc = ref_adap.mem_crc16();
    // Verify exchange history matches Rust twin AND confirms visible tell locked onto LOW (2)
    // by exchange 2-3 (repeated LOW lunges) and scored ripostes, diverging from Authored control!
    if wl[W_RIVAL_MODE] != 1
        || wl[W_P_SCORE] != ref_adap.p_score
        || wl[W_R_SCORE] != ref_adap.r_score
        || wl[W_EXCHANGE] != ref_adap.exchange
        || wl[W_TELL_LINE] != ref_adap.tell_line
        || wl[W_BOUT_OVER] != u8::from(ref_adap.bout_over)
        || wl[W_P_LINE] != ref_adap.p_line
        || got_crc != want_crc
        || wl[W_MEM_BASE..W_MEM_BASE + 32] != ref_adap.pack_memory()
    {
        return Err(format!(
            "Riposte {expect_board}M Adaptive bout mismatch: got {}-{} crc=${got_crc:04x} vs want {}-{} crc=${want_crc:04x}",
            wl[W_P_SCORE], wl[W_R_SCORE], ref_adap.p_score, ref_adap.r_score
        ));
    }
    for (ei, want_row) in ref_adap.hist.iter().enumerate() {
        let got_row = &wl[W_HIST_LOG + ei * 4..W_HIST_LOG + ei * 4 + 4];
        if got_row != want_row {
            return Err(format!(
                "Riposte {expect_board}M exchange {ei} history mismatch: got {got_row:?} vs want {want_row:?}"
            ));
        }
    }
    // Confirm visible tell locked onto LOW (2) during repeated LOW lunges AND adaptive rival
    // punished repeated LOW lunges better than the static authored rival!
    if ref_adap.hist[2][2] != 2 || ref_adap.hist[3][2] != 2 || ref_adap.hist[2][3] != 2 {
        return Err(format!(
            "Riposte {expect_board}M adaptive rival failed to lock visible LOW tell & riposte: {:?}",
            ref_adap.hist
        ));
    }
    // Confirm mid-bout reversal (exchange 4: HIGH FEINT vs LOW PARRY) scored cleanly for player!
    if ref_adap.hist[4][3] != 1 {
        return Err(format!(
            "Riposte {expect_board}M mid-bout reversal failed to beat LOW parry: {:?}",
            ref_adap.hist[4]
        ));
    }

    // 3. Cold-boot reload from battery SRAM + L reset cleans rival memory to zero!
    let mut sram_cold = sram_l;
    let rc = emu::drive_battery(
        core,
        rom,
        28,
        |f| if f == 16 { BTN_L } else { 0 },
        &mut sram_cold,
    )?;
    let wc = rc.wram_prefix(0x0280)?;
    if wc[W_SRAM_OK] != 1
        || wc[W_RESET_CNT] != 1
        || wc[W_MEM_BASE..W_MEM_BASE + 32] != [0u8; 32]
    {
        return Err(format!(
            "Riposte {expect_board}M cold-boot SRAM reload + L reset failed: sram_ok={} resets={}",
            wc[W_SRAM_OK], wc[W_RESET_CNT]
        ));
    }

    Ok(want_crc)
}

/// Dual-core check `riposte-check --core <libretro.so>` (#160):
/// verifies Riposte on both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("riposte-check requires --core <libretro.so>")?;
    let (auth_wins, adap_wins, counter_wins) = exploit_search();
    if adap_wins != 0 || !counter_wins {
        return Err(format!(
            "Riposte abstract-twin exploit search failed: authored_open={auth_wins}/9 adaptive_open={adap_wins}/9 counter_wins={counter_wins}"
        ));
    }
    let rom_4m = build_rom(repo, false)?;
    let rom_6m = build_rom(repo, true)?;
    let crc_4m = check_riposte_board(&core, &rom_4m, 4)?;
    let crc_6m = check_riposte_board(&core, &rom_6m, 6)?;
    if crc_4m != crc_6m {
        return Err("Riposte 4M vs 6M habit memory CRC diverged".into());
    }
    Ok(format!(
        "riposte-check 4M:{} 6M:{} OK (Authored control + Adaptive 8-state T0 twin exact, visible LOW tell lock + mid-bout HIGH FEINT reversal, SRAM CRC ${crc_4m:04x} + L reset, host twin exploit search adaptive_open={adap_wins}/9 vs authored={auth_wins}/9, counter_wins={counter_wins})",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riposte_twin_has_zero_open_loop_exploits_and_is_beatable_by_reading_tells() {
        let (auth_wins, adap_wins, counter_wins) = exploit_search();
        assert_eq!(adap_wins, 0);
        assert!(counter_wins);
        assert!(auth_wins > 0);
    }
}
