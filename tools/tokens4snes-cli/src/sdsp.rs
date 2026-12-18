//! Independent original Apache-2.0 Rust S-DSP audio model and cycle-accurate
//! SPC700 mini-interpreter (#99, speech.md H2/T11).
//!
//! Renders any SPC700 audio program or saved `SongRecipe` directly to 32 kHz
//! 16-bit stereo PCM without invoking a libretro emulator core, and logs every
//! S-DSP register write with its SPC700 cycle timestamp.
//!
//! Provenance (speech.md T11): the 4-tap Gaussian interpolation kernel is
//! derived analytically in this file and normalized to sum to 2048 at every
//! phase; no third-party or copyleft lookup tables are copied.

use crate::save_slots::SongRecipe;
use crate::{afterimage, emu, flag_path, measure, pulse, rombuild, sfc, spc700, voice};
use std::path::Path;

/// S-DSP output sample rate (Hz) and SPC700 clock rate (Hz).
pub(crate) const DSP_HZ: u32 = 32_000;
pub(crate) const SPC_HZ: u64 = 1_024_000;
const CYCLES_PER_SAMPLE: u64 = SPC_HZ / DSP_HZ as u64; // 32

// Pre-registered objective parity tolerances (#99, docs/verification.md).
// Never loosened to make a failing check pass.
pub(crate) const MAX_PITCH_REL_ERR: f64 = 0.025; // <= 2.5% dominant frequency error
pub(crate) const MIN_ENV_CORR: f64 = 0.85; // >= 0.85 Pearson r on 10 ms RMS envelopes
pub(crate) const MAX_LSD_DB: f64 = 6.0; // <= 6.0 dB log-spectral distance (125..4000 Hz)
pub(crate) const MIN_RMS_RATIO: f64 = 0.65;
pub(crate) const MAX_RMS_RATIO: f64 = 1.55;

/// Hardware global rate-counter period and phase-offset tables (32 rates, period 30720).
const RATE_PERIOD: [u32; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40,
    32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];
const RATE_OFFSET: [u32; 32] = [
    0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0,
    1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0,
];
const GLOBAL_COUNTER_MOD: u32 = 30_720;

/// Analytically derived 256-phase 4-tap Gaussian interpolation table (Apache-2.0).
/// Each phase row sums to exact 2048 (`1 << 11`) with symmetric endpoints.
fn build_gaussian_taps() -> [[i32; 4]; 256] {
    // Bandwidth sigma = 0.54 samples approximates the S-DSP low-pass Gaussian kernel
    // analytically with zero copied ROM or emulator tables (speech.md T11).
    let sigma = 0.54f64;
    let inv2s2 = -0.5 / (sigma * sigma);
    let mut raw = [0.0f64; 512];
    for (k, slot) in raw.iter_mut().enumerate() {
        if k == 0 {
            *slot = 0.0;
        } else {
            let u = (511.5 - k as f64) / 256.0;
            *slot = (u * u * inv2s2).exp();
        }
    }
    let mut table = [[0i32; 4]; 256];
    for i in 0..256 {
        let w = [raw[255 - i], raw[511 - i], raw[256 + i], raw[i]];
        let sum: f64 = w.iter().sum();
        let mut q = [0i32; 4];
        let mut acc = 0i32;
        for k in 0..4 {
            q[k] = (w[k] * 2048.0 / sum).round() as i32;
            acc += q[k];
        }
        // Absorb rounding residual into the center tap so every phase sums to exact 2048.
        let center = if i < 128 { 1 } else { 2 };
        q[center] += 2048 - acc;
        table[i] = q;
    }
    table
}

/// Fault-injection modes for planted-defect negative controls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FaultMode {
    None,
    PitchScale(f64),
    DisableSrcnLoopSwitch,
    MuteEcho,
    InvertEnvelope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnvMode {
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone)]
struct Voice {
    pitch_cnt: u32,
    brr_addr: u16,
    block_header: u8,
    ring: [i16; 20],
    p1: i32,
    p2: i32,
    env: i32,
    env_mode: EnvMode,
    kon_delay: u8,
    kon_srcn: u8,
    outx: i16,
    active: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            pitch_cnt: 0,
            brr_addr: 0,
            block_header: 0,
            ring: [0; 20],
            p1: 0,
            p2: 0,
            env: 0,
            env_mode: EnvMode::Release,
            kon_delay: 0,
            kon_srcn: 0,
            outx: 0,
            active: false,
        }
    }
}

/// One timestamped write to an S-DSP register (`$F2`/`$F3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DspWrite {
    pub spc_cycle: u64,
    pub reg: u8,
    pub val: u8,
}

/// Independent 8-voice SNES S-DSP synthesizer with BRR, Gaussian interpolation,
/// ADSR/GAIN, PMON, 15-bit LFSR noise (NON), and stereo 8-tap FIR echo.
pub(crate) struct Sdsp {
    regs: [u8; 128],
    voices: [Voice; 8],
    gauss: [[i32; 4]; 256],
    counter: u32,
    noise_lfsr: u16,
    echo_offset: usize,
    echo_len: usize,
    fir_hist_l: [i16; 8],
    fir_hist_r: [i16; 8],
    fir_pos: usize,
    sample_count: u64,
    kon_pending: u8,
    fault: FaultMode,
}

impl Sdsp {
    pub(crate) fn new() -> Self {
        let mut regs = [0u8; 128];
        // Power-on FLG: soft reset + mute + echo writes disabled ($E0).
        regs[0x6c] = 0xe0;
        Self {
            regs,
            voices: std::array::from_fn(|_| Voice::default()),
            gauss: build_gaussian_taps(),
            counter: 0,
            noise_lfsr: 0x4000,
            echo_offset: 0,
            echo_len: 4,
            fir_hist_l: [0; 8],
            fir_hist_r: [0; 8],
            fir_pos: 0,
            sample_count: 0,
            kon_pending: 0,
            fault: FaultMode::None,
        }
    }

    pub(crate) fn with_fault(fault: FaultMode) -> Self {
        let mut dsp = Self::new();
        dsp.fault = fault;
        dsp
    }

    pub(crate) fn read_reg(&self, reg: u8) -> u8 {
        self.regs[usize::from(reg & 0x7f)]
    }

    pub(crate) fn write_reg(&mut self, reg: u8, val: u8) {
        if reg >= 0x80 {
            return;
        }
        let idx = usize::from(reg);
        match idx {
            0x4c => {
                self.regs[0x4c] = val;
                self.kon_pending |= val;
            }
            0x7c => {
                // Any write to ENDX clears all ENDX flags.
                self.regs[0x7c] = 0;
            }
            0x6c => {
                self.regs[0x6c] = val;
                if val & 0x80 != 0 {
                    // Soft reset silences all voices and sets mute + echo disable.
                    for v in &mut self.voices {
                        v.env = 0;
                        v.env_mode = EnvMode::Release;
                        v.active = false;
                        v.kon_delay = 0;
                    }
                    self.kon_pending = 0;
                }
            }
            _ => {
                self.regs[idx] = val;
            }
        }
    }

    fn rate_hit(&self, rate: usize) -> bool {
        let period = RATE_PERIOD[rate & 31];
        period != 0 && (self.counter + RATE_OFFSET[rate & 31]).is_multiple_of(period)
    }

    fn decode_brr_block(aram: &[u8; 65536], addr: u16, v: &mut Voice) {
        let header = aram[usize::from(addr)];
        let shift = header >> 4;
        let filter = (header >> 2) & 3;
        v.block_header = header;
        for i in 0..16 {
            let byte = aram[usize::from(addr.wrapping_add(1 + (i / 2) as u16))];
            let raw_nib = if i % 2 == 0 { byte >> 4 } else { byte & 0x0f };
            let nib = if raw_nib >= 8 {
                i32::from(raw_nib) - 16
            } else {
                i32::from(raw_nib)
            };
            let mut s = if shift <= 12 {
                (nib << shift) >> 1
            } else if nib < 0 {
                -2048
            } else {
                0
            };
            let p1 = v.p1;
            let p2 = v.p2 >> 1;
            match filter {
                1 => {
                    s += p1 >> 1;
                    s += (-p1) >> 5;
                }
                2 => {
                    s += p1;
                    s -= p2;
                    s += p2 >> 4;
                    s += (p1 * -3) >> 6;
                }
                3 => {
                    s += p1;
                    s -= p2;
                    s += (p1 * -13) >> 7;
                    s += (p2 * 3) >> 4;
                }
                _ => {}
            }
            let clamped = s.clamp(-32768, 32767);
            let out = i32::from((clamped * 2) as i16);
            v.p2 = v.p1;
            v.p1 = out;
            v.ring[4 + i] = out as i16;
        }
    }

    fn read_u16_aram(aram: &[u8; 65536], addr: u16) -> u16 {
        let lo = aram[usize::from(addr)];
        let hi = aram[usize::from(addr.wrapping_add(1))];
        u16::from_le_bytes([lo, hi])
    }

    fn key_on_voice(&mut self, vi: usize, aram: &[u8; 65536]) {
        let base = vi * 16;
        let srcn = self.regs[base + 4];
        let dir_base = u16::from(self.regs[0x5d]) << 8;
        let entry = dir_base.wrapping_add(u16::from(srcn) * 4);
        let start_addr = Self::read_u16_aram(aram, entry);
        let v = &mut self.voices[vi];
        v.pitch_cnt = 0;
        v.brr_addr = start_addr;
        v.ring = [0; 20];
        v.p1 = 0;
        v.p2 = 0;
        v.env = 0;
        v.env_mode = EnvMode::Attack;
        v.kon_delay = 5;
        v.kon_srcn = srcn;
        v.active = true;
        self.regs[0x7c] &= !(1 << vi);
        Self::decode_brr_block(aram, start_addr, v);
    }

    fn advance_voice_block(&mut self, vi: usize, aram: &[u8; 65536]) {
        let dir_base = u16::from(self.regs[0x5d]) << 8;
        let current_srcn = self.regs[vi * 16 + 4];
        let fault = self.fault;
        let v = &mut self.voices[vi];
        let prev = [v.ring[16], v.ring[17], v.ring[18], v.ring[19]];
        v.ring[..4].copy_from_slice(&prev);

        let end_flag = v.block_header & 1 != 0;
        let loop_flag = v.block_header & 2 != 0;
        if end_flag {
            self.regs[0x7c] |= 1 << vi;
            if loop_flag {
                let srcn = if fault == FaultMode::DisableSrcnLoopSwitch {
                    v.kon_srcn
                } else {
                    current_srcn
                };
                let entry = dir_base.wrapping_add(u16::from(srcn) * 4 + 2);
                v.brr_addr = Self::read_u16_aram(aram, entry);
                Self::decode_brr_block(aram, v.brr_addr, v);
            } else {
                v.env = 0;
                v.env_mode = EnvMode::Release;
                v.active = false;
                v.ring[4..20].fill(0);
            }
        } else {
            v.brr_addr = v.brr_addr.wrapping_add(9);
            Self::decode_brr_block(aram, v.brr_addr, v);
        }
    }

