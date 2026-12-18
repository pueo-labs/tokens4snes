//! Wave 16A Music Engine:
//! - SPC700 Audio-RAM Pack Report and deadline budget (#152)
//! - Woodshed Practice Trio: 2 KiB SPC700-resident generative blues trio in F
//!   on 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (#161, #152)
//! - Super Pulse Deck live one-bar fill/undo downbeat recovery (#13)
//! - Afterimage Sessions multi-section build/release/return verification (#52)
//!
//! 100% original Apache-2.0 Rust, 65816, and SPC700 code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sdsp::{FaultMode, Spc700Runner, SPC_HZ};
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{
    afterimage, emu, flag_path, pulse, rombuild, scene_tiles, signal_voice, sound, spc700, voice,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-WOODSHED-TRIO\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x5744; // "WD"
const ARAM_TOTAL: usize = 65_536;
const MODEL_OFFSET_IN_BANK: usize = 0x0e00; // ARAM $1000 - $0200
const MODEL_BYTES: usize = 2_048; // exact 2 KiB resident model ($1000..$17FF)
const SAMPLES_OFFSET_IN_BANK: usize = 0x1600; // ARAM $1800 - $0200
const DIR_OFFSET_IN_BANK: usize = 0x0600; // ARAM $0800 - $0200
const ECHO_BYTES: usize = 4_096; // EDL = 2 ($E000..$EFFF)
const ECHO_START: usize = 0xe000;
const SEED_INIT: u16 = 0xace1;
/// Timer 0 ticks in the short swing eighth (`mov tick_rem,#$0c` in the driver).
const SHORT_SWING_TICKS: u8 = 0x0c;

// Libretro joypad bits
const BTN_SELECT: u16 = 1 << 2;
const BTN_UP: u16 = 1 << 4;
const BTN_A: u16 = 1 << 8;
const BTN_L: u16 = 1 << 10;

// WRAM telemetry addresses in examples/woodshed/woodshed.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_MODEL_ON: usize = 0x0202;
const W_TEMPO_IDX: usize = 0x0203;
const W_LOG_COUNT: usize = 0x0208;
const W_WORK_CNT: usize = 0x020c;
const W_BOARD_KIND: usize = 0x0210;
const W_COLD_SIG: usize = 0x0212;
const W_FILL_SENT: usize = 0x0214;
const W_SOLO_SENT: usize = 0x0215;
const W_BEAT_LOG: usize = 0x0400;

/// 12-bar Blues in F chord IDs: 0=F7, 1=Bb7, 2=D7, 3=Gm7, 4=C7.
const CHART_CHORD: [u8; 12] = [0, 1, 0, 0, 1, 1, 0, 2, 3, 4, 0, 4];
/// 12-bar Blues in F chord groups (0..3): 0=F7, 1=Bb7, 2=C7/D7, 3=Gm7.
const CHART_GRP: [u8; 12] = [0, 1, 0, 0, 1, 1, 0, 2, 3, 2, 0, 2];
/// Authored fixed walking-bass cells per bar when model is OFF.
const AUTH_BASS: [u8; 12] = [0, 8, 1, 2, 9, 10, 3, 16, 24, 18, 4, 19];
/// Authored jazz ride + cross-stick cells per bar when model is OFF.
const AUTH_DRUM: [u8; 12] = [0, 1, 0, 2, 0, 1, 0, 3, 0, 1, 0, 16];
/// Authored Rhodes shell-voicing cells per bar when model is OFF.
const AUTH_COMP: [u8; 12] = [0, 8, 1, 2, 9, 10, 3, 16, 24, 18, 4, 19];
/// Timer 0 reload targets for 96, 120, 144, 160 BPM at 8 kHz clock (32 ticks/beat).
const TEMPO_T0: [u8; 4] = [0x9c, 0x7d, 0x68, 0x5e];

/// Where a figure in the pack report comes from. A literal is never `Measured`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Evidence {
    /// Computed on the host from the built upload image or from the SPC700 runner.
    Measured,
    /// An authored figure for a shipped pack. Nothing on the host measured it.
    Estimate,
    /// A sizing ceiling for a pack that does not exist as an image.
    Planned,
}

impl Evidence {
    fn tag(self) -> &'static str {
        match self {
            Evidence::Measured => "measured",
            Evidence::Estimate => "estimate",
            Evidence::Planned => "planned",
        }
    }
}

/// Audio-RAM pack budget line (#152).
#[derive(Clone, Debug)]
pub(crate) struct ApuPackReport {
    pub name: &'static str,
    pub zp_stack: usize,
    pub driver: usize,
    /// Directory, small tables and any padding counted in the total.
    pub dir_tables: usize,
    pub model: usize,
    pub samples: usize,
    pub echo: usize,
    /// Length of the built upload image, when one exists.
    pub upload: Option<usize>,
    /// Declared voice count. `apu_budget_reports` cross-checks it where it can.
    pub voices: u8,
    pub timer_hz: u32,
    pub min_step_ms: f64,
    /// Worst step burst in SPC700 cycles. `None` until measured or estimated.
    pub max_step_cycles: Option<u64>,
    /// Steps observed by the runner behind a measured `max_step_cycles`.
    pub measured_steps: usize,
    pub budget_cycles: u64,
    pub bytes_from: Evidence,
    pub cycles_from: Evidence,
}

impl ApuPackReport {
    pub(crate) fn total(&self) -> usize {
        self.zp_stack + self.driver + self.dir_tables + self.model + self.samples + self.echo
    }

    pub(crate) fn slack(&self) -> Result<usize, String> {
        let tot = self.total();
        if tot > ARAM_TOTAL {
            return Err(format!(
                "APURAM pack {:?} exceeds 64 KiB: {tot} B > {ARAM_TOTAL} B",
                self.name
            ));
        }
        Ok(ARAM_TOTAL - tot)
    }

    /// Percentage of the step deadline left over. Fails when no cycle figure
    /// exists or when the figure does not fit the deadline.
    pub(crate) fn cycle_slack_pct(&self) -> Result<f64, String> {
        let used = self
            .max_step_cycles
            .ok_or_else(|| format!("APURAM pack {:?} has no step cycle figure", self.name))?;
        if self.budget_cycles == 0 || used > self.budget_cycles {
            return Err(format!(
                "APURAM pack {:?} step of {used} cycles ({}) misses its {} cycle deadline",
                self.name,
                self.cycles_from.tag(),
                self.budget_cycles
            ));
        }
        Ok(100.0 * (self.budget_cycles - used) as f64 / self.budget_cycles as f64)
    }
}

/// Immediate S-DSP register writes (`mov $f2,#reg` then `mov $f3,#value`) in driver code.
fn dsp_immediates(code: &[u8], reg: u8) -> Vec<u8> {
    code.windows(6)
        .filter(|w| w[0] == 0x8f && w[1] == reg && w[2] == 0xf2 && w[3] == 0x8f && w[5] == 0xf3)
        .map(|w| w[4])
        .collect()
}

/// Echo ring size from the largest EDL the driver code writes: EDL x 2,048 bytes.
fn echo_ring_bytes(code: &[u8]) -> Result<usize, String> {
    let edl = dsp_immediates(code, 0x7d);
    let max = edl.iter().map(|v| usize::from(v & 0x0f)).max();
    max.map(|v| v * 2_048)
        .ok_or_else(|| "driver code never writes EDL, echo ring size unknown".into())
}

/// Echo ring start from the last ESA the driver code writes.
fn echo_ring_start(code: &[u8]) -> Option<usize> {
    dsp_immediates(code, 0x6d).last().map(|&v| usize::from(v) << 8)
}

/// Timer 0 rate from the first `mov $fa,#target` in driver code (8 kHz / target).
fn timer0_hz(code: &[u8]) -> Result<u32, String> {
    let target = code
        .windows(3)
        .find(|w| w[0] == 0x8f && w[2] == 0xfa)
        .map(|w| if w[1] == 0 { 256.0 } else { f64::from(w[1]) })
        .ok_or("driver code never loads timer 0")?;
    Ok((8_000.0 / target).round() as u32)
}

/// Voices whose SRCN register the driver code selects with an immediate.
fn srcn_voices(code: &[u8]) -> u8 {
    (0..8u8)
        .filter(|v| {
            let reg = v << 4 | 4;
            code.windows(3).any(|w| w == [0x8f, reg, 0xf2])
        })
        .count() as u8
}

/// Bytes of a zero-padded code page that are in use.
fn code_extent(page: &[u8]) -> usize {
    page.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1)
}

/// Confirm assembled code sits at `at` in an upload image and return its length.
fn placed(image: &[u8], at: usize, code: &[u8], what: &str) -> Result<usize, String> {
    if image.get(at..at + code.len()) != Some(code) {
        return Err(format!(
            "{what} is not at upload offset ${at:04x}; the pack layout changed"
        ));
    }
    Ok(code.len())
}

/// Walk `sources` BRR samples from the directory at `dir_at` in an image
/// loaded at `$0200`. Each sample runs to its END block. Returns the offset
/// of the first sample and the total sample bytes.
fn brr_walk(image: &[u8], dir_at: usize, sources: usize) -> Result<(usize, usize), String> {
    let mut first = None;
    let mut next: Option<usize> = None;
    let mut total = 0usize;
    for id in 0..sources {
        let d = dir_at + 4 * id;
        let entry = image.get(d..d + 2).ok_or("sample directory runs past the upload")?;
        let start = usize::from(u16::from_le_bytes([entry[0], entry[1]]))
            .checked_sub(0x0200)
            .ok_or("sample directory points below the upload")?;
        if next.is_some_and(|n| n != start) {
            return Err(format!("BRR sample {id} does not follow the previous sample"));
        }
        let mut at = start;
        loop {
            let head = *image.get(at).ok_or("BRR sample has no END block inside the upload")?;
            at += 9;
            if head & 1 != 0 {
                break;
            }
        }
        if at > image.len() {
            return Err(format!("BRR sample {id} runs past the upload"));
        }
        first.get_or_insert(start);
        total += at - start;
        next = Some(at);
    }
    Ok((first.ok_or("no BRR samples")?, total))
}