    fn step_envelope(&mut self, vi: usize) {
        let base = vi * 16;
        let adsr1 = self.regs[base + 5];
        let adsr2 = self.regs[base + 6];
        let gain = self.regs[base + 7];
        let mode = self.voices[vi].env_mode;
        if mode == EnvMode::Release {
            self.voices[vi].env = (self.voices[vi].env - 8).max(0);
            return;
        }
        if adsr1 & 0x80 != 0 {
            let mut env = self.voices[vi].env;
            match mode {
                EnvMode::Attack => {
                    let ar = usize::from(adsr1 & 0x0f);
                    let rate = ar * 2 + 1;
                    if self.rate_hit(rate) {
                        env += if rate == 31 { 1024 } else { 32 };
                        if env >= 0x7e0 {
                            self.voices[vi].env_mode = EnvMode::Decay;
                        }
                    }
                }
                EnvMode::Decay => {
                    let dr = usize::from((adsr1 >> 4) & 0x07);
                    let rate = dr * 2 + 16;
                    if self.rate_hit(rate) {
                        env -= ((env - 1) >> 8) + 1;
                    }
                    let sl = i32::from(adsr2 >> 5);
                    if (env >> 8) <= sl {
                        self.voices[vi].env_mode = EnvMode::Sustain;
                    }
                }
                EnvMode::Sustain => {
                    let sr = usize::from(adsr2 & 0x1f);
                    if self.rate_hit(sr) {
                        env -= ((env - 1) >> 8) + 1;
                    }
                }
                EnvMode::Release => {}
            }
            self.voices[vi].env = env.clamp(0, 0x7ff);
        } else if gain & 0x80 == 0 {
            self.voices[vi].env = i32::from(gain & 0x7f) << 4;
        } else {
            let gmode = (gain >> 5) & 3;
            let rate = usize::from(gain & 0x1f);
            if self.rate_hit(rate) {
                let mut env = self.voices[vi].env;
                match gmode {
                    0 => env -= 32,
                    1 => env -= ((env - 1) >> 8) + 1,
                    2 => env += 32,
                    _ => env += if env < 0x600 { 32 } else { 8 },
                }
                self.voices[vi].env = env.clamp(0, 0x7ff);
            }
        }
    }

    /// Generate one 32 kHz stereo sample pair `[L, R]`.
    pub(crate) fn step_sample(&mut self, aram: &mut [u8; 65536]) -> [i16; 2] {
        // Advance global rate counter (modulo 30720).
        if self.counter == 0 {
            self.counter = GLOBAL_COUNTER_MOD - 1;
        } else {
            self.counter -= 1;
        }

        // Update 15-bit hardware LFSR noise generator.
        let noise_rate = usize::from(self.regs[0x6c] & 0x1f);
        if self.rate_hit(noise_rate) {
            let bit = (self.noise_lfsr ^ (self.noise_lfsr >> 1)) & 1;
            self.noise_lfsr = (self.noise_lfsr >> 1) | (bit << 14);
        }
        let noise_sample = ((self.noise_lfsr << 1) as i16) as i32;

        // S-DSP polls KON/KOFF every 2 samples.
        if self.sample_count.is_multiple_of(2) {
            let koff = self.regs[0x5c];
            let kon = self.kon_pending;
            self.kon_pending = 0;
            for vi in 0..8 {
                if kon & (1 << vi) != 0 {
                    self.key_on_voice(vi, aram);
                } else if koff & (1 << vi) != 0 {
                    self.voices[vi].env_mode = EnvMode::Release;
                }
            }
        }
        self.sample_count += 1;

        let pmon = self.regs[0x2d];
        let non = self.regs[0x3d];
        let eon = self.regs[0x4d];

        let mut main_l: i32 = 0;
        let mut main_r: i32 = 0;
        let mut echo_in_l: i32 = 0;
        let mut echo_in_r: i32 = 0;
        let mut prev_out: i32 = 0;

        for vi in 0..8 {
            let base = vi * 16;
            let raw_pitch =
                i32::from(u16::from_le_bytes([self.regs[base + 2], self.regs[base + 3]]) & 0x3fff);
            let mut pitch = if let FaultMode::PitchScale(scale) = self.fault {
                ((f64::from(raw_pitch) * scale).round() as i32).clamp(0, 0x3fff)
            } else {
                raw_pitch
            };
            if vi > 0 && (pmon & (1 << vi)) != 0 {
                let factor = prev_out >> 5;
                pitch = (pitch + ((factor * pitch) >> 10)).clamp(0, 0x3fff);
            }

            let sample_out = if !self.voices[vi].active {
                0
            } else if self.voices[vi].kon_delay > 0 {
                self.voices[vi].kon_delay -= 1;
                0
            } else {
                let raw = if non & (1 << vi) != 0 {
                    noise_sample
                } else {
                    let s = ((self.voices[vi].pitch_cnt >> 12) as usize).min(15);
                    let phase = ((self.voices[vi].pitch_cnt >> 4) & 0xff) as usize;
                    let g = self.gauss[phase];
                    let v = &self.voices[vi];
                    let acc = ((g[0] * i32::from(v.ring[s])) >> 11)
                        + ((g[1] * i32::from(v.ring[s + 1])) >> 11)
                        + ((g[2] * i32::from(v.ring[s + 2])) >> 11)
                        + ((g[3] * i32::from(v.ring[s + 3])) >> 11);
                    acc.clamp(-32768, 32767) & !1
                };
                self.step_envelope(vi);
                let env_eff = if self.fault == FaultMode::InvertEnvelope {
                    0x7ff - self.voices[vi].env
                } else {
                    self.voices[vi].env
                };
                let out = ((raw * env_eff) >> 11) & !1;
                self.voices[vi].pitch_cnt += pitch as u32;
                while self.voices[vi].pitch_cnt >= 0x10000 {
                    self.voices[vi].pitch_cnt -= 0x10000;
                    self.advance_voice_block(vi, aram);
                    if !self.voices[vi].active {
                        break;
                    }
                }
                out
            };

            self.voices[vi].outx = sample_out as i16;
            self.regs[base + 8] = (self.voices[vi].env >> 4) as u8;
            self.regs[base + 9] = (sample_out >> 8) as u8;
            prev_out = sample_out;

            let vl = i32::from(self.regs[base] as i8);
            let vr = i32::from(self.regs[base + 1] as i8);
            let cl = (sample_out * vl) >> 7;
            let cr = (sample_out * vr) >> 7;
            main_l = (main_l + cl).clamp(-32768, 32767);
            main_r = (main_r + cr).clamp(-32768, 32767);
            if eon & (1 << vi) != 0 {
                echo_in_l = (echo_in_l + cl).clamp(-32768, 32767);
                echo_in_r = (echo_in_r + cr).clamp(-32768, 32767);
            }
        }

        // Stereo echo buffer read & 8-tap FIR filter.
        let esa_base = u16::from(self.regs[0x6d]) << 8;
        let addr = esa_base.wrapping_add(self.echo_offset as u16);
        let el_raw = Self::read_u16_aram(aram, addr) as i16;
        let er_raw = Self::read_u16_aram(aram, addr.wrapping_add(2)) as i16;
        self.fir_hist_l[self.fir_pos] = el_raw >> 1;
        self.fir_hist_r[self.fir_pos] = er_raw >> 1;

        let mut fir_l: i32 = 0;
        let mut fir_r: i32 = 0;
        for tap in 0..8 {
            let coef = i32::from(self.regs[tap * 16 + 0x0f] as i8);
            let idx = (self.fir_pos + 1 + tap) & 7;
            fir_l += (i32::from(self.fir_hist_l[idx]) * coef) >> 6;
            fir_r += (i32::from(self.fir_hist_r[idx]) * coef) >> 6;
        }
        fir_l = fir_l.clamp(-32768, 32767) & !1;
        fir_r = fir_r.clamp(-32768, 32767) & !1;
        self.fir_pos = (self.fir_pos + 1) & 7;

        let (evol_l, evol_r) = if self.fault == FaultMode::MuteEcho {
            (0i32, 0i32)
        } else {
            (i32::from(self.regs[0x2c] as i8), i32::from(self.regs[0x3c] as i8))
        };
        let mvol_l = i32::from(self.regs[0x0c] as i8);
        let mvol_r = i32::from(self.regs[0x1c] as i8);

        let out_l = (((main_l * mvol_l) >> 7) + ((fir_l * evol_l) >> 7)).clamp(-32768, 32767);
        let out_r = (((main_r * mvol_r) >> 7) + ((fir_r * evol_r) >> 7)).clamp(-32768, 32767);

        // Echo writeback unless FLG bit 5 (ECEN) disables echo writes.
        if self.regs[0x6c] & 0x20 == 0 {
            let efb = i32::from(self.regs[0x0d] as i8);
            let wb_l = ((echo_in_l + ((fir_l * efb) >> 7)).clamp(-32768, 32767) & !1) as i16;
            let wb_r = ((echo_in_r + ((fir_r * efb) >> 7)).clamp(-32768, 32767) & !1) as i16;
            let [ll, lh] = wb_l.to_le_bytes();
            let [rl, rh] = wb_r.to_le_bytes();
            aram[usize::from(addr)] = ll;
            aram[usize::from(addr.wrapping_add(1))] = lh;
            aram[usize::from(addr.wrapping_add(2))] = rl;
            aram[usize::from(addr.wrapping_add(3))] = rh;
        }

        // Advance echo ring pointer; EDL reloads on wrap (EDL=0 wraps after 4 bytes).
        self.echo_offset += 4;
        if self.echo_offset >= self.echo_len {
            self.echo_offset = 0;
            let edl = usize::from(self.regs[0x7d] & 0x0f);
            self.echo_len = if edl == 0 { 4 } else { edl * 2048 };
        }

        if self.regs[0x6c] & 0x40 != 0 {
            [0, 0]
        } else {
            [out_l as i16, out_r as i16]
        }
    }
}