/// A measured upload must sit inside ARAM, clear of an echo ring placed outside it.
fn check_span(name: &str, upload: usize, echo_start: Option<usize>, echo: usize) -> Result<(), String> {
    let end = 0x0200 + upload;
    if end > ARAM_TOTAL {
        return Err(format!("{name} upload ends at ${end:05x}, past 64 KiB"));
    }
    if let Some(start) = echo_start
        && echo > 0
        && start + echo > ARAM_TOTAL
    {
        return Err(format!("{name} echo ring at ${start:04x} runs past 64 KiB"));
    }
    if let Some(start) = echo_start
        && echo > 0
        && start < end
        && start + echo > end
    {
        return Err(format!(
            "{name} upload ending at ${end:04x} cuts through the echo ring at ${start:04x}"
        ));
    }
    Ok(())
}

/// Build the exact 2,048-byte (`$1000..$17FF`) resident Woodshed generative model.
pub(crate) fn build_model_table() -> [u8; MODEL_BYTES] {
    let mut tbl = [0u8; MODEL_BYTES];
    // $1000..$103F: chart, authored controls, tempo presets
    tbl[0x00..0x0c].copy_from_slice(&CHART_CHORD);
    tbl[0x0c..0x18].copy_from_slice(&CHART_GRP);
    tbl[0x18..0x24].copy_from_slice(&AUTH_BASS);
    tbl[0x24..0x30].copy_from_slice(&AUTH_DRUM);
    tbl[0x30..0x3c].copy_from_slice(&AUTH_COMP);
    tbl[0x3c..0x40].copy_from_slice(&TEMPO_T0);

    // $1040..$10FF: 96 chromatic S-DSP pitches (index 1 = F1 43.65 Hz .. index 60 = E6).
    // Base looped instruments use 64 samples/period at 8 kHz (125 Hz -> pitch $0400 = 1024).
    // Pitch(hz) = round(1024 * hz / 125). Index 0 = rest (0).
    for idx in 1..96usize {
        let midi = 28 + idx as i32; // idx 1 = F1 (MIDI 29 = 43.65 Hz), idx 13 = F2 (87.31 Hz), idx 36 = E4/F4
        let hz = 440.0 * 2.0f64.powf((midi - 69) as f64 / 12.0);
        let p = ((1024.0 * hz / 125.0).round() as u32).clamp(0x0080, 0x3fff) as u16;
        let off = 0x40 + idx * 2;
        tbl[off..off + 2].copy_from_slice(&p.to_le_bytes());
    }

    // $1100..$11FF: 32 idiomatic 4-beat walking-bass cells x 8 bytes ([p0,p1,p2,p3, v0,v1,v2,v3]).
    // Note indices (F1=1, G1=3, Ab1=4, A1=5, Bb1=6, B1=7, C2=8, Db2=9, D2=10, Eb2=11, E2=12, F2=13, G2=15, Ab2=16, A2=17, Bb2=18, C3=20).
    let bass_patterns: [[u8; 4]; 32] = [
        // 0..7: F7 idiomatic walking cells
        [1, 5, 8, 10],   // F1-A1-C2-D2 (classic boogie/swing walk)
        [1, 8, 11, 10],  // F1-C2-Eb2-D2
        [13, 11, 10, 8], // F2-Eb2-D2-C2 (descending)
        [1, 3, 4, 5],    // F1-G1-Ab1-A1 (chromatic approach to Bb/3rd)
        [1, 5, 8, 7],    // F1-A1-C2-B1 (chromatic into Bb)
        [13, 10, 8, 5],  // F2-D2-C2-A1
        [1, 6, 5, 8],    // F1-Bb1-A1-C2 (enclosure)
        [8, 10, 11, 12], // C2-D2-Eb2-E2 (walk up to F2)
        // 8..15: Bb7 idiomatic walking cells
        [6, 10, 13, 15], // Bb1-D2-F2-G2
        [6, 13, 16, 15], // Bb1-F2-Ab2-G2
        [18, 16, 15, 13],// Bb2-Ab2-G2-F2 (descending)
        [6, 8, 9, 10],   // Bb1-C2-Db2-D2
        [6, 10, 13, 12], // Bb1-D2-F2-E2 (approach to F)
        [18, 15, 13, 10],// Bb2-G2-F2-D2
        [6, 11, 10, 13], // Bb1-Eb2-D2-F2
        [13, 15, 16, 17],// F2-G2-Ab2-A2
        // 16..23: C7 / D7 dominant turnaround cells
        [8, 12, 15, 17], // C2-E2-G2-A2
        [8, 15, 18, 17], // C2-G2-Bb2-A2
        [20, 18, 17, 15],// C3-Bb2-A2-G2
        [10, 14, 17, 15],// D2-F#2-A2-G2 (D7 -> Gm7)
        [8, 10, 11, 12], // C2-D2-Eb2-E2
        [10, 8, 7, 6],   // D2-C2-B1-Bb1
        [8, 12, 15, 13], // C2-E2-G2-F2
        [15, 13, 12, 10],// G2-F2-E2-D2
        // 24..31: Gm7 ii-chord walking cells
        [3, 6, 10, 13],  // G1-Bb1-D2-F2
        [3, 10, 13, 12], // G1-D2-F2-E2 (approach to C)
        [15, 13, 11, 10],// G2-F2-Eb2-D2
        [3, 5, 6, 7],    // G1-A1-Bb1-B1 (walk into C)
        [3, 6, 10, 9],   // G1-Bb1-D2-Db2 (tritone sub into C)
        [15, 11, 10, 6], // G2-Eb2-D2-Bb1
        [3, 8, 6, 10],   // G1-C2-Bb1-D2
        [10, 11, 12, 13],// D2-Eb2-E2-F2
    ];
    for (ci, pat) in bass_patterns.iter().enumerate() {
        let off = 0x100 + ci * 8;
        tbl[off..off + 4].copy_from_slice(pat);
        // Subtle musical beat emphasis (beats 1 & 3 warm anchor, beats 2 & 4 swing bounce)
        tbl[off + 4..off + 8].copy_from_slice(&[0x5c, 0x4e, 0x56, 0x52]);
    }

    // $1200..$12FF (markov_even) and $1300..$13FF (markov_odd):
    // 4 chord groups x 8 prev_sub x 8 cols = 256 B each.
    // Every cell chosen for group g is strictly in [g*8 .. g*8+7] (100% chord-legal!).
    for parity in 0..2usize {
        let base = if parity == 0 { 0x200 } else { 0x300 };
        for grp in 0..4usize {
            for prev_sub in 0..8usize {
                for col in 0..8usize {
                    let idx = (grp << 6) | (prev_sub << 3) | col;
                    // Smooth voice-leading permutation across prev_sub, col, and chorus parity.
                    let step = if parity == 0 {
                        (prev_sub * 3 + col * 5 + grp + 1) & 7
                    } else {
                        (prev_sub * 5 + col * 3 + grp * 2 + 3) & 7
                    };
                    let cell = (grp * 8 + step) as u8;
                    tbl[base + idx] = cell;
                }
            }
        }
    }

    // $1400..$15FF: 32 drum cells x 16 B (8 swing eighth slots x [ride_vol, perc_cmd]).
    // perc_cmd bit 7 = snare cross-stick (SRCN 4), bit 7 clear = feather kick (SRCN 2).
    for dc in 0..32usize {
        let base = 0x400 + dc * 16;
        for sub in 0..8usize {
            let ride = match sub {
                0 | 4 => 0x4c, // beats 1, 3
                2 | 6 => 0x56, // beats 2, 4 (swing accent)
                3 | 7 => {
                    if dc >= 16 || ((dc + sub) & 1) == 0 {
                        0x36 // spang-a-lang skip beat!
                    } else {
                        0x28
                    }
                }
                1 | 5 if dc >= 24 => 0x2c, // active trade-4s ride chatter
                _ => 0x00,
            };
            let perc = if (16..24).contains(&dc) {
                // Bar-line drum fill (snare cross-stick syncopation + kick pickup)
                match sub {
                    0 => 0x3c,        // kick on 1
                    3 | 5 | 6 => 0xc4,// snare fill accents
                    7 => 0xce,        // pickup into next bar
                    _ => 0x00,
                }
            } else if dc >= 24 {
                // Trading-fours responsive jazz pocket
                match sub {
                    0 => 0x3e,
                    2 => 0xbc,
                    4 => 0x36,
                    5 | 7 => 0xc2,
                    _ => 0x00,
                }
            } else {
                // Standard walking swing feather kick + beats 2/4 cross-stick
                match sub {
                    0 => 0x38,
                    2 | 6 => 0xb4 | ((dc as u8 & 3) << 1),
                    4 if dc.is_multiple_of(2) => 0x32,
                    7 if dc >= 8 => 0xac,
                    _ => 0x00,
                }
            };
            tbl[base + sub * 2] = ride;
            tbl[base + sub * 2 + 1] = perc;
        }
    }

    // $1600..$17FF: 32 Rhodes 2-note 3rd+7th guide-tone shell comping cells x 16 B.
    // 4 chord groups x 8 rhythmic voicings (8 eighth slots x [lo_idx, hi_idx]).
    // Mid-register guide tones: F7=(A3=29, Eb4=35), Bb7=(Ab3=28, D4=34), C7=(Bb3=30, E4=36), Gm7=(Bb3=30, F4=37).
    let shells: [(u8, u8); 4] = [(29, 35), (28, 34), (30, 36), (30, 37)];
    let comp_rhythms: [u8; 8] = [
        0b0010_0001, // beat 1 + and-of-3
        0b0100_0010, // and-of-1 + beat 4
        0b0001_0100, // beat 2 + beat 3
        0b1000_0001, // beat 1 + and-of-4 (Charleston variation)
        0b0010_0100, // beat 2 + and-of-3
        0b0100_0001, // beat 1 + beat 4
        0b1000_1000, // and-of-2 + and-of-4 (syncopated)
        0b0001_0010, // and-of-1 + beat 3
    ];
    for (grp, &(lo, hi)) in shells.iter().enumerate() {
        for (rv, &mask) in comp_rhythms.iter().enumerate() {
            let cell = grp * 8 + rv;
            let base = 0x600 + cell * 16;
            for sub in 0..8usize {
                if (mask & (1 << sub)) != 0 {
                    tbl[base + sub * 2] = lo;
                    tbl[base + sub * 2 + 1] = hi;
                }
            }
        }
    }

    tbl
}