// ------------------------------------------------------------ Cycle-Accurate SPC700 Mini-Interpreter

#[derive(Clone, Default)]
struct Timer {
    enabled: bool,
    target: u8,
    stage2: u16,
    out: u8,
}

impl Timer {
    fn tick(&mut self) {
        if !self.enabled {
            return;
        }
        self.stage2 += 1;
        let limit = if self.target == 0 {
            256u16
        } else {
            u16::from(self.target)
        };
        if self.stage2 >= limit {
            self.stage2 = 0;
            self.out = (self.out + 1) & 0x0f;
        }
    }
}

const FLAG_N: u8 = 0x80;
const FLAG_V: u8 = 0x40;
const FLAG_P: u8 = 0x20;
const FLAG_H: u8 = 0x08;
const FLAG_I: u8 = 0x04;
const FLAG_Z: u8 = 0x02;
const FLAG_C: u8 = 0x01;

/// Independent cycle-accurate SPC700 + S-DSP execution harness covering the
/// full instruction set emitted by `crate::spc700`.
pub(crate) struct Spc700Runner {
    pub aram: [u8; 65536],
    pub dsp: Sdsp,
    pub writes: Vec<DspWrite>,
    pub cycle: u64,
    a: u8,
    x: u8,
    y: u8,
    sp: u8,
    pc: u16,
    psw: u8,
    dsp_addr: u8,
    in_ports: [u8; 4],
    out_ports: [u8; 4],
    timers: [Timer; 3],
    t01_div: u64,
    t2_div: u64,
    sample_rem: u64,
}

impl Spc700Runner {
    pub(crate) fn new(entry: u16, fault: FaultMode) -> Self {
        Self {
            aram: [0; 65536],
            dsp: Sdsp::with_fault(fault),
            writes: Vec::new(),
            cycle: 0,
            a: 0,
            x: 0,
            y: 0,
            sp: 0xef,
            pc: entry,
            psw: 0,
            dsp_addr: 0,
            in_ports: [0; 4],
            out_ports: [0; 4],
            timers: [Timer::default(), Timer::default(), Timer::default()],
            t01_div: 0,
            t2_div: 0,
            sample_rem: 0,
        }
    }