/// Synthesize the 6 original Apache-2.0 Woodshed trio BRR instruments.
fn build_instrument_brr_pack() -> [Vec<u8>; 6] {
    // 0: Upright bass (64-sample periodic woody warm loop -> 36 B + 64-sample pluck attack = 128 samples -> 72 B!)
    // Using a 64-sample smooth periodic loop keeps pitch exact at 125 Hz = $0400!
    let make_loop = |harmonics: &[(f64, f64)]| -> Vec<u8> {
        let mut wave = [0.0f64; 64];
        for (i, slot) in wave.iter_mut().enumerate() {
            let mut s = 0.0;
            for &(h, amp) in harmonics {
                s += amp * (std::f64::consts::TAU * h * i as f64 / 64.0).sin();
            }
            *slot = s;
        }
        let peak = wave.iter().map(|v| v.abs()).fold(1e-6f64, f64::max);
        let pcm: [i16; 64] =
            std::array::from_fn(|i| ((wave[i] / peak) * 23_000.0).clamp(-28_000.0, 28_000.0) as i16);
        let (mut brr, _, _) = voice::encode_brr(&pcm, true);
        brr[27] |= 0x03; // END + LOOP back to sample 0
        brr
    };

    // Voice 0: Acoustic upright bass (strong fundamental + warm woody 2nd/3rd harmonics)
    let bass = make_loop(&[(1.0, 1.0), (2.0, 0.42), (3.0, 0.14), (4.0, 0.05)]);

    // Voice 1: Jazz ride cymbal / brush one-shot (640 samples = 80 ms metallic shimmer = 369 B)
    let mut seed = 0x71d3u16;
    let mut prev = 0i32;
    let mut ride_pcm = vec![0i16; 640];
    for (i, slot) in ride_pcm.iter_mut().enumerate() {
        seed = (seed >> 1) ^ (0xb400 & 0u16.wrapping_sub(seed & 1));
        let n = i32::from(seed as i16) / 3;
        let hp = n - prev;
        prev = n;
        let bell = ((std::f64::consts::TAU * 3100.0 * i as f64 / 8000.0).sin() * 5000.0) as i32;
        let env = ((640 - i) as f64 / 640.0).powf(2.2);
        *slot = (((hp + bell) as f64) * env).clamp(-26_000.0, 26_000.0) as i16;
    }
    let (mut ride, _, _) = voice::encode_brr(&ride_pcm, false);
    ride.extend_from_slice(&[0x01, 0, 0, 0, 0, 0, 0, 0, 0]);

    // Voice 2: Soft jazz feather kick one-shot (512 samples = 64 ms pitched thump = 297 B)
    let mut kick_pcm = vec![0i16; 512];
    let mut phase = 0.0f64;
    for (i, slot) in kick_pcm.iter_mut().enumerate() {
        let t = i as f64 / 512.0;
        let hz = 54.0 + 92.0 * (-t * 9.0).exp();
        phase += std::f64::consts::TAU * hz / 8000.0;
        let env = (1.0 - t).powf(1.8) * (i.min(8) as f64 / 8.0);
        *slot = (phase.sin() * 24_000.0 * env).clamp(-26_000.0, 26_000.0) as i16;
    }
    let (mut kick, _, _) = voice::encode_brr(&kick_pcm, false);
    kick.extend_from_slice(&[0x01, 0, 0, 0, 0, 0, 0, 0, 0]);

    // Voice 3: Rhodes electric piano comping voice (64-sample periodic warm bell-tine loop)
    let rhodes = make_loop(&[(1.0, 1.0), (2.0, 0.25), (3.0, 0.16), (6.0, 0.08)]);

    // Voice 4: Cross-stick snare rimshot one-shot (384 samples = 48 ms = 225 B)
    let mut s_seed = 0x9b55u16;
    let mut snare_pcm = vec![0i16; 384];
    for (i, slot) in snare_pcm.iter_mut().enumerate() {
        s_seed = (s_seed >> 1) ^ (0xb400 & 0u16.wrapping_sub(s_seed & 1));
        let n = i32::from(s_seed as i16) / 3;
        let wood = ((std::f64::consts::TAU * 1450.0 * i as f64 / 8000.0).sin() * 14_000.0) as i32;
        let env = ((384 - i) as f64 / 384.0).powf(2.6);
        *slot = (((n + wood) as f64) * env).clamp(-26_000.0, 26_000.0) as i16;
    }
    let (mut snare, _, _) = voice::encode_brr(&snare_pcm, false);
    snare.extend_from_slice(&[0x01, 0, 0, 0, 0, 0, 0, 0, 0]);

    // Voice 5: Player pad solo vibraphone (64-sample pure warm bar loop)
    let vibe = make_loop(&[(1.0, 1.0), (4.0, 0.18), (10.0, 0.05)]);

    [bass, ride, kick, rhodes, snare, vibe]
}

/// Assemble the complete Woodshed SPC700 audio image loaded at ARAM `$0200`.
pub(crate) fn build_apu_bank(repo: &Path) -> Result<(Vec<u8>, ApuPackReport), String> {
    let raw = sfc::read_capped(&repo.join("src/audio/woodshed_trio.spcasm"), 65_536)?;
    let src = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let (origin, code) = spc700::assemble_at(src)?;
    if origin != 0x0200 || code.len() > 0x0600 {
        return Err(format!(
            "woodshed_trio driver at ${origin:04x} ({} B) exceeds $0200..$07ff",
            code.len()
        ));
    }
    let mut bank = vec![0u8; SAMPLES_OFFSET_IN_BANK];
    bank[..code.len()].copy_from_slice(&code);

    let model = build_model_table();
    bank[MODEL_OFFSET_IN_BANK..MODEL_OFFSET_IN_BANK + MODEL_BYTES].copy_from_slice(&model);

    let instruments = build_instrument_brr_pack();
    let mut sample_bytes = 0usize;
    for (id, brr) in instruments.iter().enumerate() {
        let aram_addr = (0x0200 + bank.len()) as u16;
        let dir_off = DIR_OFFSET_IN_BANK + id * 4;
        bank[dir_off..dir_off + 2].copy_from_slice(&aram_addr.to_le_bytes());
        bank[dir_off + 2..dir_off + 4].copy_from_slice(&aram_addr.to_le_bytes());
        sample_bytes += brr.len();
        bank.extend_from_slice(brr);
    }

    let aram_end = 0x0200 + bank.len();
    if aram_end > ECHO_START {
        return Err(format!(
            "woodshed bank ends at ${aram_end:04x}, overlapping echo ring ${ECHO_START:04x}"
        ));
    }

    // Echo ring from the EDL and ESA the assembled driver writes.
    let echo = echo_ring_bytes(&code)?;
    if echo != ECHO_BYTES || echo_ring_start(&code) != Some(ECHO_START) {
        return Err(format!(
            "woodshed driver sets a {echo} B echo ring, expected {ECHO_BYTES} B at ${ECHO_START:04x}"
        ));
    }
    // Step deadline: the short swing eighth at the fastest tempo preset.
    // One timer 0 tick is 128 SPC700 cycles times the timer target.
    if !code.windows(3).any(|w| w == [0x8f, SHORT_SWING_TICKS, 0x05]) {
        return Err("woodshed driver no longer reloads a 12-tick short swing eighth".into());
    }
    let fastest_t0 = u64::from(*TEMPO_T0.iter().min().ok_or("no tempo presets")?);
    let budget_cycles = u64::from(SHORT_SWING_TICKS) * fastest_t0 * 128;

    let report = ApuPackReport {
        name: "Woodshed Trio (2 KiB model)",
        zp_stack: 512,
        driver: code.len(),
        dir_tables: 256,
        model: model.len(),
        samples: sample_bytes,
        echo,
        upload: Some(bank.len()),
        voices: 6,
        timer_hz: timer0_hz(&code)?,
        min_step_ms: budget_cycles as f64 * 1_000.0 / SPC_HZ as f64,
        // Filled in by `verify_ten_minute_spc700` from the host SPC700 runner.
        max_step_cycles: None,
        measured_steps: 0,
        budget_cycles,
        bytes_from: Evidence::Measured,
        cycles_from: Evidence::Measured,
    };
    let _ = report.slack()?;
    check_span(report.name, bank.len(), Some(ECHO_START), echo)?;
    Ok((bank, report))
}

/// Boot a Woodshed bank on the host SPC700 runner and send START with the fixed seed.
fn boot_and_start(bank: &[u8]) -> Result<Box<Spc700Runner>, String> {
    let mut cpu = Box::new(Spc700Runner::new(0x0200, FaultMode::None));
    cpu.load(0x0200, bank);
    let mut pcm = Vec::new();
    while cpu.read_spc_port(3) != 0xa5 {
        cpu.step(&mut pcm)?;
    }
    let epoch = cpu.read_spc_port(0).wrapping_add(1).max(1);
    cpu.write_cpu_port(1, 0x01); // START/SEED
    cpu.write_cpu_port(2, (SEED_INIT & 0xff) as u8);
    cpu.write_cpu_port(3, (SEED_INIT >> 8) as u8);
    cpu.write_cpu_port(0, epoch);
    while cpu.read_spc_port(0) != epoch {
        cpu.step(&mut pcm)?;
    }
    Ok(cpu)
}

/// Counts the SPC700 cycles of every sequencer step from direct-page state.
///
/// A step opens at the instruction that reloads `tick_rem` (`$05` rises to
/// the next swing length) and closes at the last write to the bar, eighth or
/// chorus position (`$02..$04`) before the next reload. The span covers the
/// bar-boundary model step, every voice write and the telemetry publish. The
/// mailbox and timer poll before the reload and the return to the poll loop
/// after the position advance are outside it.
struct StepProbe {
    tick_rem: u8,
    pos: [u8; 3],
    open: Option<u64>,
    close: u64,
    advanced: bool,
    worst: u64,
    steps: usize,
}

impl StepProbe {
    fn new(cpu: &Spc700Runner) -> Self {
        Self {
            tick_rem: cpu.aram[0x05],
            pos: [cpu.aram[0x02], cpu.aram[0x03], cpu.aram[0x04]],
            open: None,
            close: 0,
            advanced: false,
            worst: 0,
            steps: 0,
        }
    }

    fn settle(&mut self) {
        // A step still running when the run stops never advanced the
        // position, so it is dropped instead of counted short.
        if let Some(start) = self.open.take()
            && self.advanced
        {
            self.worst = self.worst.max(self.close - start);
            self.steps += 1;
        }
        self.advanced = false;
    }

    /// Call after each instruction with the cycle count from before it ran.
    fn observe(&mut self, cpu: &Spc700Runner, before: u64) {
        let tick_rem = cpu.aram[0x05];
        if tick_rem > self.tick_rem {
            self.settle();
            self.open = Some(before);
            self.close = cpu.cycle;
        }
        self.tick_rem = tick_rem;
        let pos = [cpu.aram[0x02], cpu.aram[0x03], cpu.aram[0x04]];
        if pos != self.pos {
            self.pos = pos;
            if self.open.is_some() {
                self.close = cpu.cycle;
                self.advanced = true;
            }
        }
    }

    fn finish(mut self) -> (u64, usize) {
        self.settle();
        (self.worst, self.steps)
    }
}

/// Run `beats` quarter beats of a Woodshed bank and return the worst step
/// burst in SPC700 cycles and the number of steps observed. No reference
/// comparison happens here, so a patched bank can be measured too.
#[cfg(test)]
fn measure_step_bursts(bank: &[u8], beats: usize) -> Result<(u64, usize), String> {
    let mut cpu = boot_and_start(bank)?;
    let mut probe = StepProbe::new(&cpu);
    let mut pcm = Vec::new();
    let mut last_seq = 0u8;
    let mut seen = 0usize;
    while seen < beats {
        pcm.clear();
        let before = cpu.cycle;
        cpu.step(&mut pcm)?;
        probe.observe(&cpu, before);
        let cur = cpu.read_spc_port(3);
        if cur != last_seq {
            last_seq = cur;
            seen += 1;
        }
    }
    Ok(probe.finish())
}

/// Patch the 120 BPM timer 0 load to a target of 1 so the same driver code
/// steps 125 times faster. Every instruction of the step itself is unchanged.
fn fast_clock_bank(bank: &[u8]) -> Result<Vec<u8>, String> {
    let mut fast = bank.to_vec();
    let t0_pos = fast[..0x0600]
        .windows(3)
        .position(|w| w == [0x8f, 0x7d, 0xfa])
        .ok_or("missing T0 init sequence in woodshed_trio.spcasm")?;
    fast[t0_pos + 1] = 0x01;
    Ok(fast)
}

/// Bit-exact Rust reference for the SPC700 resident Woodshed Markov/LFSR generator (#152, #161).
#[derive(Clone, Debug)]
pub(crate) struct WoodshedRef {
    pub model_tbl: [u8; MODEL_BYTES],
    pub lfsr: u16,
    pub bar_idx: u8,
    pub chorus_idx: u8,
    pub prev_cell: u8,
    pub bass_cell: u8,
    pub drum_cell: u8,
    pub comp_cell: u8,
    pub model_on: bool,
    pub pend_model: bool,
    pub pend_fill: u8,
    pub fill_bar: bool,
    pub stop_time: bool,
    pub trade_call: bool,
    pub trade_resp: bool,
    pub beat_seq: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BeatEvent {
    pub beat_seq: u8,
    pub bar_beat: u8,
    pub cell_flags: u8,
    pub bass_cell: u8,
}

impl WoodshedRef {
    pub(crate) fn new(seed: u16) -> Self {
        Self {
            model_tbl: build_model_table(),
            lfsr: if seed == 0 { SEED_INIT } else { seed },
            bar_idx: 0,
            chorus_idx: 0,
            prev_cell: 0,
            bass_cell: 0,
            drum_cell: 0,
            comp_cell: 0,
            model_on: true,
            pend_model: true,
            pend_fill: 0,
            fill_bar: false,
            stop_time: false,
            trade_call: false,
            trade_resp: false,
            beat_seq: 0,
        }
    }

    fn step_lfsr(&mut self) {
        for _ in 0..4 {
            let lsb = (self.lfsr & 1) != 0;
            self.lfsr >>= 1;
            if lsb {
                self.lfsr ^= 0xb400;
            }
        }
    }

    fn bar_boundary(&mut self) {
        self.model_on = self.pend_model;
        self.fill_bar = self.pend_fill == 1;
        self.stop_time = self.pend_fill == 2;
        self.pend_fill = 0;

        if self.bar_idx.is_multiple_of(4) {
            self.trade_resp = false;
            if self.trade_call {
                self.trade_call = false;
                self.trade_resp = true;
            }
        }

        let b = usize::from(self.bar_idx);
        if !self.model_on {
            self.bass_cell = self.model_tbl[0x18 + b];
            self.prev_cell = self.bass_cell;
            self.drum_cell = self.model_tbl[0x24 + b];
            self.comp_cell = self.model_tbl[0x30 + b];
            return;
        }

        self.step_lfsr();
        let grp = usize::from(self.model_tbl[0x0c + b]);
        let col = usize::from(
            ((self.lfsr as u8) ^ ((self.lfsr >> 8) as u8) ^ self.chorus_idx ^ self.bar_idx) & 7,
        );
        let idx = (grp << 6) | (usize::from(self.prev_cell & 7) << 3) | col;
        let base = if self.chorus_idx.is_multiple_of(2) {
            0x200
        } else {
            0x300
        };
        let mut cand = self.model_tbl[base + idx];
        if cand == self.prev_cell {
            cand ^= 1;
        }
        self.bass_cell = cand;
        self.prev_cell = cand;

        self.step_lfsr();
        let lo = self.lfsr as u8;
        let hi = (self.lfsr >> 8) as u8;
        self.drum_cell = if self.fill_bar {
            0x10 | (lo & 7)
        } else if self.trade_resp {
            0x18 | (lo & 7)
        } else {
            lo & 0x0f
        };
        self.comp_cell = ((grp as u8) << 3) | ((hi ^ self.bar_idx) & 7);
    }