    pub(crate) fn load(&mut self, origin: u16, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.aram[usize::from(origin.wrapping_add(i as u16))] = b;
        }
    }

    pub(crate) fn write_cpu_port(&mut self, port: usize, val: u8) {
        self.in_ports[port & 3] = val;
    }

    pub(crate) fn read_spc_port(&self, port: usize) -> u8 {
        self.out_ports[port & 3]
    }

    fn dp_addr(&self, d: u8) -> u16 {
        if self.psw & FLAG_P != 0 {
            0x0100 | u16::from(d)
        } else {
            u16::from(d)
        }
    }

    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0x00f2 => self.dsp_addr,
            0x00f3 => self.dsp.read_reg(self.dsp_addr),
            0x00f4..=0x00f7 => self.in_ports[usize::from(addr - 0x00f4)],
            0x00fd..=0x00ff => {
                let idx = usize::from(addr - 0x00fd);
                let v = self.timers[idx].out;
                self.timers[idx].out = 0;
                v
            }
            _ => self.aram[usize::from(addr)],
        }
    }

    fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x00f1 => {
                for (i, timer) in self.timers.iter_mut().enumerate() {
                    let en = val & (1 << i) != 0;
                    if en && !timer.enabled {
                        timer.stage2 = 0;
                        timer.out = 0;
                    }
                    timer.enabled = en;
                }
                if val & 0x10 != 0 {
                    self.in_ports[0] = 0;
                    self.in_ports[1] = 0;
                }
                if val & 0x20 != 0 {
                    self.in_ports[2] = 0;
                    self.in_ports[3] = 0;
                }
            }
            0x00f2 => {
                self.dsp_addr = val;
            }
            0x00f3 => {
                if self.dsp_addr < 0x80 {
                    self.writes.push(DspWrite {
                        spc_cycle: self.cycle,
                        reg: self.dsp_addr,
                        val,
                    });
                    self.dsp.write_reg(self.dsp_addr, val);
                }
            }
            0x00f4..=0x00f7 => {
                self.out_ports[usize::from(addr - 0x00f4)] = val;
            }
            0x00fa..=0x00fc => {
                self.timers[usize::from(addr - 0x00fa)].target = val;
            }
            _ => {
                self.aram[usize::from(addr)] = val;
            }
        }
    }

    fn fetch8(&mut self) -> u8 {
        let v = self.aram[usize::from(self.pc)];
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch8();
        let hi = self.fetch8();
        u16::from_le_bytes([lo, hi])
    }

    fn set_nz(&mut self, val: u8) {
        self.psw = (self.psw & !(FLAG_N | FLAG_Z))
            | (val & FLAG_N)
            | if val == 0 { FLAG_Z } else { 0 };
    }

    fn set_nz16(&mut self, val: u16) {
        self.psw = (self.psw & !(FLAG_N | FLAG_Z))
            | if val & 0x8000 != 0 { FLAG_N } else { 0 }
            | if val == 0 { FLAG_Z } else { 0 };
    }

    fn set_flag(&mut self, mask: u8, on: bool) {
        if on {
            self.psw |= mask;
        } else {
            self.psw &= !mask;
        }
    }

    fn push(&mut self, val: u8) {
        self.aram[0x0100 | usize::from(self.sp)] = val;
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pop(&mut self) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.aram[0x0100 | usize::from(self.sp)]
    }

    fn read_dp_word(&mut self, d: u8) -> u16 {
        let lo = self.read(self.dp_addr(d));
        let hi = self.read(self.dp_addr(d.wrapping_add(1)));
        u16::from_le_bytes([lo, hi])
    }

    fn cmp_vals(&mut self, lhs: u8, rhs: u8) {
        let diff = lhs.wrapping_sub(rhs);
        self.set_flag(FLAG_C, lhs >= rhs);
        self.set_nz(diff);
    }

    fn adc_vals(&mut self, a: u8, b: u8) -> u8 {
        let c = u16::from(self.psw & FLAG_C);
        let sum = u16::from(a) + u16::from(b) + c;
        let res = sum as u8;
        self.set_flag(FLAG_C, sum > 0xff);
        self.set_flag(FLAG_V, (!(a ^ b) & (a ^ res) & 0x80) != 0);
        self.set_flag(FLAG_H, ((a & 0x0f) + (b & 0x0f) + c as u8) > 0x0f);
        self.set_nz(res);
        res
    }

    fn sbc_vals(&mut self, a: u8, b: u8) -> u8 {
        let borrow = u16::from((self.psw & FLAG_C) ^ 1);
        let diff = i32::from(a) - i32::from(b) - i32::from(borrow);
        let res = diff as u8;
        self.set_flag(FLAG_C, diff >= 0);
        self.set_flag(FLAG_V, ((a ^ b) & (a ^ res) & 0x80) != 0);
        self.set_flag(FLAG_H, (i32::from(a & 0x0f) - i32::from(b & 0x0f) - i32::from(borrow)) >= 0);
        self.set_nz(res);
        res
    }

    fn alu_apply(&mut self, op_kind: u8, lhs: u8, rhs: u8) -> Option<u8> {
        match op_kind {
            0 => {
                let r = lhs | rhs;
                self.set_nz(r);
                Some(r)
            }
            1 => {
                let r = lhs & rhs;
                self.set_nz(r);
                Some(r)
            }
            2 => {
                let r = lhs ^ rhs;
                self.set_nz(r);
                Some(r)
            }
            3 => {
                self.cmp_vals(lhs, rhs);
                None
            }
            4 => Some(self.adc_vals(lhs, rhs)),
            5 => Some(self.sbc_vals(lhs, rhs)),
            _ => unreachable!(),
        }
    }

    fn branch(&mut self, cond: bool) -> u64 {
        let rel = self.fetch8() as i8;
        if cond {
            self.pc = self.pc.wrapping_add(rel as i16 as u16);
            4
        } else {
            2
        }
    }

    fn advance_clocks(&mut self, cycles: u64, pcm_out: &mut Vec<[i16; 2]>) {
        self.cycle += cycles;
        self.t01_div += cycles;
        while self.t01_div >= 128 {
            self.t01_div -= 128;
            self.timers[0].tick();
            self.timers[1].tick();
        }
        self.t2_div += cycles;
        while self.t2_div >= 16 {
            self.t2_div -= 16;
            self.timers[2].tick();
        }
        self.sample_rem += cycles;
        while self.sample_rem >= CYCLES_PER_SAMPLE {
            self.sample_rem -= CYCLES_PER_SAMPLE;
            let pair = self.dsp.step_sample(&mut self.aram);
            pcm_out.push(pair);
        }
    }

    /// Execute one SPC700 instruction and advance timers + S-DSP by its cycle count.
    pub(crate) fn step(&mut self, pcm_out: &mut Vec<[i16; 2]>) -> Result<(), String> {
        let op_pc = self.pc;
        let op = self.fetch8();
        let cycles: u64 = match op {
            0x00 => 2, // NOP
            0x20 => {
                self.set_flag(FLAG_P, false);
                2
            }
            0x40 => {
                self.set_flag(FLAG_P, true);
                2
            }
            0x60 => {
                self.set_flag(FLAG_C, false);
                2
            }
            0x80 => {
                self.set_flag(FLAG_C, true);
                2
            }
            0xed => {
                self.psw ^= FLAG_C;
                3
            }
            0xe0 => {
                self.set_flag(FLAG_V | FLAG_H, false);
                2
            }
            0xa0 => {
                self.set_flag(FLAG_I, true);
                3
            }
            0xc0 => {
                self.set_flag(FLAG_I, false);
                3
            }
            0x6f => {
                let lo = self.pop();
                let hi = self.pop();
                self.pc = u16::from_le_bytes([lo, hi]);
                5
            }
            0x9f => {
                self.a = self.a.rotate_left(4);
                self.set_nz(self.a);
                5
            }
            0xcf => {
                let prod = u16::from(self.y) * u16::from(self.a);
                self.a = prod as u8;
                self.y = (prod >> 8) as u8;
                self.set_nz(self.y);
                9
            }
            0x9e => {
                let ya = (u16::from(self.y) << 8) | u16::from(self.a);
                self.set_flag(FLAG_H, (self.y & 0x0f) >= (self.x & 0x0f));
                self.set_flag(FLAG_V, self.y >= self.x);
                if self.x == 0 {
                    self.a = 0xff;
                    self.y = 0xff;
                } else {
                    self.a = (ya / u16::from(self.x)) as u8;
                    self.y = (ya % u16::from(self.x)) as u8;
                }
                self.set_nz(self.a);
                12
            }
            0x2d => {
                let v = self.a;
                self.push(v);
                4
            }
            0x4d => {
                let v = self.x;
                self.push(v);
                4
            }
            0x6d => {
                let v = self.y;
                self.push(v);
                4
            }
            0xae => {
                self.a = self.pop();
                4
            }
            0xce => {
                self.x = self.pop();
                4
            }
            0xee => {
                self.y = self.pop();
                4
            }
            0x3f => {
                let target = self.fetch16();
                let ret = self.pc;
                self.push((ret >> 8) as u8);
                self.push(ret as u8);
                self.pc = target;
                8
            }
            0x5f => {
                self.pc = self.fetch16();
                3
            }

            // 16-bit YA / word direct-page ops
            0xba => {
                let d = self.fetch8();
                let w = self.read_dp_word(d);
                self.a = w as u8;
                self.y = (w >> 8) as u8;
                self.set_nz16(w);
                5
            }
            0xda => {
                let d = self.fetch8();
                let a = self.a;
                let y = self.y;
                let a0 = self.dp_addr(d);
                let a1 = self.dp_addr(d.wrapping_add(1));
                self.write(a0, a);
                self.write(a1, y);
                5
            }
            0x3a => {
                let d = self.fetch8();
                let w = self.read_dp_word(d).wrapping_add(1);
                let a0 = self.dp_addr(d);
                let a1 = self.dp_addr(d.wrapping_add(1));
                self.write(a0, w as u8);
                self.write(a1, (w >> 8) as u8);
                self.set_nz16(w);
                6
            }
            0x1a => {
                let d = self.fetch8();
                let w = self.read_dp_word(d).wrapping_sub(1);
                let a0 = self.dp_addr(d);
                let a1 = self.dp_addr(d.wrapping_add(1));
                self.write(a0, w as u8);
                self.write(a1, (w >> 8) as u8);
                self.set_nz16(w);
                6
            }
            0x7a => {
                let d = self.fetch8();
                let ya = (u16::from(self.y) << 8) | u16::from(self.a);
                let m = self.read_dp_word(d);
                let sum = u32::from(ya) + u32::from(m);
                let res = sum as u16;
                self.set_flag(FLAG_C, sum > 0xffff);
                self.set_flag(FLAG_V, (!(ya ^ m) & (ya ^ res) & 0x8000) != 0);
                self.set_flag(FLAG_H, ((ya & 0x0fff) + (m & 0x0fff)) > 0x0fff);
                self.a = res as u8;
                self.y = (res >> 8) as u8;
                self.set_nz16(res);
                5
            }
            0x9a => {
                let d = self.fetch8();
                let ya = (u16::from(self.y) << 8) | u16::from(self.a);
                let m = self.read_dp_word(d);
                let diff = i32::from(ya) - i32::from(m);
                let res = diff as u16;
                self.set_flag(FLAG_C, diff >= 0);
                self.set_flag(FLAG_V, ((ya ^ m) & (ya ^ res) & 0x8000) != 0);
                self.set_flag(FLAG_H, (i32::from(ya & 0x0fff) - i32::from(m & 0x0fff)) >= 0);
                self.a = res as u8;
                self.y = (res >> 8) as u8;
                self.set_nz16(res);
                5
            }
            0x5a => {
                let d = self.fetch8();
                let ya = (u16::from(self.y) << 8) | u16::from(self.a);
                let m = self.read_dp_word(d);
                let res = ya.wrapping_sub(m);
                self.set_flag(FLAG_C, ya >= m);
                self.set_nz16(res);
                4
            }

            // Bit operations SET1 / CLR1 / BBS / BBC
            o if (o & 0x0f) == 0x02 => {
                let bit = o >> 5;
                let clear = (o & 0x10) != 0;
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                let mut v = self.read(addr);
                if clear {
                    v &= !(1 << bit);
                } else {
                    v |= 1 << bit;
                }
                self.write(addr, v);
                4
            }
            o if (o & 0x0f) == 0x03 => {
                let bit = o >> 5;
                let want_zero = (o & 0x10) != 0;
                let d = self.fetch8();
                let rel = self.fetch8() as i8;
                let addr = self.dp_addr(d);
                let v = self.read(addr);
                let is_set = (v & (1 << bit)) != 0;
                if is_set != want_zero {
                    self.pc = self.pc.wrapping_add(rel as i16 as u16);
                    7
                } else {
                    5
                }
            }

            // Loop / conditional branches
            0x2e => {
                let d = self.fetch8();
                let rel = self.fetch8() as i8;
                let addr = self.dp_addr(d);
                let v = self.read(addr);
                if self.a != v {
                    self.pc = self.pc.wrapping_add(rel as i16 as u16);
                    7
                } else {
                    5
                }
            }
            0x6e => {
                let d = self.fetch8();
                let rel = self.fetch8() as i8;
                let addr = self.dp_addr(d);
                let v = self.read(addr).wrapping_sub(1);
                self.write(addr, v);
                if v != 0 {
                    self.pc = self.pc.wrapping_add(rel as i16 as u16);
                    7
                } else {
                    5
                }
            }
            0xfe => {
                let rel = self.fetch8() as i8;
                self.y = self.y.wrapping_sub(1);
                if self.y != 0 {
                    self.pc = self.pc.wrapping_add(rel as i16 as u16);
                    6
                } else {
                    4
                }
            }
            0x10 => self.branch(self.psw & FLAG_N == 0),
            0x30 => self.branch(self.psw & FLAG_N != 0),
            0x50 => self.branch(self.psw & FLAG_V == 0),
            0x70 => self.branch(self.psw & FLAG_V != 0),
            0x90 => self.branch(self.psw & FLAG_C == 0),
            0xb0 => self.branch(self.psw & FLAG_C != 0),
            0xd0 => self.branch(self.psw & FLAG_Z == 0),
            0xf0 => self.branch(self.psw & FLAG_Z != 0),
            0x2f => self.branch(true),

            // CMP X/Y
            0xc8 => {
                let imm = self.fetch8();
                self.cmp_vals(self.x, imm);
                2
            }
            0x3e => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                let v = self.read(addr);
                self.cmp_vals(self.x, v);
                3
            }
            0xad => {
                let imm = self.fetch8();
                self.cmp_vals(self.y, imm);
                2
            }
            0x7e => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                let v = self.read(addr);
                self.cmp_vals(self.y, v);
                3
            }

            // ALU group: OR(0), AND(1), EOR(2), CMP(3), ADC(4), SBC(5)
            o if (o >> 5) <= 5
                && matches!(
                    o & 0x1f,
                    0x04 | 0x05 | 0x06 | 0x07 | 0x08 | 0x09 | 0x14 | 0x15 | 0x16 | 0x17 | 0x18
                ) =>
            {
                let kind = o >> 5;
                match o & 0x1f {
                    0x04 => {
                        let d = self.fetch8();
                        let addr = self.dp_addr(d);
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        3
                    }
                    0x05 => {
                        let addr = self.fetch16();
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        4
                    }
                    0x06 => {
                        let addr = self.dp_addr(self.x);
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        3
                    }
                    0x07 => {
                        let d = self.fetch8().wrapping_add(self.x);
                        let addr = self.read_dp_word(d);
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        6
                    }
                    0x08 => {
                        let imm = self.fetch8();
                        if let Some(r) = self.alu_apply(kind, self.a, imm) {
                            self.a = r;
                        }
                        2
                    }
                    0x09 => {
                        let src = self.fetch8();
                        let dst = self.fetch8();
                        let sa = self.dp_addr(src);
                        let da = self.dp_addr(dst);
                        let sv = self.read(sa);
                        let dv = self.read(da);
                        if let Some(r) = self.alu_apply(kind, dv, sv) {
                            self.write(da, r);
                        }
                        6
                    }
                    0x14 => {
                        let d = self.fetch8().wrapping_add(self.x);
                        let addr = self.dp_addr(d);
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        4
                    }
                    0x15 => {
                        let addr = self.fetch16().wrapping_add(u16::from(self.x));
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        5
                    }
                    0x16 => {
                        let addr = self.fetch16().wrapping_add(u16::from(self.y));
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        5
                    }
                    0x17 => {
                        let d = self.fetch8();
                        let addr = self.read_dp_word(d).wrapping_add(u16::from(self.y));
                        let v = self.read(addr);
                        if let Some(r) = self.alu_apply(kind, self.a, v) {
                            self.a = r;
                        }
                        6
                    }
                    0x18 => {
                        let imm = self.fetch8();
                        let dst = self.fetch8();
                        let da = self.dp_addr(dst);
                        let dv = self.read(da);
                        if let Some(r) = self.alu_apply(kind, dv, imm) {
                            self.write(da, r);
                        }
                        5
                    }
                    _ => unreachable!(),
                }
            }

            // Shifts / Rotates / INC / DEC
            0x1c | 0x3c | 0x5c | 0x7c | 0x9c | 0xbc => {
                self.a = self.apply_rmw(op >> 5, self.a);
                2
            }
            0x0b | 0x2b | 0x4b | 0x6b | 0x8b | 0xab => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                let v = self.read(addr);
                let r = self.apply_rmw(op >> 5, v);
                self.write(addr, r);
                4
            }
            0x1b | 0x3b | 0x5b | 0x7b | 0x9b | 0xbb => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.dp_addr(d);
                let v = self.read(addr);
                let r = self.apply_rmw(op >> 5, v);
                self.write(addr, r);
                5
            }
            0x0c | 0x2c | 0x4c | 0x6c | 0x8c | 0xac => {
                let addr = self.fetch16();
                let v = self.read(addr);
                let r = self.apply_rmw(op >> 5, v);
                self.write(addr, r);
                5
            }
            0x3d => {
                self.x = self.x.wrapping_add(1);
                self.set_nz(self.x);
                2
            }
            0xfc => {
                self.y = self.y.wrapping_add(1);
                self.set_nz(self.y);
                2
            }
            0x1d => {
                self.x = self.x.wrapping_sub(1);
                self.set_nz(self.x);
                2
            }
            0xdc => {
                self.y = self.y.wrapping_sub(1);
                self.set_nz(self.y);
                2
            }

            // MOV loads
            0xe8 => {
                self.a = self.fetch8();
                self.set_nz(self.a);
                2
            }
            0xe6 => {
                let addr = self.dp_addr(self.x);
                self.a = self.read(addr);
                self.set_nz(self.a);
                3
            }
            0xbf => {
                let addr = self.dp_addr(self.x);
                self.a = self.read(addr);
                self.x = self.x.wrapping_add(1);
                self.set_nz(self.a);
                4
            }
            0xe4 => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                self.a = self.read(addr);
                self.set_nz(self.a);
                3
            }
            0xf4 => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.dp_addr(d);
                self.a = self.read(addr);
                self.set_nz(self.a);
                4
            }
            0xe5 => {
                let addr = self.fetch16();
                self.a = self.read(addr);
                self.set_nz(self.a);
                4
            }
            0xf5 => {
                let addr = self.fetch16().wrapping_add(u16::from(self.x));
                self.a = self.read(addr);
                self.set_nz(self.a);
                5
            }
            0xf6 => {
                let addr = self.fetch16().wrapping_add(u16::from(self.y));
                self.a = self.read(addr);
                self.set_nz(self.a);
                5
            }
            0xe7 => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.read_dp_word(d);
                self.a = self.read(addr);
                self.set_nz(self.a);
                6
            }
            0xf7 => {
                let d = self.fetch8();
                let addr = self.read_dp_word(d).wrapping_add(u16::from(self.y));
                self.a = self.read(addr);
                self.set_nz(self.a);
                6
            }
            0xcd => {
                self.x = self.fetch8();
                self.set_nz(self.x);
                2
            }
            0xf8 => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                self.x = self.read(addr);
                self.set_nz(self.x);
                3
            }
            0xf9 => {
                let d = self.fetch8().wrapping_add(self.y);
                let addr = self.dp_addr(d);
                self.x = self.read(addr);
                self.set_nz(self.x);
                4
            }
            0xe9 => {
                let addr = self.fetch16();
                self.x = self.read(addr);
                self.set_nz(self.x);
                4
            }
            0x8d => {
                self.y = self.fetch8();
                self.set_nz(self.y);
                2
            }
            0xeb => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                self.y = self.read(addr);
                self.set_nz(self.y);
                3
            }
            0xfb => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.dp_addr(d);
                self.y = self.read(addr);
                self.set_nz(self.y);
                4
            }
            0xec => {
                let addr = self.fetch16();
                self.y = self.read(addr);
                self.set_nz(self.y);
                4
            }

            // MOV stores & register transfers
            0xc6 => {
                let addr = self.dp_addr(self.x);
                self.write(addr, self.a);
                4
            }
            0xaf => {
                let addr = self.dp_addr(self.x);
                self.write(addr, self.a);
                self.x = self.x.wrapping_add(1);
                4
            }
            0xc4 => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                self.write(addr, self.a);
                4
            }
            0xd4 => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.dp_addr(d);
                self.write(addr, self.a);
                5
            }
            0xc5 => {
                let addr = self.fetch16();
                self.write(addr, self.a);
                5
            }
            0xd5 => {
                let addr = self.fetch16().wrapping_add(u16::from(self.x));
                self.write(addr, self.a);
                6
            }
            0xd6 => {
                let addr = self.fetch16().wrapping_add(u16::from(self.y));
                self.write(addr, self.a);
                6
            }
            0xc7 => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.read_dp_word(d);
                self.write(addr, self.a);
                7
            }
            0xd7 => {
                let d = self.fetch8();
                let addr = self.read_dp_word(d).wrapping_add(u16::from(self.y));
                self.write(addr, self.a);
                7
            }
            0xd8 => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                self.write(addr, self.x);
                4
            }
            0xd9 => {
                let d = self.fetch8().wrapping_add(self.y);
                let addr = self.dp_addr(d);
                self.write(addr, self.x);
                5
            }
            0xc9 => {
                let addr = self.fetch16();
                self.write(addr, self.x);
                5
            }
            0xcb => {
                let d = self.fetch8();
                let addr = self.dp_addr(d);
                self.write(addr, self.y);
                4
            }
            0xdb => {
                let d = self.fetch8().wrapping_add(self.x);
                let addr = self.dp_addr(d);
                self.write(addr, self.y);
                5
            }
            0xcc => {
                let addr = self.fetch16();
                self.write(addr, self.y);
                5
            }
            0x7d => {
                self.a = self.x;
                self.set_nz(self.a);
                2
            }
            0xdd => {
                self.a = self.y;
                self.set_nz(self.a);
                2
            }
            0x5d => {
                self.x = self.a;
                self.set_nz(self.x);
                2
            }
            0xfd => {
                self.y = self.a;
                self.set_nz(self.y);
                2
            }
            0x9d => {
                self.x = self.sp;
                self.set_nz(self.x);
                2
            }
            0xbd => {
                self.sp = self.x;
                2
            }
            0xfa => {
                let src = self.fetch8();
                let dst = self.fetch8();
                let sa = self.dp_addr(src);
                let da = self.dp_addr(dst);
                let v = self.read(sa);
                self.write(da, v);
                5
            }
            0x8f => {
                let imm = self.fetch8();
                let dst = self.fetch8();
                let da = self.dp_addr(dst);
                self.write(da, imm);
                5
            }
            _ => {
                return Err(format!(
                    "unsupported SPC700 opcode ${op:02x} at ${op_pc:04x}"
                ));
            }
        };
        self.advance_clocks(cycles, pcm_out);
        Ok(())
    }

    fn apply_rmw(&mut self, kind: u8, v: u8) -> u8 {
        let res = match kind {
            0 => {
                // ASL
                self.set_flag(FLAG_C, v & 0x80 != 0);
                v << 1
            }
            1 => {
                // ROL
                let c = self.psw & FLAG_C;
                self.set_flag(FLAG_C, v & 0x80 != 0);
                (v << 1) | c
            }
            2 => {
                // LSR
                self.set_flag(FLAG_C, v & 1 != 0);
                v >> 1
            }
            3 => {
                // ROR
                let c = (self.psw & FLAG_C) << 7;
                self.set_flag(FLAG_C, v & 1 != 0);
                (v >> 1) | c
            }
            4 => v.wrapping_sub(1), // DEC
            5 => v.wrapping_add(1), // INC
            _ => unreachable!(),
        };
        self.set_nz(res);
        res
    }

    /// Run until `target_samples` 32 kHz stereo frames have been produced.
    pub(crate) fn run_samples(&mut self, target_samples: usize) -> Result<Vec<[i16; 2]>, String> {
        let mut pcm = Vec::with_capacity(target_samples + 16);
        while pcm.len() < target_samples {
            self.step(&mut pcm)?;
        }
        pcm.truncate(target_samples);
        Ok(pcm)
    }
}