    /// Advance one quarter beat (2 eighth-note subdivisions) and return the exact published event.
    pub(crate) fn next_beat(&mut self, beat_in_bar: u8) -> BeatEvent {
        if beat_in_bar == 0 {
            self.bar_boundary();
        }
        self.beat_seq = self.beat_seq.wrapping_add(1);
        let bar_beat = (self.bar_idx << 2) | (beat_in_bar & 3);
        let cell_flags = (self.bass_cell & 0x1f)
            | if self.fill_bar { 0x20 } else { 0 }
            | if self.trade_resp { 0x40 } else { 0 }
            | if self.model_on { 0x80 } else { 0 };
        let ev = BeatEvent {
            beat_seq: self.beat_seq,
            bar_beat,
            cell_flags,
            bass_cell: self.bass_cell,
        };
        if beat_in_bar == 3 {
            self.bar_idx += 1;
            if self.bar_idx >= 12 {
                self.bar_idx = 0;
                self.chorus_idx = self.chorus_idx.wrapping_add(1);
            }
        }
        ev
    }
}

/// Run the assembled `woodshed_trio.spcasm` on the host `Spc700Runner` twice:
/// 1. Real-time 120 BPM for 8 beats, checking each beat against `WoodshedRef`
///    and the S-DSP output peak.
/// 2. 1,200 beats (300 bars, ten minutes of music) on a 125x timer, checking
///    every beat against `WoodshedRef` and 75 unique 4-bar bass lines.
///
/// Both passes feed `StepProbe`. The returned report carries the worst step
/// either pass executed and the number of steps behind it. The run sends no
/// pad commands, so fill, stop-time, tempo and authored-loop steps are not in
/// the measured set.
pub(crate) fn verify_ten_minute_spc700(repo: &Path) -> Result<(ApuPackReport, usize, u16), String> {
    let (bank, mut report) = build_apu_bank(repo)?;

    // 1) Real-time 120 BPM check (8 beats = 4 seconds of 32 kHz PCM).
    let mut cpu = boot_and_start(&bank)?;
    let mut probe = StepProbe::new(&cpu);
    let mut rref = WoodshedRef::new(SEED_INIT);
    let mut pcm = Vec::with_capacity(160_000);
    let mut last_seq = 0u8;
    let mut beats_seen = 0usize;
    while beats_seen < 8 {
        let before = cpu.cycle;
        cpu.step(&mut pcm)?;
        probe.observe(&cpu, before);
        let cur = cpu.read_spc_port(3);
        if cur != last_seq {
            let want = rref.next_beat((beats_seen % 4) as u8);
            let got_bb = cpu.read_spc_port(1);
            let got_cf = cpu.read_spc_port(2);
            if cur != want.beat_seq || got_bb != want.bar_beat || got_cf != want.cell_flags {
                return Err(format!(
                    "real-time SPC700 beat {beats_seen} mismatch: got seq={cur} bb={got_bb} cf=${got_cf:02x} vs want {want:?}"
                ));
            }
            last_seq = cur;
            beats_seen += 1;
        }
    }
    let (real_worst, real_steps) = probe.finish();
    // Run 0.5 s more to capture decay + room echo tail cleanly
    pcm.extend(cpu.run_samples(16_000)?);
    let peak = pcm
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    if !(1_500..32_000).contains(&peak) {
        return Err(format!("real-time Woodshed S-DSP peak {peak} out of range"));
    }

    // 2) 1,200 beats of the same machine code on a 125x timer.
    let fast_bank = fast_clock_bank(&bank)?;
    let mut fast_cpu = boot_and_start(&fast_bank)?;
    let mut fast_probe = StepProbe::new(&fast_cpu);
    let mut scratch_pcm = Vec::new();
    let mut ref10 = WoodshedRef::new(SEED_INIT);
    let mut last_seq = 0u8;
    let mut four_bar_hashes = BTreeSet::new();
    let mut cur_four_bar = [0u8; 4];
    let mut total_beats = 0usize;

    while total_beats < 1_200 {
        scratch_pcm.clear();
        let before = fast_cpu.cycle;
        fast_cpu.step(&mut scratch_pcm)?;
        fast_probe.observe(&fast_cpu, before);
        let cur = fast_cpu.read_spc_port(3);
        if cur != last_seq {
            let want = ref10.next_beat((total_beats % 4) as u8);
            let got_bb = fast_cpu.read_spc_port(1);
            let got_cf = fast_cpu.read_spc_port(2);
            if cur != want.beat_seq || got_bb != want.bar_beat || got_cf != want.cell_flags {
                return Err(format!(
                    "10-min SPC700 beat {total_beats} mismatch: got seq={cur} bb={got_bb} cf=${got_cf:02x} vs want {want:?}"
                ));
            }
            if total_beats.is_multiple_of(4) {
                let bar_in_chunk = (total_beats / 4) % 4;
                cur_four_bar[bar_in_chunk] = got_cf & 0x1f;
                if bar_in_chunk == 3 && !four_bar_hashes.insert(cur_four_bar) {
                    return Err(format!(
                        "10-min Woodshed repeated 4-bar bass line {cur_four_bar:?} at bar {}",
                        total_beats / 4
                    ));
                }
            }
            last_seq = cur;
            total_beats += 1;
        }
    }
    if four_bar_hashes.len() != 75 {
        return Err(format!(
            "expected 75 unique 4-bar bass lines in 10 minutes, got {}",
            four_bar_hashes.len()
        ));
    }
    let (fast_worst, fast_steps) = fast_probe.finish();

    // Two eighth steps per beat. The step that publishes the last beat is
    // still running when each pass stops, so it is not counted.
    if real_steps < 2 * (8 - 1) || fast_steps < 2 * (1_200 - 1) {
        return Err(format!(
            "step probe saw {real_steps} real-time and {fast_steps} fast steps, too few for 8 and 1,200 beats"
        ));
    }
    report.max_step_cycles = Some(real_worst.max(fast_worst));
    report.measured_steps = real_steps + fast_steps;
    report.cycle_slack_pct()?;
    Ok((report, four_bar_hashes.len(), peak))
}

/// Bytes of an upload that no named part accounts for. An echo ring that
/// sits inside the upload is a named part. One outside it is not.
fn upload_remainder(
    name: &str,
    upload: usize,
    parts: usize,
    echo: usize,
    echo_start: Option<usize>,
) -> Result<usize, String> {
    let end = 0x0200 + upload;
    let inside = echo_start.is_some_and(|s| s >= 0x0200 && s + echo <= end);
    let named = parts + if inside { echo } else { 0 };
    upload
        .checked_sub(named)
        .ok_or_else(|| format!("{name} parts total {named} B, more than its {upload} B upload"))
}

fn expect_voices(name: &str, code: &[u8], declared: u8) -> Result<u8, String> {
    let found = srcn_voices(code);
    if found != declared {
        return Err(format!(
            "{name} driver selects {found} voice sources, the report declares {declared}"
        ));
    }
    Ok(declared)
}

/// Option A Signal Voice from the bank `signal_voice::build_apu_bank` builds.
fn signal_voice_report(repo: &Path) -> Result<ApuPackReport, String> {
    let name = "Option A Signal Voice (#8)";
    let (bank, sig) = signal_voice::build_apu_bank(repo)?;
    let code = bank.get(..sig.driver_bytes).ok_or("Signal Voice driver exceeds its bank")?;
    Ok(ApuPackReport {
        name,
        zp_stack: 512,
        driver: sig.driver_bytes,
        dir_tables: sig.dir_and_tables_bytes,
        model: 0,
        samples: sig.voiced_brr_bytes + sig.burst_brr_bytes,
        echo: sig.echo_bytes,
        upload: Some(bank.len()),
        voices: expect_voices(name, code, 3)?,
        timer_hz: timer0_hz(code)?,
        min_step_ms: 15.625,
        max_step_cycles: Some(640),
        measured_steps: 0,
        budget_cycles: 16_000,
        bytes_from: Evidence::Measured,
        cycles_from: Evidence::Estimate,
    })
}

/// Super Pulse Deck with Glass Echo from the upload `pulse::bank(true)` builds.
/// The upload spans `$0200..$2fff` and contains the echo ring.
fn pulse_report() -> Result<ApuPackReport, String> {
    let name = "Super Pulse Deck + Glass Echo (#13)";
    let image = pulse::bank(true)?;
    let clock = sound::assemble(include_str!("../../../src/audio/pulse_clock.spcasm"))?;
    let step = sound::assemble(&format!(
        "call $1d00\n{}",
        include_str!("../../../src/audio/pulse_step.spcasm")
    ))?;
    let echo_code = sound::assemble(include_str!("../../../src/audio/pulse_echo.spcasm"))?;
    let send = sound::assemble(include_str!("../../../src/audio/pulse_echo_send.spcasm"))?;
    let setup = image.get(0x100..0x200).ok_or("Pulse Deck upload has no setup page")?;
    let mut driver = placed(&image, 0, &clock, "Pulse Deck clock")?
        + code_extent(setup)
        + placed(&image, 0x200, &step, "Pulse Deck step")?
        + placed(&image, 0x1a00, &echo_code, "Pulse Deck echo setup")?
        + placed(&image, 0x1b00, &send, "Pulse Deck echo send")?;
    // Four trigger-select stubs, 64 bytes apart, at ARAM $0800.
    for stub in image.get(0x600..0x700).ok_or("Pulse Deck upload has no stub page")?.chunks(64) {
        driver += code_extent(stub);
    }
    let (first, samples) = brr_walk(&image, 0x300, 4)?;
    // Whole pages of step, pitch and trigger tables run from $0600 to the
    // first sample. One of those pages holds the stubs counted above.
    let model = first
        .checked_sub(0x500)
        .ok_or("Pulse Deck samples start inside the table pages")?;
    let echo = echo_ring_bytes(&echo_code)?;
    let echo_start = echo_ring_start(&echo_code);
    check_span(name, image.len(), echo_start, echo)?;
    Ok(ApuPackReport {
        name,
        zp_stack: 512,
        driver,
        dir_tables: upload_remainder(name, image.len(), driver + model + samples, echo, echo_start)?,
        model,
        samples,
        echo,
        upload: Some(image.len()),
        voices: expect_voices(name, setup, 4)?,
        timer_hz: timer0_hz(&clock)?,
        min_step_ms: 125.0,
        max_step_cycles: Some(780),
        measured_steps: 0,
        budget_cycles: 128_000,
        bytes_from: Evidence::Measured,
        cycles_from: Evidence::Estimate,
    })
}

/// Afterimage Sessions from the upload `afterimage::bank` builds.
fn afterimage_report() -> Result<ApuPackReport, String> {
    let name = "Afterimage Sessions (#52)";
    let image = afterimage::bank()?;
    let clock = sound::assemble(include_str!("../../../src/audio/afterimage_clock.spcasm"))?;
    let step = sound::assemble(include_str!("../../../src/audio/afterimage_step.spcasm"))?;
    let tine = sound::assemble(include_str!("../../../src/audio/afterimage_tine.spcasm"))?;
    let glass = sound::assemble(include_str!("../../../src/audio/afterimage_glass.spcasm"))?;
    let setup = image.get(0x100..0x200).ok_or("Afterimage upload has no setup page")?;
    let driver = placed(&image, 0, &clock, "Afterimage clock")?
        + code_extent(setup)
        + placed(&image, 0x200, &step, "Afterimage step")?
        + placed(&image, 0x310, &tine, "Afterimage tine")?
        + placed(&image, 0x350, &glass, "Afterimage glass")?;
    let (first, samples) = brr_walk(&image, 0x300, 4)?;
    // Six 256-step score pages run from $0600 to the first sample.
    let model = first
        .checked_sub(0x400)
        .ok_or("Afterimage samples start inside the score pages")?;
    let echo = echo_ring_bytes(setup)?;
    let echo_start = echo_ring_start(setup);
    check_span(name, image.len(), echo_start, echo)?;
    Ok(ApuPackReport {
        name,
        zp_stack: 512,
        driver,
        dir_tables: upload_remainder(name, image.len(), driver + model + samples, echo, echo_start)?,
        model,
        samples,
        echo,
        upload: Some(image.len()),
        voices: expect_voices(name, setup, 4)?,
        timer_hz: timer0_hz(&clock)?,
        min_step_ms: 131.25,
        max_step_cycles: Some(720),
        measured_steps: 0,
        budget_cycles: 134_400,
        bytes_from: Evidence::Measured,
        cycles_from: Evidence::Estimate,
    })
}

/// A Good Measure studio band from the image `measure::band::bank` builds.
/// The echo ring sits outside the upload.
fn good_measure_report(repo: &Path) -> Result<ApuPackReport, String> {
    use crate::measure::band;
    let name = "A Good Measure Studio Band (#40-#43)";
    let raw = sfc::read_capped(&repo.join("src/audio/measure_band.spcasm"), 262_144)?;
    let src = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let bank = band::bank(src)?;
    let code = bank
        .image
        .get(..bank.driver_bytes)
        .ok_or("Good Measure driver exceeds its image")?;
    let samples: usize = bank.sample_bytes.iter().sum();
    // The song image region runs from `band::SONG` to the first sample.
    let model = bank
        .image
        .len()
        .checked_sub(samples + usize::from(band::SONG - band::ORIGIN))
        .ok_or("Good Measure samples exceed the image")?;
    let echo = echo_ring_bytes(code)?;
    let echo_start = echo_ring_start(code);
    check_span(name, bank.image.len(), echo_start, echo)?;
    Ok(ApuPackReport {
        name,
        zp_stack: 512,
        driver: bank.driver_bytes,
        dir_tables: upload_remainder(
            name,
            bank.image.len(),
            bank.driver_bytes + model + samples,
            echo,
            echo_start,
        )?,
        model,
        samples,
        echo,
        upload: Some(bank.image.len()),
        // Declared only. This driver sets most voice sources in a loop.
        voices: 8,
        timer_hz: timer0_hz(code)?,
        min_step_ms: 125.0,
        max_step_cycles: Some(1_100),
        measured_steps: 0,
        budget_cycles: 128_000,
        bytes_from: Evidence::Measured,
        cycles_from: Evidence::Estimate,
    })
}

/// The #152 Audio-RAM pack report around an already measured Woodshed row.
/// Five rows take their bytes from built upload images. The ceiling row is a
/// sizing plan with no image behind it.
pub(crate) fn apu_budget_reports_with(
    repo: &Path,
    woodshed: ApuPackReport,
) -> Result<Vec<ApuPackReport>, String> {
    if woodshed.max_step_cycles.is_none() || woodshed.measured_steps == 0 {
        return Err("Woodshed step cycles were not measured before the pack report".into());
    }
    let ceiling = ApuPackReport {
        name: "Woodshed Full Ceiling (16K model + 30K samples)",
        zp_stack: 512,
        driver: woodshed.driver,
        dir_tables: 256,
        model: 16_384,
        samples: 30_720,
        echo: 4_096,
        upload: None,
        voices: 8,
        timer_hz: woodshed.timer_hz,
        min_step_ms: woodshed.min_step_ms,
        max_step_cycles: Some(1_200),
        measured_steps: 0,
        budget_cycles: woodshed.budget_cycles,
        bytes_from: Evidence::Planned,
        cycles_from: Evidence::Planned,
    };
    let reports = vec![
        woodshed,
        ceiling,
        signal_voice_report(repo)?,
        pulse_report()?,
        afterimage_report()?,
        good_measure_report(repo)?,
    ];
    for r in &reports {
        r.slack()?;
        r.cycle_slack_pct()?;
        // A measured figure needs something behind it.
        if (r.bytes_from == Evidence::Measured) != r.upload.is_some()
            || (r.cycles_from == Evidence::Measured) != (r.measured_steps > 0)
        {
            return Err(format!("APURAM pack {:?} evidence labels do not match its data", r.name));
        }
    }
    Ok(reports)
}

/// Measure the Woodshed Trio on the host SPC700 runner, then build the #152 report.
pub(crate) fn apu_budget_reports(repo: &Path) -> Result<Vec<ApuPackReport>, String> {
    let (woodshed, _, _) = verify_ten_minute_spc700(repo)?;
    apu_budget_reports_with(repo, woodshed)
}

/// Count rows by where their bytes and their step cycles come from.
pub(crate) fn evidence_counts(reports: &[ApuPackReport]) -> ([usize; 3], [usize; 3]) {
    let index = |e: Evidence| match e {
        Evidence::Measured => 0,
        Evidence::Estimate => 1,
        Evidence::Planned => 2,
    };
    let mut bytes = [0usize; 3];
    let mut cycles = [0usize; 3];
    for r in reports {
        bytes[index(r.bytes_from)] += 1;
        cycles[index(r.cycles_from)] += 1;
    }
    (bytes, cycles)
}

/// Host verb `spc-budget`: prints the #152 64 KiB APURAM pack report across all packs.
pub(crate) fn run_spc_budget(repo: &Path) -> Result<String, String> {
    let reports = apu_budget_reports(repo)?;
    let (bytes, cycles) = evidence_counts(&reports);
    let steps: usize = reports.iter().map(|r| r.measured_steps).sum();
    let n = reports.len();
    let mut lines = vec![
        format!(
            "APURAM 64 KiB pack report (#152). Bytes: {} of {n} packs measured from built upload images, {} planned. Step cycles: {} of {n} measured on the host SPC700 runner ({steps} steps), {} estimates, {} planned.",
            bytes[0], bytes[2], cycles[0], cycles[1], cycles[2]
        ),
        format!(
            "{:<48} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>3} {:>4} {:>7} {:>6} {:>7} {:>7}  {:<8} {:<8}",
            "Pack", "Drv", "Model", "BRR", "Echo", "Other", "Total", "Slack", "Upload", "Vx", "Hz",
            "StepMs", "MaxCyc", "Budget", "CycSlk", "Bytes", "Cycles"
        ),
    ];
    for r in &reports {
        let upload = r.upload.map_or_else(|| "-".to_string(), |b| b.to_string());
        let max_cycles = r
            .max_step_cycles
            .ok_or_else(|| format!("APURAM pack {:?} has no step cycle figure", r.name))?;
        lines.push(format!(
            "{:<48} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>3} {:>4} {:>7.1} {:>6} {:>7} {:>6.1}%  {:<8} {:<8}",
            r.name,
            r.driver,
            r.model,
            r.samples,
            r.echo,
            r.zp_stack + r.dir_tables,
            r.total(),
            r.slack()?,
            upload,
            r.voices,
            r.timer_hz,
            r.min_step_ms,
            max_cycles,
            r.budget_cycles,
            r.cycle_slack_pct()?,
            r.bytes_from.tag(),
            r.cycles_from.tag()
        ));
    }
    lines.extend(
        [
            "Notes:",
            "- Total = Drv + Model + BRR + Echo + Other. Other is 512 B of zero page and stack plus directory, small tables and padding.",
            "- Woodshed Trio and Signal Voice itemize the bytes their builders place. Pulse Deck, Afterimage and A Good Measure count every byte of the upload, so Other includes page padding.",
            "- Upload is the length of the built image loaded at $0200. A planned row has no image.",
            "- A measured MaxCyc is the worst step the host SPC700 runner executed, from the tick reload to the position advance, with no pad commands sent. The poll before and the return after are outside it. Parity tier: host runner only, no emulator or hardware timing.",
            "- MaxCyc on estimate and planned rows is an authored figure that nothing measured. So are StepMs and Budget on those rows.",
            "- Woodshed StepMs and Budget are the 12-tick short swing eighth at the fastest tempo preset in the resident model. Hz is the timer 0 rate the driver code loads at boot.",
            "- Vx is the declared voice count, cross-checked against the driver's source selects on every measured row except A Good Measure.",
        ]
        .map(String::from),
    );
    Ok(lines.join("\n"))
}

/// Build the 2bpp Woodshed chart lettering bank (50 glyphs x 16 B = 800 B).
fn build_font_2bpp() -> Vec<u8> {
    let letters = scene_tiles::lettering();
    let digits: [[u8; 8]; 10] = [
        [0x70, 0x88, 0x98, 0xa8, 0xc8, 0x88, 0x70, 0], // 0
        [0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70, 0], // 1
        [0x70, 0x88, 0x08, 0x30, 0x40, 0x80, 0xf8, 0], // 2
        [0x70, 0x88, 0x08, 0x30, 0x08, 0x88, 0x70, 0], // 3
        [0x10, 0x30, 0x50, 0x90, 0xf8, 0x10, 0x10, 0], // 4
        [0xf8, 0x80, 0xf0, 0x08, 0x08, 0x88, 0x70, 0], // 5
        [0x38, 0x40, 0xf0, 0x88, 0x88, 0x88, 0x70, 0], // 6
        [0xf8, 0x08, 0x10, 0x20, 0x40, 0x40, 0x40, 0], // 7
        [0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70, 0], // 8
        [0x70, 0x88, 0x88, 0x78, 0x08, 0x10, 0xe0, 0], // 9
    ];
    let syms: [[u8; 8]; 5] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0], // 37 ':'
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0], // 38 '-'
        [0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0], // 39 '|'
        [0x20, 0xa8, 0x70, 0xf8, 0x70, 0xa8, 0x20, 0], // 40 '*'
        [0x00, 0x00, 0x00, 0x30, 0x30, 0x00, 0x00, 0], // 41 '.'
    ];
    let mut out = Vec::with_capacity(50 * 16);
    for g in letters {
        out.extend_from_slice(&g); // 0..26 (blank, A..Z)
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

fn assemble_woodshed(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("woodshed-build")?;
    let obj = temp.path().join("woodshed.o");
    let linked = temp.path().join("woodshed.sfc");
    let src = repo.join("examples/woodshed/woodshed.s");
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
        ca_args.push("WOODSHED_EXHIROM");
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Woodshed ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Woodshed ROM missing marker".into());
    }
    Ok(rom)
}

/// Build playable Woodshed ROM on either 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<(Vec<u8>, ApuPackReport), String> {
    let (apu, report) = build_apu_bank(repo)?;
    let font = build_font_2bpp();
    let mut rom = assemble_woodshed(repo, exhirom)?;

    let (profile, map, expected_bytes) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected_bytes {
        return Err(format!(
            "Woodshed ROM size {} != expected {expected_bytes}",
            rom.len()
        ));
    }

    // Place SPC700 audio bank at $C1:0000 (file offset 0x01_0000 on HiROM4M, 0x01_0000 on ExHiROM6M).
    let apu_off = 0x01_0000usize;
    let apu_len = u16::try_from(apu.len()).map_err(|_| "Woodshed APU bank exceeds 64 KiB")?;
    rom[apu_off..apu_off + 2].copy_from_slice(&apu_len.to_le_bytes());
    rom[apu_off + 2..apu_off + 2 + apu.len()].copy_from_slice(&apu);

    // Place 2bpp font at $C2:0000 (file offset 0x02_0000).
    let font_off = 0x02_0000usize;
    rom[font_off..font_off + font.len()].copy_from_slice(&font);

    // Place cold archive signature ("WD" = $5744) at $C3:0000 (HiROM4M) or upper SlowROM $41:0000 (ExHiROM6M, file 0x41_0000).
    let cold_off = if exhirom { 0x41_0000usize } else { 0x03_0000usize };
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());

    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    profile.verify(&rom)?;
    Ok((rom, report))
}