// ------------------------------------------------------------ Emulator-Free SongRecipe WAV Export

/// Encode stereo 16-bit PCM frames as a standard RIFF/WAVE file at `sample_rate`.
pub(crate) fn encode_wav(samples: &[[i16; 2]], sample_rate: u32) -> Result<Vec<u8>, String> {
    let data_len = u32::try_from(samples.len() * 4).map_err(|_| "PCM exceeds WAV size")?;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits/sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for pair in samples {
        wav.extend_from_slice(&pair[0].to_le_bytes());
        wav.extend_from_slice(&pair[1].to_le_bytes());
    }
    Ok(wav)
}

/// Build a clean single-period looping BRR waveform (32 samples = 2 BRR blocks,
/// native frequency 1000 Hz at pitch `$1000`) for emulator-free SongRecipe synthesis.
fn song_recipe_brr(preset: u8) -> Vec<u8> {
    let mut pcm = [0i16; 32];
    for (i, slot) in pcm.iter_mut().enumerate() {
        let th = std::f64::consts::TAU * i as f64 / 32.0;
        let v = match preset % 4 {
            0 => 0.72 * th.sin() + 0.22 * (2.0 * th).sin() + 0.06 * (3.0 * th).sin(),
            1 => 0.60 * th.sin() + 0.30 * (2.0 * th).sin() + 0.14 * (4.0 * th).sin(),
            2 => 0.80 * th.sin() + 0.16 * (3.0 * th).sin(),
            _ => 0.65 * th.sin() + 0.25 * (2.0 * th).sin() + 0.12 * (5.0 * th).sin(),
        };
        *slot = (v * 20000.0).clamp(-28000.0, 28000.0) as i16;
    }
    let mut out = Vec::with_capacity(18);
    let mut b0 = voice::block(&pcm[..16]).0;
    let mut b1 = voice::block(&pcm[16..]).0;
    b0[0] &= !0x03;
    b1[0] |= 0x03; // END + LOOP back to block 0
    out.extend_from_slice(&b0);
    out.extend_from_slice(&b1);
    out
}