/// Build command target `build --target woodshed [--exhirom]`.
pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let exhirom = args.iter().any(|a| a == "--exhirom");
    let force = args.iter().any(|a| a == "--force");
    let (rom, report) = build_rom(repo, exhirom)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} ({}, {}, ARAM {} B / {} B slack, 2 KiB resident model)",
        out.display(),
        if exhirom { "ExHiROM 6M" } else { "HiROM 4M" },
        &sfc::sha256_hex(&rom)[..12],
        report.total(),
        report.slack()?
    ))
}

/// Verify one Woodshed board profile (4 MiB HiROM or 6 MiB ExHiROM) on the live libretro core.
fn check_woodshed_board(
    core: &Path,
    rom: &[u8],
    expect_board: u8,
) -> Result<(Vec<BeatEvent>, u16, u16), String> {
    let route = |f: u32| match f {
        110..=112 => BTN_L,      // bar-line drum fill cue
        200..=202 => BTN_A,      // pad solo vibraphone call + trading-fours response
        310..=312 => BTN_UP,     // tempo shift 120 -> 144 BPM at bar line
        430..=432 => BTN_SELECT, // toggle generative model OFF -> authored loop control
        _ => 0,
    };
    let (run, audio) = emu::drive_audio(core, rom, 560, route)?;
    let w = run.wram_prefix(0x0800)?;
    let canary = u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]);
    let ready = w[W_READY];
    let board = w[W_BOARD_KIND];
    let cold = u16::from_le_bytes([w[W_COLD_SIG], w[W_COLD_SIG + 1]]);
    let work_cnt = u16::from_le_bytes([w[W_WORK_CNT], w[W_WORK_CNT + 1]]);
    let log_cnt = u16::from_le_bytes([w[W_LOG_COUNT], w[W_LOG_COUNT + 1]]) as usize;
    let model_on = w[W_MODEL_ON];
    let tempo_idx = w[W_TEMPO_IDX];
    let fill_sent = w[W_FILL_SENT];
    let solo_sent = w[W_SOLO_SENT];

    if canary != CANARY_VAL || ready != 1 || board != expect_board || cold != COLD_SIG {
        return Err(format!(
            "Woodshed {expect_board}M boot state failed: canary=${canary:04x} ready={ready} board={board} cold=${cold:04x}"
        ));
    }
    if work_cnt < 100 {
        return Err(format!(
            "Woodshed {expect_board}M 65816 heavy compute count too low: {work_cnt}"
        ));
    }
    if fill_sent == 0 || solo_sent == 0 || tempo_idx != 2 || model_on != 0 {
        return Err(format!(
            "Woodshed {expect_board}M pad controls missed: fill={fill_sent} solo={solo_sent} tempo={tempo_idx} model={model_on}"
        ));
    }
    if log_cnt < 16 {
        return Err(format!(
            "Woodshed {expect_board}M logged only {log_cnt} beats (expected >= 16)"
        ));
    }

    let mut events = Vec::with_capacity(log_cnt);
    let mut saw_gen = false;
    let mut saw_auth = false;
    let mut saw_fill = false;
    let mut saw_trade = false;
    for i in 0..log_cnt {
        let off = W_BEAT_LOG + i * 4;
        let seq = w[off];
        let bb = w[off + 1];
        let cf = w[off + 2];
        let want_seq = (i + 1) as u8;
        if seq != want_seq {
            return Err(format!(
                "Woodshed {expect_board}M dropped beat at entry {i}: got seq={seq} want {want_seq}"
            ));
        }
        if cf & 0x80 != 0 {
            saw_gen = true;
        } else {
            saw_auth = true;
        }
        if cf & 0x20 != 0 {
            saw_fill = true;
        }
        if cf & 0x40 != 0 {
            saw_trade = true;
        }
        events.push(BeatEvent {
            beat_seq: seq,
            bar_beat: bb,
            cell_flags: cf,
            bass_cell: cf & 0x1f,
        });
    }
    if !saw_gen || !saw_auth || !saw_fill || !saw_trade {
        return Err(format!(
            "Woodshed {expect_board}M missing live musical modes: gen={saw_gen} auth={saw_auth} fill={saw_fill} trade={saw_trade}"
        ));
    }

    // Verify opening beats (prior to interactive L/A/Select cues) match WoodshedRef bit for bit!
    let mut rref = WoodshedRef::new(SEED_INIT);
    for (i, ev) in events.iter().take(4).enumerate() {
        let want = rref.next_beat((i % 4) as u8);
        if *ev != want {
            return Err(format!(
                "Woodshed {expect_board}M opening beat {i} diverged from Rust ref: got {ev:?} vs want {want:?}"
            ));
        }
    }
    // Verify every single bar in authored mode matches AUTH_BASS[bar] exactly!
    for ev in &events {
        let bar = usize::from(ev.bar_beat >> 2);
        let grp = usize::from(CHART_GRP[bar]);
        if ev.cell_flags & 0x80 == 0 {
            if ev.bass_cell != AUTH_BASS[bar] {
                return Err(format!(
                    "Woodshed {expect_board}M authored control bar {bar} bass cell {} != {}",
                    ev.bass_cell, AUTH_BASS[bar]
                ));
            }
        } else if !(grp * 8..grp * 8 + 8).contains(&usize::from(ev.bass_cell)) {
            return Err(format!(
                "Woodshed {expect_board}M generative bar {bar} chose illegal chord cell {}",
                ev.bass_cell
            ));
        }
    }

    let peak_l = audio
        .samples
        .iter()
        .map(|p| p[0].unsigned_abs())
        .max()
        .unwrap_or(0);
    let peak_r = audio
        .samples
        .iter()
        .map(|p| p[1].unsigned_abs())
        .max()
        .unwrap_or(0);
    if !(1_200..32_400).contains(&peak_l) || !(1_200..32_400).contains(&peak_r) {
        return Err(format!(
            "Woodshed {expect_board}M stereo peaks out of clean range: L={peak_l} R={peak_r}"
        ));
    }
    Ok((events, work_cnt, peak_l.max(peak_r)))
}

/// Wave 16A `#13` & `#52` live verification:
/// - Pulse Deck (`#13`): one-bar live variation + bass pin + mid-bar undo with exact downbeat recovery.
/// - Afterimage Sessions (`#52`): full 16-bar (256-step) unattended Take 1 (kick-led) vs Take 2 (held)
///   section contrast (breakdown drop + returning hook shift) against a fixed 2-bar short-loop control.
fn check_pulse_and_afterimage_wave16(repo: &Path, core: &Path) -> Result<String, String> {
    // 1. Pulse Deck (#13): build stock echo ROM and run live one-bar fill + undo downbeat recovery check.
    let pulse_rom = pulse::image_bytes(repo, true)?;
    let pulse_route = |f: u32| match f {
        62..=64 => 1 << 9, // X: pin bass
        75..=77 => 1 << 8, // A: queue one-bar answer variation
        170..=172 => 1,    // B: undo variation cleanly for next downbeat
        _ => 0,
    };
    let (prun, paudio) = emu::drive_audio(core, &pulse_rom, 340, pulse_route)?;
    let p_peak = paudio
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    // Verify exact Pulse Deck step log ($40 count, $1000 4-byte [frame_lo, frame_hi, step, mode]):
    let pw = prun.wram_prefix(0x1240)?;
    let step_cnt = usize::from(u16::from_le_bytes([pw[0x40], pw[0x41]]));
    if !(20..=144).contains(&step_cnt) || !(1_000..32_500).contains(&p_peak) {
        return Err(format!(
            "Pulse Deck #13 live fill/undo check failed: peak={p_peak}, steps={step_cnt}"
        ));
    }
    let steps: Vec<(u8, u8)> = pw[0x1000..0x1000 + 4 * step_cnt]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|r| (r[2], r[3]))
        .collect();
    // Verify zero dropped steps and that every mode commit/undo lands cleanly on a bar downbeat (step % 16 == 0).
    let mut mode_commits = 0usize;
    for pair in steps.windows(2) {
        let (p_step, p_mode) = pair[0];
        let (n_step, n_mode) = pair[1];
        if n_step != (p_step + 1) % 128 {
            return Err(format!(
                "Pulse Deck #13 dropped step across live fill/undo: {p_step} -> {n_step}"
            ));
        }
        if n_mode != p_mode {
            if !n_step.is_multiple_of(16) {
                return Err(format!(
                    "Pulse Deck #13 mode switch {p_mode}->{n_mode} off downbeat at step {n_step}"
                ));
            }
            mode_commits += 1;
        }
    }
    if mode_commits < 2 {
        return Err(format!(
            "Pulse Deck #13 expected fill + undo downbeat commits (>= 2), got {mode_commits}"
        ));
    }

    // 2. Afterimage Sessions (#52): unattended 16-bar structure check comparing Take 1 (kick-led)
    // vs Take 2 (held return) vs a 2-bar fixed short-loop control!
    let mut take1_drop_hits = 0usize;
    let mut take2_drop_hits = 0usize;
    let mut breakdown_hits = 0usize;
    let mut return_hits = 0usize;
    let mut loop_ctrl_break_hits = 0usize;
    for step in 0..256usize {
        let bar = step / 16;
        let (m1, _, _) = afterimage::score(step, false);
        let (m2, _, _) = afterimage::score(step, true);
        let (mloop, _, _) = afterimage::score(step % 32, false); // fixed 2-bar short-loop control
        let cnt1 = m1.count_ones() as usize;
        if (6..=7).contains(&bar) {
            breakdown_hits += cnt1;
            loop_ctrl_break_hits += mloop.count_ones() as usize;
        }
        if (8..=11).contains(&bar) {
            return_hits += cnt1;
        }
        if (8..=9).contains(&bar) {
            if m1 & 1 != 0 {
                take1_drop_hits += 1;
            }
            if m2 & 1 != 0 {
                take2_drop_hits += 1;
            }
        }
    }
    if breakdown_hits * 3 >= return_hits
        || breakdown_hits >= loop_ctrl_break_hits
        || take1_drop_hits != 8
        || take2_drop_hits != 0
    {
        return Err(format!(
            "Afterimage #52 structure check failed: break={breakdown_hits} loop_ctrl={loop_ctrl_break_hits} ret={return_hits} k1={take1_drop_hits} k2={take2_drop_hits}"
        ));
    }
    // Live emulator spot-check on Afterimage Sessions Take 1 across active groove.
    let ai_rom = afterimage::image_bytes(repo)?;
    let (_, ai_audio) = emu::drive_audio(
        core,
        &ai_rom,
        240,
        |f| if (65..=67).contains(&f) { 1 << 8 } else { 0 },
    )?;
    let ai_peak = ai_audio
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    if !(1_000..32_500).contains(&ai_peak) {
        return Err(format!("Afterimage #52 live peak {ai_peak} out of range"));
    }

    Ok(format!(
        "pulse-echo {step_cnt} steps (0 dropped, {mode_commits} bar commits, peak={p_peak}) | afterimage 16-bar break={breakdown_hits} vs loop={loop_ctrl_break_hits} / drop={return_hits} (kick-led {take1_drop_hits} vs held {take2_drop_hits}, peak={ai_peak})"
    ))
}