/// Render a `SongRecipe` directly through the independent Rust S-DSP to 32 kHz
/// stereo 16-bit WAV bytes without running an emulator (#99 + #82).
pub(crate) fn render_song_recipe_wav(song: &SongRecipe) -> Result<Vec<u8>, String> {
    let mut aram = [0u8; 65536];
    let brr = song_recipe_brr(song.preset);
    // Directory at $0400, sample 0 at $0420 (loop = $0420).
    aram[0x0400..0x0402].copy_from_slice(&0x0420u16.to_le_bytes());
    aram[0x0402..0x0404].copy_from_slice(&0x0420u16.to_le_bytes());
    aram[0x0420..0x0420 + brr.len()].copy_from_slice(&brr);

    let mut dsp = Sdsp::new();
    // Echo buffer at $4000..$4fff (EDL=2 = 32 ms room).
    for (r, v) in [
        (0x2c, 0x00),
        (0x3c, 0x00),
        (0x7d, 0x02),
        (0x6d, 0x40),
        (0x0d, 0x24),
        (0x0f, 0x40),
        (0x1f, 0x20),
        (0x2f, 0x10),
        (0x3f, 0x08),
        (0x4f, 0x00),
        (0x5f, 0x00),
        (0x6f, 0x00),
        (0x7f, 0x00),
        (0x0c, 0x58),
        (0x1c, 0x58),
        (0x2c, 0x1c),
        (0x3c, 0x1c),
        (0x5d, 0x04),
        (0x2d, 0x00),
        (0x3d, 0x00),
        (0x4d, 0x0f),
        (0x5c, 0x00),
        (0x6c, 0x00),
    ] {
        dsp.write_reg(r, v);
    }

    let step_samples = ((f64::from(DSP_HZ) * 15.0) / f64::from(song.bpm.max(40))).round() as usize;
    let mut events: Vec<(usize, bool, u8, u8, u8)> = Vec::new();
    let mut end_sample = step_samples * 4;
    let mut cursor_step = 0usize;
    for (idx, &(midi, dur, vel)) in song.notes.iter().enumerate() {
        let dur_steps = usize::from(dur.max(1));
        if midi > 0 {
            let voice_id = (idx % 4) as u8;
            let swing_shift = if cursor_step % 2 == 1 {
                (step_samples * usize::from(song.swing)) / 24
            } else {
                0
            };
            let on = cursor_step * step_samples + swing_shift;
            let off = on + (dur_steps * step_samples).saturating_sub(128);
            events.push((on, true, voice_id, midi, vel));
            events.push((off.max(on + 256), false, voice_id, midi, vel));
            end_sample = end_sample.max(off + 16_000); // 0.5 s tail
        }
        cursor_step += dur_steps;
    }
    events.sort_by_key(|e| (e.0, !e.1));

    let total_samples = end_sample.min(DSP_HZ as usize * 20);
    let mut pcm = Vec::with_capacity(total_samples);
    let mut ev_idx = 0usize;
    let pans: [(i32, i32); 4] = [(92, 68), (72, 92), (86, 78), (78, 86)];

    for t in 0..total_samples {
        let mut kon = 0u8;
        let mut koff = 0u8;
        while ev_idx < events.len() && events[ev_idx].0 <= t {
            let (_, is_on, v, midi, vel) = events[ev_idx];
            ev_idx += 1;
            let base = v * 16;
            if is_on {
                let hz = 440.0 * 2.0f64.powf((f64::from(midi) - 69.0) / 12.0);
                // Sample native frequency is 32000 / 32 = 1000 Hz at pitch $1000.
                let pitch = ((hz * 4096.0 / 1000.0).round() as u32).clamp(1, 0x3fff) as u16;
                let (pl, pr) = pans[usize::from(v)];
                let vl = ((pl * i32::from(vel)) / 127).clamp(8, 110) as u8;
                let vr = ((pr * i32::from(vel)) / 127).clamp(8, 110) as u8;
                dsp.write_reg(base, vl);
                dsp.write_reg(base + 1, vr);
                dsp.write_reg(base + 2, pitch as u8);
                dsp.write_reg(base + 3, (pitch >> 8) as u8);
                dsp.write_reg(base + 4, 0);
                dsp.write_reg(base + 5, 0xef); // fast attack, smooth decay
                dsp.write_reg(base + 6, 0x6a); // medium sustain decay
                kon |= 1 << v;
            } else {
                koff |= 1 << v;
            }
        }
        if koff != 0 {
            dsp.write_reg(0x5c, koff);
        }
        if kon != 0 {
            dsp.write_reg(0x5c, 0x00);
            dsp.write_reg(0x4c, kon);
        }
        pcm.push(dsp.step_sample(&mut aram));
    }
    encode_wav(&pcm, DSP_HZ)
}

// ------------------------------------------------------------ S-DSP Primitive Bench Cartridge

const PRIM_MARKER: &[u8] = b"TOKENS4SNES-AUDIO\0";
const PRIM_APU_BYTES: usize = 0x0360;

fn prim_apu_image(repo: &Path) -> Result<Vec<u8>, String> {
    let raw = sfc::read_capped(&repo.join("src/audio/sdsp_prim.spcasm"), 16_384)?;
    let text = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let (origin, code) = spc700::assemble_at(text)?;
    if origin != 0x0200 || code.len() > 0x0300 {
        return Err(format!(
            "sdsp_prim driver at ${origin:04x} ({} bytes) exceeds $0200..$04ff",
            code.len()
        ));
    }
    let mut img = vec![0u8; PRIM_APU_BYTES];
    img[..code.len()].copy_from_slice(&code);
    // Directory at ARAM $0500 (offset $0300 in image):
    // Sample 0 at $0520: 16-sample single-cycle sine (500 Hz at pitch $0400)
    // Sample 1 at $0530: 16-sample double-cycle sine (1000 Hz at pitch $0400)
    img[0x0300..0x0304].copy_from_slice(&[0x20, 0x05, 0x20, 0x05]);
    img[0x0304..0x0308].copy_from_slice(&[0x30, 0x05, 0x30, 0x05]);
    let make_sine = |cycles: f64| -> [u8; 9] {
        let mut pcm = [0i16; 16];
        for (i, slot) in pcm.iter_mut().enumerate() {
            let v = (std::f64::consts::TAU * cycles * i as f64 / 16.0).sin();
            *slot = (v * 20000.0).round() as i16;
        }
        let mut b = voice::block(&pcm).0;
        b[0] |= 0x03; // END + LOOP on single 16-sample block
        b
    };
    img[0x0320..0x0329].copy_from_slice(&make_sine(1.0));
    img[0x0330..0x0339].copy_from_slice(&make_sine(2.0));
    Ok(img)
}

fn prim_rom(repo: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let apu = prim_apu_image(repo)?;
    let def = format!("APU_IMAGE_BYTES={}", apu.len());
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_sdsp_prim.s",
        &[def.as_str()],
        PRIM_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(PRIM_MARKER.len())
        .position(|w| w == PRIM_MARKER)
        .ok_or("missing sdsp_prim audio slot")?
        + PRIM_MARKER.len();
    rom.get_mut(at..at + apu.len())
        .ok_or("sdsp_prim audio image exceeds ROM")?
        .copy_from_slice(&apu);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok((rom, apu))
}

// ------------------------------------------------------------ Audio Metrics & Cross-Check

fn resample_to_32k(audio: &emu::AudioTrace) -> Vec<[i16; 2]> {
    if (audio.sample_rate - f64::from(DSP_HZ)).abs() < 0.5 || audio.samples.len() < 2 {
        return audio.samples.clone();
    }
    let ratio = audio.sample_rate / f64::from(DSP_HZ);
    let out_len = ((audio.samples.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(audio.samples.len() - 2);
        let frac = pos - idx as f64;
        let a = audio.samples[idx];
        let b = audio.samples[idx + 1];
        let l = f64::from(a[0]) * (1.0 - frac) + f64::from(b[0]) * frac;
        let r = f64::from(a[1]) * (1.0 - frac) + f64::from(b[1]) * frac;
        out.push([
            l.round().clamp(-32768.0, 32767.0) as i16,
            r.round().clamp(-32768.0, 32767.0) as i16,
        ]);
    }
    out
}

fn mono(pcm: &[[i16; 2]]) -> Vec<f64> {
    pcm.iter()
        .map(|p| 0.5 * (f64::from(p[0]) + f64::from(p[1])))
        .collect()
}

fn first_onset(sig: &[f64], thresh: f64) -> Option<usize> {
    sig.iter().position(|&v| v.abs() > thresh)
}

fn rms_envelope(sig: &[f64], win: usize) -> Vec<f64> {
    sig.chunks_exact(win)
        .map(|c| (c.iter().map(|v| v * v).sum::<f64>() / win as f64).sqrt())
        .collect()
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let ma = a[..n].iter().sum::<f64>() / n as f64;
    let mb = b[..n].iter().sum::<f64>() / n as f64;
    let mut num = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for i in 0..n {
        let xa = a[i] - ma;
        let xb = b[i] - mb;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    if da <= 1e-12 || db <= 1e-12 {
        return 0.0;
    }
    num / (da * db).sqrt()
}

/// Align two mono waveforms starting near their first active onset, searching
/// fine lag offsets in `[-30 ms, +30 ms]` to remove 5A22 IPL boot latency jitter.
fn align_pair(a: &[f64], b: &[f64], max_len: usize) -> Result<(Vec<f64>, Vec<f64>, i32), String> {
    let pa = a.iter().map(|v| v.abs()).fold(0.0f64, f64::max);
    let pb = b.iter().map(|v| v.abs()).fold(0.0f64, f64::max);
    if pa < 64.0 || pb < 64.0 {
        return Err(format!("silent signal during alignment (peaks {pa:.1} vs {pb:.1})"));
    }
    let oa = first_onset(a, (pa * 0.04).max(48.0)).ok_or("no onset in reference")?;
    let ob = first_onset(b, (pb * 0.04).max(48.0)).ok_or("no onset in emulator PCM")?;
    let mut best_corr = -2.0f64;
    let mut best_shift = 0i32;
    let win = 320; // 10 ms at 32 kHz
    for shift_ms in -30i32..=30i32 {
        let shift = shift_ms * 32;
        let sa = oa;
        let sb_i = ob as isize + shift as isize;
        if sb_i < 0 {
            continue;
        }
        let sb = sb_i as usize;
        let len = (a.len().saturating_sub(sa))
            .min(b.len().saturating_sub(sb))
            .min(max_len);
        if len < win * 8 {
            continue;
        }
        let ea = rms_envelope(&a[sa..sa + len], win);
        let eb = rms_envelope(&b[sb..sb + len], win);
        let r = pearson(&ea, &eb);
        if r > best_corr {
            best_corr = r;
            best_shift = shift;
        }
    }
    let sb = (ob as isize + best_shift as isize).max(0) as usize;
    let len = (a.len().saturating_sub(oa))
        .min(b.len().saturating_sub(sb))
        .min(max_len);
    if len < 3200 {
        return Err(format!("insufficient aligned overlap ({len} samples)"));
    }
    Ok((
        a[oa..oa + len].to_vec(),
        b[sb..sb + len].to_vec(),
        best_shift,
    ))
}

fn log_spectral_distance_db(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    let win = 512usize;
    let hop = 256usize;
    if n < win {
        return 99.0;
    }
    let rms = |s: &[f64]| (s.iter().map(|v| v * v).sum::<f64>() / s.len().max(1) as f64).sqrt();
    let ra = rms(&a[..n]).max(1e-6);
    let rb = rms(&b[..n]).max(1e-6);
    let hann: Vec<f64> = (0..win)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / win as f64).cos())
        .collect();
    // Precompute DFT trig for bins 2..=64 (125..4000 Hz at 32 kHz / 512).
    let bins: Vec<usize> = (2..=64).collect();
    let mut total_lsd = 0.0f64;
    let mut frames = 0usize;
    let mut pos = 0usize;
    while pos + win <= n {
        let fa = &a[pos..pos + win];
        let fb = &b[pos..pos + win];
        let frame_rms = rms(fa);
        if frame_rms >= ra * 0.08 {
            let mut sq_err = 0.0f64;
            for &k in &bins {
                let w = std::f64::consts::TAU * k as f64 / win as f64;
                let (mut rea, mut ima, mut reb, mut imb) = (0.0, 0.0, 0.0, 0.0);
                for i in 0..win {
                    let (sin_v, cos_v) = (w * i as f64).sin_cos();
                    let va = (fa[i] / ra) * hann[i];
                    let vb = (fb[i] / rb) * hann[i];
                    rea += va * cos_v;
                    ima -= va * sin_v;
                    reb += vb * cos_v;
                    imb -= vb * sin_v;
                }
                let ma = (rea * rea + ima * ima).sqrt();
                let mb = (reb * reb + imb * imb).sqrt();
                // Floor at -45 dB relative to normalized unit RMS frame (~0.025).
                let dba = 20.0 * ma.max(0.05).log10();
                let dbb = 20.0 * mb.max(0.05).log10();
                let d = dba - dbb;
                sq_err += d * d;
            }
            total_lsd += (sq_err / bins.len() as f64).sqrt();
            frames += 1;
        }
        pos += hop;
    }
    if frames == 0 {
        99.0
    } else {
        total_lsd / frames as f64
    }
}

/// Dominant pitch (Hz) over `min_hz..=max_hz` via Hann-windowed DFT + parabolic peak.
pub(crate) fn dominant_pitch_hz(sig: &[f64], min_hz: f64, max_hz: f64) -> f64 {
    let n = sig.len().min(2048);
    if n < 128 {
        return 0.0;
    }
    let slice = &sig[..n];
    let k_lo = ((min_hz * n as f64) / f64::from(DSP_HZ)).floor().max(1.0) as usize;
    let k_hi = ((max_hz * n as f64) / f64::from(DSP_HZ))
        .ceil()
        .min((n / 2 - 1) as f64) as usize;
    let mag = |k: usize| -> f64 {
        let w = std::f64::consts::TAU * k as f64 / n as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &x) in slice.iter().enumerate() {
            let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
            let (s, c) = (w * i as f64).sin_cos();
            re += x * h * c;
            im -= x * h * s;
        }
        (re * re + im * im).sqrt()
    };
    let mut best_k = k_lo;
    let mut best_m = -1.0f64;
    let mut mags = vec![0.0f64; k_hi + 2];
    let k_end = (k_hi + 1).min(n / 2);
    for (k, slot) in mags
        .iter_mut()
        .enumerate()
        .take(k_end + 1)
        .skip(k_lo.saturating_sub(1))
    {
        let m = mag(k);
        *slot = m;
        if k >= k_lo && k <= k_hi && m > best_m {
            best_m = m;
            best_k = k;
        }
    }
    let mut peak_k = best_k as f64;
    if best_k > k_lo && best_k < k_hi {
        let y0 = mags[best_k - 1];
        let y1 = mags[best_k];
        let y2 = mags[best_k + 1];
        let denom = y0 - 2.0 * y1 + y2;
        if denom.abs() > 1e-9 {
            peak_k += 0.5 * (y0 - y2) / denom;
        }
    }
    peak_k * f64::from(DSP_HZ) / n as f64
}

#[derive(Debug, Clone)]
pub(crate) struct Comparison {
    pub env_corr: f64,
    pub lsd_db: f64,
    pub rms_ratio: f64,
    pub lag_samples: i32,
}

fn compare_signals(reference: &[[i16; 2]], live: &[[i16; 2]], max_len: usize) -> Result<Comparison, String> {
    let ma = mono(reference);
    let mb = mono(live);
    let (aa, bb, lag) = align_pair(&ma, &mb, max_len)?;
    let ea = rms_envelope(&aa, 320);
    let eb = rms_envelope(&bb, 320);
    let env_corr = pearson(&ea, &eb);
    let lsd_db = log_spectral_distance_db(&aa, &bb);
    let rms_a = (aa.iter().map(|v| v * v).sum::<f64>() / aa.len() as f64).sqrt();
    let rms_b = (bb.iter().map(|v| v * v).sum::<f64>() / bb.len() as f64).sqrt();
    let rms_ratio = if rms_b > 1e-6 { rms_a / rms_b } else { 0.0 };
    Ok(Comparison {
        env_corr,
        lsd_db,
        rms_ratio,
        lag_samples: lag,
    })
}

fn enforce(label: &str, c: &Comparison) -> Result<(), String> {
    if c.env_corr < MIN_ENV_CORR {
        return Err(format!(
            "{label}: envelope correlation {:.3} < {MIN_ENV_CORR:.2} (lsd={:.2} dB, rms_ratio={:.2}, lag={})",
            c.env_corr, c.lsd_db, c.rms_ratio, c.lag_samples
        ));
    }
    if c.lsd_db > MAX_LSD_DB {
        return Err(format!(
            "{label}: log-spectral distance {:.2} dB > {MAX_LSD_DB:.1} dB (env_r={:.3}, rms_ratio={:.2})",
            c.lsd_db, c.env_corr, c.rms_ratio
        ));
    }
    if !(MIN_RMS_RATIO..=MAX_RMS_RATIO).contains(&c.rms_ratio) {
        return Err(format!(
            "{label}: RMS ratio {:.2} outside {MIN_RMS_RATIO:.2}..={MAX_RMS_RATIO:.2}",
            c.rms_ratio
        ));
    }
    Ok(())
}