/// Run `woodshed-check --core <libretro.so>`: verifies #152 (APURAM pack report + 10-min
/// 1,200-beat SPC700 reference parity with 75/75 unique 4-bar bass lines), #161 (live 4 MiB
/// HiROM + 6 MiB ExHiROM dual-board replay under heavy 65816 load with 0 dropped beats),
/// #13 (Pulse Deck fill/undo + echo), and #52 (Afterimage 16-bar structure vs short-loop control).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("woodshed-check requires --core <libretro.so>")?;

    // 1. APURAM pack budget report (#152) + 10-minute 1,200-beat SPC700 verification
    let (ws_rep, unique_4bars, sdsp_peak) = verify_ten_minute_spc700(repo)?;
    let reports = apu_budget_reports_with(repo, ws_rep.clone())?;
    let (byte_rows, _) = evidence_counts(&reports);
    let worst_step = ws_rep.max_step_cycles.ok_or("Woodshed step cycles not measured")?;

    // 2. Build and verify BOTH 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (#161)
    let (rom_4m, _) = build_rom(repo, false)?;
    let (rom_6m, _) = build_rom(repo, true)?;
    let (ev_4m, work_4m, peak_4m) = check_woodshed_board(&core, &rom_4m, 4)?;
    let (ev_6m, work_6m, peak_6m) = check_woodshed_board(&core, &rom_6m, 6)?;
    if ev_4m != ev_6m {
        return Err(format!(
            "Woodshed 4M ({} beats) vs 6M ({} beats) telemetry diverged",
            ev_4m.len(),
            ev_6m.len()
        ));
    }

    // 3. Wave 16A Pulse Deck (#13) + Afterimage Sessions (#52) live checks
    let pa_summary = check_pulse_and_afterimage_wave16(repo, &core)?;

    Ok(format!(
        "woodshed-check 4M:{} 6M:{} OK (ARAM {} B <= 64 KiB, {} packs byte-measured + {} planned, slack {} B) | 10-min SPC700 host run: worst step {worst_step} of {} cycles over {} steps, 1200/1200 ref-exact beats, {unique_4bars}/75 unique 4-bar bass lines, S-DSP peak={sdsp_peak} | live 4M/6M: {} beats (0 dropped), 65816 work={work_4m}/{work_6m}, peak={peak_4m}/{peak_6m} | {pa_summary}",
        &sfc::sha256_hex(&rom_4m)[..12],
        &sfc::sha256_hex(&rom_6m)[..12],
        ws_rep.total(),
        byte_rows[0],
        byte_rows[2],
        ws_rep.slack()?,
        ws_rep.budget_cycles,
        ws_rep.measured_steps,
        ev_4m.len(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn woodshed_ten_minute_spc700_and_apuram_budget_pass() {
        let repo = repo();
        let (rep, unique, peak) = verify_ten_minute_spc700(&repo).unwrap();
        assert_eq!(rep.model, 2_048);
        assert_eq!(unique, 75);
        assert!(peak > 1_500);
        // The step figure comes from the runner, with thousands of steps behind it.
        let worst = rep.max_step_cycles.unwrap();
        assert!(rep.measured_steps >= 2 * 1_199, "{} steps", rep.measured_steps);
        assert!(worst > 100 && worst < rep.budget_cycles, "{worst} cycles");
        assert_eq!(rep.budget_cycles, 12 * 94 * 128);

        let reports = apu_budget_reports_with(&repo, rep.clone()).unwrap();
        assert_eq!(reports.len(), 6);
        for r in &reports {
            assert!(r.total() <= ARAM_TOTAL, "{} exceeds 64 KiB", r.name);
            // Nothing is called measured without an image or a run behind it.
            assert_eq!(r.bytes_from == Evidence::Measured, r.upload.is_some(), "{}", r.name);
            assert_eq!(r.cycles_from == Evidence::Measured, r.measured_steps > 0, "{}", r.name);
        }
        let (bytes, cycles) = evidence_counts(&reports);
        assert_eq!(bytes, [5, 0, 1]);
        assert_eq!(cycles, [1, 4, 1]);
        assert_eq!(reports[0].max_step_cycles, Some(worst));
    }

    #[test]
    fn step_probe_follows_the_driver_code_it_runs() {
        let (bank, _) = build_apu_bank(&repo()).unwrap();
        let fast = fast_clock_bank(&bank).unwrap();
        let (base, steps) = measure_step_bursts(&fast, 48).unwrap();
        assert!(steps >= 2 * 47, "{steps} steps");
        // Planted slow step: sixteen LFSR rounds per call instead of four
        // (`mov y,#$04` before `mov a,lfsr_hi`). The worst step must grow.
        let mut slow = fast.clone();
        let at = slow
            .windows(4)
            .position(|w| w == [0x8d, 0x04, 0xe4, 0x14])
            .expect("LFSR round count");
        slow[at + 1] = 0x10;
        let (planted, _) = measure_step_bursts(&slow, 48).unwrap();
        assert!(planted > base + 200, "planted {planted} against {base}");
    }

    #[test]
    fn planted_budget_failures_are_rejected() {
        let (_, mut rep) = build_apu_bank(&repo()).unwrap();
        // Not measured yet: no cycle slack, and no pack report.
        assert!(rep.cycle_slack_pct().is_err());
        assert!(apu_budget_reports_with(&repo(), rep.clone()).is_err());
        // A step longer than its deadline fails instead of printing 0% slack.
        rep.max_step_cycles = Some(rep.budget_cycles + 1);
        rep.measured_steps = 1;
        assert!(rep.cycle_slack_pct().is_err());
        assert!(apu_budget_reports_with(&repo(), rep.clone()).is_err());
        rep.max_step_cycles = Some(rep.budget_cycles);
        assert_eq!(rep.cycle_slack_pct().unwrap(), 0.0);
        // A pack one byte over 64 KiB fails.
        rep.samples += rep.slack().unwrap() + 1;
        assert!(rep.slack().is_err());
    }

    #[test]
    fn image_scans_reject_planted_layout_faults() {
        // EDL 2 then ESA $20, as a driver writes them.
        let code = [0x8f, 0x7d, 0xf2, 0x8f, 0x02, 0xf3, 0x8f, 0x6d, 0xf2, 0x8f, 0x20, 0xf3];
        assert_eq!(echo_ring_bytes(&code).unwrap(), 4_096);
        assert_eq!(echo_ring_start(&code), Some(0x2000));
        assert!(echo_ring_bytes(&code[6..]).is_err());
        assert!(timer0_hz(&code).is_err());
        assert_eq!(timer0_hz(&[0x8f, 0x7d, 0xfa]).unwrap(), 64);
        // An upload that stops inside its echo ring, and one past 64 KiB.
        assert!(check_span("planted", 0x2000, Some(0x2000), 4_096).is_err());
        assert!(check_span("planted", 0x10000, None, 0).is_err());
        assert!(check_span("planted", 0x2e00, Some(0x2000), 4_096).is_ok());
        // Two samples of two blocks each from $0210, then a directory entry that skips a byte.
        let mut image = vec![0u8; 0x40];
        image[0..2].copy_from_slice(&0x0210u16.to_le_bytes());
        image[4..6].copy_from_slice(&0x0222u16.to_le_bytes());
        image[0x10 + 9] = 1;
        image[0x22 + 9] = 1;
        assert_eq!(brr_walk(&image, 0, 1).unwrap(), (0x10, 18));
        assert_eq!(brr_walk(&image, 0, 2).unwrap(), (0x10, 36));
        image[4] = 0x23;
        assert!(brr_walk(&image, 0, 2).is_err());
        // A sample with no END block runs off the upload.
        image[0x10 + 9] = 0;
        image[0x22 + 9] = 0;
        assert!(brr_walk(&image, 0, 1).is_err());
        assert!(placed(&image, 0x3e, &[0, 0, 0], "planted").is_err());
        assert!(upload_remainder("planted", 100, 101, 0, None).is_err());
    }
}