/// Run the full `#99` S-DSP independent model cross-check against a libretro core:
/// 1. `bench_sdsp_prim.s` (SRCN loop switch, PMON, NON+EDL=0 FIR, EDL=2 echo) + planted defects
/// 2. Super Pulse Deck (with Glass Echo)
/// 3. Afterimage Sessions (Take 1, ADSR + BRR loop)
/// 4. A Good Measure (Studio Tape, 8-voice Karplus-Strong + 64 ms stereo echo)
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("sdsp-check requires --core <libretro.so>")?;

    // 1. Hardware primitive diagnostic (4 x 250 ms phases = 1000 ms).
    let (prim_sfc, prim_apu) = prim_rom(repo)?;
    let (prim_run, prim_live_trace) = emu::drive_audio(&core, &prim_sfc, 96, |_| 0)?;
    if prim_run.wram.get(0x0200).copied() != Some(1) {
        return Err("bench_sdsp_prim failed to acknowledge SPC700 install".into());
    }
    let prim_live = resample_to_32k(&prim_live_trace);

    let mut prim_cpu = Spc700Runner::new(0x0200, FaultMode::None);
    prim_cpu.load(0x0200, &prim_apu);
    let prim_ref = prim_cpu.run_samples(48_000)?; // 1.5 s covers clr_echo + 1.0 s + tail
    if prim_cpu.read_spc_port(2) != 1 {
        return Err("Spc700Runner did not complete all 4 sdsp_prim phases".into());
    }
    let prim_cmp = compare_signals(&prim_ref, &prim_live, 32_000)?;
    enforce("sdsp-prim", &prim_cmp)?;

    // Check individual primitive phases on the aligned pair.
    let (pa, pb, _) = align_pair(&mono(&prim_ref), &mono(&prim_live), 32_000)?;
    // Phase 0a (20..105 ms): 500 Hz sine; Phase 0b (145..230 ms): 1000 Hz after SRCN switch without KON.
    let f0a_ref = dominant_pitch_hz(&pa[640..3360], 200.0, 2000.0);
    let f0a_live = dominant_pitch_hz(&pb[640..3360], 200.0, 2000.0);
    let f0b_ref = dominant_pitch_hz(&pa[4640..7360], 200.0, 2000.0);
    let f0b_live = dominant_pitch_hz(&pb[4640..7360], 200.0, 2000.0);
    let err0a = (f0a_ref - f0a_live).abs() / f0a_live.max(1.0);
    let err0b = (f0b_ref - f0b_live).abs() / f0b_live.max(1.0);
    if err0a > MAX_PITCH_REL_ERR || err0b > MAX_PITCH_REL_ERR || (f0b_live / f0a_live - 2.0).abs() > 0.06 {
        return Err(format!(
            "sdsp-prim SRCN switch pitch mismatch: ref {f0a_ref:.1}->{f0b_ref:.1} Hz vs live {f0a_live:.1}->{f0b_live:.1} Hz"
        ));
    }
    // Phase 1 (270..480 ms): PMON modulation spectral check.
    let pmon_lsd = log_spectral_distance_db(&pa[8640..15360], &pb[8640..15360]);
    if pmon_lsd > MAX_LSD_DB {
        return Err(format!("sdsp-prim PMON LSD {pmon_lsd:.2} dB > {MAX_LSD_DB:.1} dB"));
    }
    // Phase 2 (520..730 ms): NON noise + EDL=0 static high-pass FIR spectral check.
    let non_lsd = log_spectral_distance_db(&pa[16640..23360], &pb[16640..23360]);
    if non_lsd > MAX_LSD_DB {
        return Err(format!("sdsp-prim NON+FIR LSD {non_lsd:.2} dB > {MAX_LSD_DB:.1} dB"));
    }
    // Phase 3 (770..980 ms): EDL=2 echo decay tail energy + LSD check.
    let echo_tail_ref = (pa[27200..31200].iter().map(|v| v * v).sum::<f64>() / 4000.0).sqrt();
    let echo_tail_live = (pb[27200..31200].iter().map(|v| v * v).sum::<f64>() / 4000.0).sqrt();
    if echo_tail_ref < 40.0 || echo_tail_live < 40.0 {
        return Err(format!(
            "sdsp-prim Phase 3 echo tail missing (ref={echo_tail_ref:.1}, live={echo_tail_live:.1})"
        ));
    }

    // Planted-defect negative controls against the real live primitive recording.
    let mut bad_srcn = Spc700Runner::new(0x0200, FaultMode::DisableSrcnLoopSwitch);
    bad_srcn.load(0x0200, &prim_apu);
    let bad_srcn_pcm = bad_srcn.run_samples(48_000)?;
    let (ba, bb, _) = align_pair(&mono(&bad_srcn_pcm), &mono(&prim_live), 32_000)?;
    let bad_f0b = dominant_pitch_hz(&ba[4640..7360], 200.0, 2000.0);
    let live_f0b = dominant_pitch_hz(&bb[4640..7360], 200.0, 2000.0);
    if (bad_f0b - live_f0b).abs() / live_f0b.max(1.0) <= MAX_PITCH_REL_ERR {
        return Err("planted SRCN-disable defect was not caught".into());
    }

    let mut bad_pitch = Spc700Runner::new(0x0200, FaultMode::PitchScale(1.10));
    bad_pitch.load(0x0200, &prim_apu);
    let bad_pitch_pcm = bad_pitch.run_samples(48_000)?;
    let (pa_bad, pb_bad, _) = align_pair(&mono(&bad_pitch_pcm), &mono(&prim_live), 32_000)?;
    let bad_f0a = dominant_pitch_hz(&pa_bad[640..3360], 200.0, 2000.0);
    let live_f0a = dominant_pitch_hz(&pb_bad[640..3360], 200.0, 2000.0);
    if (bad_f0a - live_f0a).abs() / live_f0a.max(1.0) <= MAX_PITCH_REL_ERR {
        return Err("planted +10% pitch defect was not caught".into());
    }

    let mut bad_echo = Spc700Runner::new(0x0200, FaultMode::MuteEcho);
    bad_echo.load(0x0200, &prim_apu);
    let bad_echo_pcm = bad_echo.run_samples(48_000)?;
    let bad_echo_cmp = compare_signals(&bad_echo_pcm, &prim_live, 32_000)?;
    if enforce("planted-mute-echo", &bad_echo_cmp).is_ok() {
        return Err("planted muted-echo defect was not caught".into());
    }

    // 2. Super Pulse Deck (with Glass Echo, 4 voices + EDL=2 stereo echo).
    let pulse_rom = pulse::image_bytes(repo, true)?;
    let pulse_bank = pulse::bank(true)?;
    let (_, pulse_live_trace) = emu::drive_audio(&core, &pulse_rom, 195, |_| 0)?;
    let pulse_live = resample_to_32k(&pulse_live_trace);
    let mut pulse_cpu = Spc700Runner::new(0x0200, FaultMode::None);
    pulse_cpu.load(0x0200, &pulse_bank);
    let pulse_ref = pulse_cpu.run_samples(96_000)?; // 3.0 s
    let pulse_cmp = compare_signals(&pulse_ref, &pulse_live, 80_000)?;
    enforce("pulse-deck", &pulse_cmp)?;

    // 3. Afterimage Sessions (Take 1 Early Return, ADSR tine + BRR loop).
    let after_rom = afterimage::image_bytes(repo)?;
    let after_bank = afterimage::bank()?;
    let after_pad = |f: u32| if (65..=67).contains(&f) { 1 << 8 } else { 0 };
    let (_, after_live_trace) = emu::drive_audio(&core, &after_rom, 255, after_pad)?;
    let after_live = resample_to_32k(&after_live_trace);
    let mut after_cpu = Spc700Runner::new(0x0200, FaultMode::None);
    after_cpu.load(0x0200, &after_bank);
    // Boot until $f7 == $a5, then send Take 1 command ($f5=1, $f4=epoch+1).
    let mut boot_pcm = Vec::new();
    for _ in 0..50_000 {
        after_cpu.step(&mut boot_pcm)?;
        if after_cpu.read_spc_port(3) == 0xa5 {
            break;
        }
    }
    after_cpu.write_cpu_port(1, 1); // Take 1
    after_cpu.write_cpu_port(0, after_cpu.read_spc_port(0).wrapping_add(1).max(1));
    let after_ref = after_cpu.run_samples(96_000)?; // 3.0 s
    let after_cmp = compare_signals(&after_ref, &after_live, 80_000)?;
    enforce("afterimage", &after_cmp)?;

    // 4. A Good Measure (Studio Tape, 8-voice Karplus-Strong + 64 ms stereo echo).
    let measure_rom = measure::image_with_defines(repo, &[])?;
    let driver_src = std::fs::read_to_string(repo.join("src/audio/measure_band.spcasm"))
        .map_err(|e| format!("read measure_band.spcasm: {e}"))?;
    let m_bank = measure::band::bank(&driver_src)?;
    let first = measure::song::write(0xace1, &measure::song::Idea::Own);
    let score = measure::song::compile(&first.recipe);
    // Trigger Studio Tape (same pad route as measure_tape.rs) and capture 240 fields (~4 s).
    let m_pad = |f: u32| match f {
        400 | 520 => 1 << 3,   // START
        700 | 710 => 1 << 2,   // SELECT
        720 => 1 << 9,         // X
        _ => 0,
    };
    let (_, m_live_trace) = emu::drive_audio_window(&core, &measure_rom, 820, 240, m_pad, &[])?;
    let m_live = resample_to_32k(&m_live_trace);

    let mut m_cpu = Spc700Runner::new(measure::band::ORIGIN, FaultMode::None);
    m_cpu.load(measure::band::ORIGIN, &m_bank.image);
    m_cpu.load(measure::band::SONG, &score);
    let mut m_boot = Vec::new();
    while m_cpu.read_spc_port(3) != 0xa5 {
        m_cpu.step(&mut m_boot)?;
        if m_cpu.cycle > SPC_HZ * 2 {
            return Err("measure_band driver did not signal ready ($a5)".into());
        }
    }
    // Command 1 = play, venue 0 = Studio Tape.
    m_cpu.write_cpu_port(1, 1);
    m_cpu.write_cpu_port(2, 0);
    m_cpu.write_cpu_port(0, m_cpu.read_spc_port(0).wrapping_add(1).max(1));
    let m_ref = m_cpu.run_samples(112_000)?; // 3.5 s
    let m_cmp = compare_signals(&m_ref, &m_live, 88_000)?;
    enforce("good-measure", &m_cmp)?;

    Ok(format!(
        "sdsp-check {} OK | prim: r={:.3} lsd={:.2}dB srcn={:.0}->{:.0}Hz pmon={:.2}dB non={:.2}dB ({} writes, 3/3 planted defects caught) | pulse: r={:.3} lsd={:.2}dB ({} writes) | afterimage: r={:.3} lsd={:.2}dB ({} writes) | measure: r={:.3} lsd={:.2}dB ({} writes)",
        &sfc::sha256_hex(&prim_sfc)[..12],
        prim_cmp.env_corr,
        prim_cmp.lsd_db,
        f0a_ref,
        f0b_ref,
        pmon_lsd,
        non_lsd,
        prim_cpu.writes.len(),
        pulse_cmp.env_corr,
        pulse_cmp.lsd_db,
        pulse_cpu.writes.len(),
        after_cmp.env_corr,
        after_cmp.lsd_db,
        after_cpu.writes.len(),
        m_cmp.env_corr,
        m_cmp.lsd_db,
        m_cpu.writes.len()
    ))
}

/// Labelled SHA-256 digest of the primitive cartridge `sdsp-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![("bench_sdsp_prim".to_string(), sfc::sha256_hex(&prim_rom(repo)?.0))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save_slots::SongRecipe;

    #[test]
    fn gaussian_table_sums_to_exact_unity_and_is_symmetric() {
        let g = build_gaussian_taps();
        for i in 0..256 {
            let sum: i32 = g[i].iter().sum();
            assert_eq!(sum, 2048, "phase {i} sum = {sum}");
            assert_eq!(g[i][0], g[255 - i][3], "outer symmetry at phase {i}");
            assert_eq!(g[i][1], g[255 - i][2], "inner symmetry at phase {i}");
            assert!(g[i].iter().all(|&t| (0..=2048).contains(&t)));
        }
    }

    #[test]
    fn noise_lfsr_runs_non_degenerate_15bit_sequence() {
        let mut dsp = Sdsp::new();
        let mut aram = [0u8; 65536];
        dsp.write_reg(0x6c, 0x1f); // unmute + max noise rate 31
        dsp.write_reg(0x0c, 0x60);
        dsp.write_reg(0x1c, 0x60);
        dsp.write_reg(0x00, 0x60);
        dsp.write_reg(0x01, 0x60);
        dsp.write_reg(0x05, 0x00);
        dsp.write_reg(0x07, 0x70);
        dsp.write_reg(0x3d, 0x01); // NON voice 0
        dsp.write_reg(0x4c, 0x01);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..256 {
            let s = dsp.step_sample(&mut aram);
            seen.insert(s[0]);
        }
        assert!(seen.len() > 64, "LFSR noise collapsed to {} values", seen.len());
    }

    #[test]
    fn sdsp_prim_runs_and_catches_planted_defects_host_only() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let apu = prim_apu_image(&repo).unwrap();
        let mut ok = Spc700Runner::new(0x0200, FaultMode::None);
        ok.load(0x0200, &apu);
        let ref_pcm = ok.run_samples(48_000).unwrap();
        assert_eq!(ok.read_spc_port(2), 1);
        assert!(ok.writes.len() >= 80);

        let m = mono(&ref_pcm);
        let onset = first_onset(&m, 400.0).unwrap();
        let f0a = dominant_pitch_hz(&m[onset + 640..onset + 3360], 200.0, 2000.0);
        let f0b = dominant_pitch_hz(&m[onset + 4640..onset + 7360], 200.0, 2000.0);
        assert!((f0a - 500.0).abs() < 15.0, "Phase 0a expected ~500 Hz, got {f0a:.1}");
        assert!((f0b - 1000.0).abs() < 25.0, "Phase 0b expected ~1000 Hz via SRCN switch, got {f0b:.1}");

        // Planted envelope inversion fails MIN_ENV_CORR.
        let mut bad_env = Spc700Runner::new(0x0200, FaultMode::InvertEnvelope);
        bad_env.load(0x0200, &apu);
        let bad_pcm = bad_env.run_samples(48_000).unwrap();
        let cmp = compare_signals(&bad_pcm, &ref_pcm, 32_000).unwrap();
        assert!(enforce("invert-env", &cmp).is_err());
    }

    #[test]
    fn song_recipe_renders_valid_wav_without_emulator() {
        let song = SongRecipe {
            title: "HARBOR LIGHT".into(),
            bpm: 120,
            preset: 0,
            swing: 2,
            notes: vec![(60, 4, 110), (64, 4, 100), (67, 4, 105), (72, 6, 115)],
        };
        let wav = render_song_recipe_wav(&song).unwrap();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
        assert_eq!(rate, DSP_HZ);
        let pcm: Vec<i16> = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| i16::from_le_bytes(c))
            .collect();
        let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 1000 && peak < 32_000, "unexpected WAV peak {peak}");
    }
}
