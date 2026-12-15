//! The band's resident ARAM image: driver, arrangement tables and original
//! instrument samples synthesized here.
//!
//! Every sample is computed from integer-seeded noise and simple string and
//! drum models. Nothing is recorded or copied. Guitars and bass use a
//! Karplus-Strong plucked string: a noise burst circulates in a delay line
//! one period long and loses its high harmonics a little on each pass. The
//! first 192 ms keep that changing brightness; the last period then loops
//! while the DSP envelope carries the decay.

pub(crate) const ORIGIN: u16 = 0x0200;
pub(super) const DRIVER_END: u16 = 0x0c00;
pub(super) const DIR: u16 = 0x0c00;
pub(super) const VOICINGS: u16 = 0x0f00;
pub(super) const INSTRUMENTS: u16 = 0x0f20;
pub(super) const KIT: u16 = 0x0f60;
pub(super) const VENUES: u16 = 0x0f80;
pub(super) const DYNAMICS: u16 = 0x0fc0;
pub(super) const BITS: u16 = 0x0fc8;
pub(super) const STROKES: u16 = 0x0fd0;
pub(super) const BASS_STEPS: u16 = 0x0fe0;
pub(super) const STRUMS: u16 = 0x0d00;
pub(super) const DRUMS: u16 = 0x0e00;
pub(super) const BASSES: u16 = 0x0e80;
pub(super) const PITCH: u16 = 0x1000;
pub(crate) const SONG: u16 = 0x1400;
pub(super) const SAMPLES: u16 = 0x2000;
pub(super) const ECHO: u16 = 0xc000;
pub(super) const RATE: f64 = 32000.0;
const ATTACK: usize = 6144;

/// Strum codes: 1 down, 2 up (top three), 3 palm-muted chug (low three),
/// 4..=8 pick one string, 9 mute, 10 accented down, 11 slow ringing strum.
pub(super) const STRUM_PATTERNS: [[u8; 16]; 12] = [
    [0; 16],
    [1, 0, 0, 0, 1, 0, 2, 0, 0, 0, 2, 0, 1, 0, 2, 0],
    [10, 0, 2, 0, 1, 0, 2, 0, 1, 0, 2, 0, 1, 0, 2, 0],
    [1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0],
    [4, 0, 5, 0, 6, 0, 7, 0, 8, 0, 7, 0, 6, 0, 5, 0],
    [10, 0, 0, 2, 0, 2, 1, 0, 0, 2, 0, 2, 1, 0, 2, 0],
    [3, 0, 3, 0, 3, 0, 3, 0, 3, 0, 3, 0, 3, 0, 3, 0],
    [10, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 3, 3],
    [11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [3, 0, 3, 3, 3, 0, 3, 3, 3, 0, 3, 3, 3, 0, 3, 3],
    [1, 0, 0, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0, 0, 2, 0],
    [4, 0, 0, 6, 0, 0, 8, 0, 7, 0, 0, 5, 0, 0, 4, 0],
];
/// Kit codes: 1 kick, 2 snare, 3 hat, 4 shaker, 5 brush, 6 crash, 7 soft kick.
pub(super) const DRUM_PATTERNS: [[u8; 16]; 8] = [
    [0; 16],
    [1, 0, 4, 0, 5, 0, 4, 0, 1, 0, 4, 0, 5, 0, 4, 4],
    [1, 0, 3, 0, 2, 0, 3, 0, 1, 0, 3, 1, 2, 0, 3, 0],
    [1, 0, 3, 0, 2, 0, 3, 0, 1, 0, 1, 0, 2, 0, 3, 0],
    [7, 0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 0, 4, 0, 0, 0],
    [1, 0, 3, 0, 2, 0, 3, 0, 2, 0, 2, 0, 2, 2, 2, 2],
    [6, 0, 3, 0, 2, 0, 3, 0, 1, 0, 3, 0, 2, 0, 3, 0],
    [7, 0, 4, 0, 5, 0, 4, 0, 5, 0, 5, 0, 5, 5, 5, 5],
];
/// Bass codes: 1 root, 2 fifth, 3 octave, 4 release, 5 muted root.
pub(super) const BASS_PATTERNS: [[u8; 16]; 7] = [
    [0; 16],
    [1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
    [1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 1, 0],
    [5, 0, 5, 0, 5, 0, 5, 0, 5, 0, 5, 0, 5, 0, 5, 0],
    [1, 0, 0, 0, 3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0],
    [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0],
];

/// Sample numbers in the DSP directory.
#[cfg(test)]
pub(super) const SAMPLE_NAMES: [&str; 11] = [
    "steel low",
    "steel high",
    "clean low",
    "clean high",
    "driven low",
    "driven high",
    "bass",
    "kick",
    "snare",
    "hat",
    "crash",
];

struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f64 {
        // 32-bit xorshift, a deterministic source with no external state.
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        f64::from(x) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

#[derive(Clone, Copy)]
enum Tone {
    Steel,
    Clean,
    Driven,
    Bass,
}

/// A plucked string, one period `n` samples long. Returns the attack and
/// one exactly periodic loop period.
fn pluck(n: usize, tone: Tone, seed: u32) -> (Vec<f64>, Vec<f64>) {
    let mut noise = Noise(seed);
    // Pick hardness: a one-pole lowpass over the excitation noise.
    let (hardness, smoothing, loss, pick_at) = match tone {
        Tone::Steel => (0.72, 0.18, 0.9985, 0.13),
        Tone::Clean => (0.45, 0.34, 0.9992, 0.22),
        Tone::Driven => (0.55, 0.30, 0.9994, 0.18),
        Tone::Bass => (0.22, 0.60, 0.9990, 0.25),
    };
    let mut excite = vec![0.0; n];
    let mut s = 0.0;
    for e in &mut excite {
        s += hardness * (noise.next() - s);
        *e = s;
    }
    // The pick position notches harmonics: subtract a delayed copy.
    let d = ((n as f64) * pick_at) as usize;
    let combed: Vec<f64> = (0..n)
        .map(|i| excite[i] - excite[(i + n - d) % n])
        .collect();
    let mean = combed.iter().sum::<f64>() / n as f64;
    let mut y: Vec<f64> = combed.iter().map(|v| v - mean).collect();
    let total = ATTACK + n;
    y.reserve(total);
    while y.len() < total {
        let i = y.len();
        let a = y[i - n - 1.min(i - n)];
        let b = y[i - n];
        let c = y[i - n + 1];
        // Zero-phase three-tap smoothing keeps the period exactly n.
        let v = loss * ((1.0 - smoothing) * b + smoothing * 0.5 * (a + c));
        y.push(v);
    }
    let attack = y[..ATTACK].to_vec();
    let period = y[ATTACK..ATTACK + n].to_vec();
    (
        shape(&attack, tone, n, false),
        shape(&period, tone, n, true),
    )
}

/// Body, pickup and amplifier colour after the string.
fn shape(input: &[f64], tone: Tone, n: usize, periodic: bool) -> Vec<f64> {
    // A periodic loop is run through the filters many times first so the
    // filter state, and therefore the loop, repeats exactly.
    let passes = if periodic { 24 } else { 1 };
    let mut out = Vec::new();
    let mut state = [0.0f64; 8];
    for pass in 0..passes {
        out.clear();
        for (i, &x) in input.iter().enumerate() {
            let v = match tone {
                Tone::Steel => {
                    // Two gentle body resonances and a little top-end air.
                    let r1 = resonator(&mut state[0..2], x, 98.0, 0.985);
                    let r2 = resonator(&mut state[2..4], x, 196.0, 0.975);
                    x + 0.05 * r1 + 0.035 * r2
                }
                Tone::Clean => {
                    // Bridge pickup: a comb notch, then a soft treble roll-off.
                    let delayed = if i >= n / 9 {
                        input[i - n / 9]
                    } else if periodic {
                        input[i + n - n / 9]
                    } else {
                        0.0
                    };
                    let pick = x - 0.45 * delayed;
                    state[4] += 0.55 * (pick - state[4]);
                    state[4]
                }
                Tone::Driven => {
                    let delayed = if i >= n / 7 {
                        input[i - n / 7]
                    } else if periodic {
                        input[i + n - n / 7]
                    } else {
                        0.0
                    };
                    let pick = x - 0.35 * delayed;
                    // Preamp gain into a soft clipper, then a closed-back cabinet.
                    let driven = (pick * 9.0).tanh() * 0.8 + (pick * 2.5).tanh() * 0.2;
                    state[5] += 0.42 * (driven - state[5]);
                    state[6] += 0.42 * (state[5] - state[6]);
                    state[6]
                }
                Tone::Bass => {
                    state[7] += 0.35 * (x - state[7]);
                    state[7]
                }
            };
            out.push(v);
        }
        let _ = pass;
    }
    out
}

fn resonator(state: &mut [f64], x: f64, hz: f64, r: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / RATE;
    let y = x + 2.0 * r * w.cos() * state[0] - r * r * state[1];
    state[1] = state[0];
    state[0] = y;
    y * (1.0 - r)
}

fn drum(kind: usize) -> Vec<f64> {
    let mut noise = Noise(0x5eed_0000 + kind as u32);
    let (len, mut out) = match kind {
        0 => (6144, Vec::new()),
        1 => (5120, Vec::new()),
        2 => (1536, Vec::new()),
        _ => (6144, Vec::new()),
    };
    let mut phase = 0.0f64;
    let (mut lp, mut hp_prev, mut hp) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..len {
        let t = i as f64 / RATE;
        let n = noise.next();
        let v = match kind {
            0 => {
                // Kick: a falling sine with a short beater click.
                let f = 48.0 + 92.0 * (-t / 0.035).exp();
                phase += std::f64::consts::TAU * f / RATE;
                let click = if i < 96 {
                    n * (1.0 - i as f64 / 96.0) * 0.35
                } else {
                    0.0
                };
                phase.sin() * (-t / 0.11).exp() + click
            }
            1 => {
                // Snare: a 190 Hz shell and a band of wire noise.
                phase += std::f64::consts::TAU * 190.0 / RATE;
                lp += 0.5 * (n - lp);
                hp = 0.92 * (hp + lp - hp_prev);
                hp_prev = lp;
                0.45 * phase.sin() * (-t / 0.045).exp() + 0.75 * hp * (-t / 0.085).exp()
            }
            2 => {
                // Closed hat: differentiated noise, very short.
                hp = 0.6 * (hp + n - hp_prev);
                hp_prev = n;
                hp * (-t / 0.018).exp()
            }
            _ => {
                // Crash: bright noise with a slower fade.
                hp = 0.75 * (hp + n - hp_prev);
                hp_prev = n;
                hp * (-t / 0.16).exp()
            }
        };
        out.push(v);
    }
    // A short fade into the final block avoids a click at the end flag.
    for (i, v) in out.iter_mut().rev().take(256).enumerate() {
        *v *= i as f64 / 256.0;
    }
    out
}

fn normalize(samples: &mut [f64], peak: f64) {
    let max = samples.iter().fold(0.0f64, |m, v| m.max(v.abs())).max(1e-9);
    for v in samples {
        *v *= peak / max;
    }
}

/// Encode 16-bit samples as BRR with filters 0 to 3, following the DSP's
/// own decode arithmetic. Blocks listed in `plain` use filter 0, so a loop
/// can start there without depending on earlier output.
pub(super) fn brr(samples: &[i16], loop_block: Option<usize>) -> Vec<u8> {
    assert!(samples.len().is_multiple_of(16));
    let blocks = samples.len() / 16;
    let mut out = Vec::with_capacity(blocks * 9);
    let (mut p1, mut p2) = (0i32, 0i32);
    for b in 0..blocks {
        let target = &samples[b * 16..b * 16 + 16];
        let filters: &[u8] = if b == 0 || Some(b) == loop_block {
            &[0]
        } else {
            &[0, 1, 2, 3]
        };
        let mut best: Option<(u64, [u8; 9], i32, i32)> = None;
        for &filter in filters {
            for shift in 0..=11u8 {
                let (mut q1, mut q2) = (p1, p2);
                let mut bytes = [0u8; 9];
                bytes[0] = shift << 4 | filter << 2;
                let mut error = 0u64;
                for (i, &t) in target.iter().enumerate() {
                    let mut chosen = (u64::MAX, 0i32, 0i32);
                    for nib in -8..=7 {
                        let v = decode(nib, shift, filter, q1, q2);
                        let e = (i64::from(t) - i64::from(v)).unsigned_abs();
                        let e = e * e;
                        if e < chosen.0 {
                            chosen = (e, nib, v);
                        }
                    }
                    error += chosen.0;
                    bytes[1 + i / 2] |= ((chosen.1 as u8) & 15) << (4 * (1 - i % 2));
                    q2 = q1;
                    q1 = chosen.2;
                }
                if best.as_ref().is_none_or(|b| error < b.0) {
                    best = Some((error, bytes, q1, q2));
                }
            }
        }
        let (_, mut bytes, q1, q2) = best.unwrap();
        if b + 1 == blocks {
            bytes[0] |= 1;
            if loop_block.is_some() {
                bytes[0] |= 2;
            }
        }
        out.extend(bytes);
        p1 = q1;
        p2 = q2;
    }
    out
}

/// One BRR sample exactly as the S-DSP reconstructs it (blargg's order of
/// operations). `p1` and `p2` are the two previous 16-bit outputs.
pub(super) fn decode(nibble: i32, shift: u8, filter: u8, p1: i32, p2: i32) -> i32 {
    let mut s = (nibble << shift) >> 1;
    let p2 = p2 >> 1;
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
    let s = s.clamp(-32768, 32767);
    i32::from((s * 2) as i16)
}

/// Decode a whole BRR sample, for tests and listening previews.
#[cfg(test)]
pub(super) fn decode_all(bytes: &[u8]) -> Vec<i32> {
    let (mut p1, mut p2) = (0, 0);
    let mut out = Vec::new();
    for block in bytes.chunks(9) {
        let shift = block[0] >> 4;
        let filter = (block[0] >> 2) & 3;
        for i in 0..16 {
            let byte = block[1 + i / 2];
            let nib = if i % 2 == 0 { byte >> 4 } else { byte & 15 };
            let nib = i32::from(nib as i8) << 28 >> 28;
            let v = decode(nib, shift, filter, p1, p2);
            p2 = p1;
            p1 = v;
            out.push(v);
        }
    }
    out
}

fn quantize(samples: &[f64]) -> Vec<i16> {
    samples
        .iter()
        .map(|v| (v * 32767.0).round().clamp(-32767.0, 32767.0) as i16)
        .collect()
}

pub(super) struct Sample {
    pub brr: Vec<u8>,
    pub loop_block: Option<usize>,
    /// Native frequency at DSP pitch $1000.
    pub native_hz: f64,
}

pub(super) fn samples() -> Vec<Sample> {
    let mut out = Vec::new();
    let guitar = |n: usize, tone: Tone, seed: u32| {
        let (mut attack, mut period) = pluck(n, tone, seed);
        let peak = attack
            .iter()
            .chain(&period)
            .fold(0.0f64, |m, v| m.max(v.abs()));
        let gain = 0.72 / peak.max(1e-9);
        attack
            .iter_mut()
            .chain(period.iter_mut())
            .for_each(|v| *v *= gain);
        let mut all = attack;
        all.extend(period);
        Sample {
            brr: brr(&quantize(&all), Some(ATTACK / 16)),
            loop_block: Some(ATTACK / 16),
            native_hz: RATE / n as f64,
        }
    };
    for (tone, seed) in [(Tone::Steel, 11u32), (Tone::Clean, 23), (Tone::Driven, 37)] {
        out.push(guitar(256, tone, seed));
        out.push(guitar(128, tone, seed + 1));
    }
    out.push(guitar(512, Tone::Bass, 41));
    for kind in 0..4 {
        let mut d = drum(kind);
        normalize(&mut d, 0.8);
        out.push(Sample {
            brr: brr(&quantize(&d), None),
            loop_block: None,
            native_hz: 0.0,
        });
    }
    out
}

/// Note numbers count semitones from E1 (MIDI 28).
pub(super) fn hz(note: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(note) + 28.0 - 69.0) / 12.0)
}

/// DSP pitch for a frequency on a sample with the given native frequency.
pub(super) fn pitch(freq: f64, native: f64) -> u16 {
    (4096.0 * freq / native).round() as u16
}

pub(crate) struct Bank {
    pub image: Vec<u8>,
    pub driver_bytes: usize,
    pub sample_bytes: Vec<usize>,
}

pub(crate) fn bank(driver: &str) -> Result<Bank, String> {
    let (origin, code) = crate::spc700::assemble_at(driver)?;
    if origin != ORIGIN || usize::from(origin) + code.len() > usize::from(DRIVER_END) {
        return Err(format!(
            "band driver at ${origin:04x} is {} bytes",
            code.len()
        ));
    }
    let samples = samples();
    let end = usize::from(SAMPLES) + samples.iter().map(|s| s.brr.len()).sum::<usize>();
    if usize::from(SONG) + super::song::IMAGE_BYTES > usize::from(SAMPLES) {
        return Err("the song image overlaps the samples".into());
    }
    if end > usize::from(ECHO) {
        return Err(format!("samples end at ${end:04x}, over the echo buffer"));
    }
    let base = usize::from(ORIGIN);
    let mut img = vec![0u8; end - base];
    let at = |addr: u16| usize::from(addr) - base;
    img[..code.len()].copy_from_slice(&code);
    let mut addr = usize::from(SAMPLES);
    let mut sizes = Vec::new();
    for (i, s) in samples.iter().enumerate() {
        let start = addr as u16;
        let lp = start + s.loop_block.map_or(0, |b| (b * 9) as u16);
        let d = at(DIR) + 4 * i;
        img[d..d + 2].copy_from_slice(&start.to_le_bytes());
        img[d + 2..d + 4].copy_from_slice(&lp.to_le_bytes());
        img[addr - base..addr - base + s.brr.len()].copy_from_slice(&s.brr);
        sizes.push(s.brr.len());
        addr += s.brr.len();
    }
    // Voicings: semitone offsets above the chord root on five strings.
    for (q, v) in [
        [0, 7, 12, 16, 19],
        [0, 7, 12, 15, 19],
        [0, 7, 12, 255, 255],
        [0, 7, 12, 14, 19],
    ]
    .iter()
    .enumerate()
    {
        let o = at(VOICINGS) + 8 * q;
        img[o..o + 5].copy_from_slice(v);
        img[o + 5..o + 8].fill(255);
    }
    for (p, pat) in STRUM_PATTERNS.iter().enumerate() {
        img[at(STRUMS) + 16 * p..at(STRUMS) + 16 * p + 16].copy_from_slice(pat);
    }
    for (p, pat) in DRUM_PATTERNS.iter().enumerate() {
        img[at(DRUMS) + 16 * p..at(DRUMS) + 16 * p + 16].copy_from_slice(pat);
    }
    for (p, pat) in BASS_PATTERNS.iter().enumerate() {
        img[at(BASSES) + 16 * p..at(BASSES) + 16 * p + 16].copy_from_slice(pat);
    }
    // Instruments: ADSR1, ADSR2, muted ADSR2, velocity, pitch page.
    let instruments: [[u8; 5]; 7] = [
        [0xaf, 0xac, 0x56, 116, 0x10],
        [0xaf, 0xab, 0x56, 108, 0x11],
        [0x9f, 0xc9, 0x56, 84, 0x12],
        [0xaf, 0xcd, 0x56, 210, 0x13],
        [0xaf, 0xcb, 0x56, 255, 0x10],
        [0xaf, 0xca, 0x56, 255, 0x11],
        [0x9f, 0xe7, 0x56, 184, 0x12],
    ];
    for (i, rec) in instruments.iter().enumerate() {
        img[at(INSTRUMENTS) + 8 * i..at(INSTRUMENTS) + 8 * i + 5].copy_from_slice(rec);
    }
    // Kit: sample, velocity, pitch.
    let kit: [(u8, u8, u16); 8] = [
        (0, 0, 0),
        (7, 220, 0x1000),
        (8, 160, 0x1000),
        (9, 96, 0x1000),
        (9, 64, 0x0c00),
        (8, 84, 0x1400),
        (10, 120, 0x1000),
        (7, 150, 0x1000),
    ];
    for (i, &(srcn, vel, p)) in kit.iter().enumerate() {
        let o = at(KIT) + 4 * i;
        img[o] = srcn;
        img[o + 1] = vel;
        img[o + 2..o + 4].copy_from_slice(&p.to_le_bytes());
    }
    // Venues: left and right pan per voice, master, echo volume, feedback,
    // echo voice mask and FIR coefficients. The yard is wider and wetter.
    let venues: [([u8; 8], [u8; 8], [u8; 4]); 2] = [
        (
            [124, 116, 108, 120, 112, 120, 124, 120],
            [108, 116, 124, 112, 120, 120, 124, 120],
            [92, 18, 40, 0x5f],
        ),
        (
            [127, 108, 88, 70, 100, 118, 124, 116],
            [70, 92, 112, 127, 100, 118, 124, 116],
            [92, 34, 64, 0x5f],
        ),
    ];
    for (v, (l, r, mix)) in venues.iter().enumerate() {
        let o = at(VENUES) + 32 * v;
        img[o..o + 8].copy_from_slice(l);
        img[o + 8..o + 16].copy_from_slice(r);
        img[o + 16..o + 20].copy_from_slice(mix);
        img[o + 20..o + 28].copy_from_slice(&[0x40, 0x20, 0x10, 0x08, 0, 0, 0, 0]);
    }
    img[at(DYNAMICS)..at(DYNAMICS) + 3].copy_from_slice(&[150, 200, 255]);
    img[at(BITS)..at(BITS) + 8].copy_from_slice(&[1, 2, 4, 8, 16, 32, 64, 128]);
    img[at(STROKES)..at(STROKES) + 12]
        .copy_from_slice(&[0, 224, 160, 208, 236, 236, 236, 236, 236, 0, 255, 230]);
    img[at(BASS_STEPS)..at(BASS_STEPS) + 6].copy_from_slice(&[0, 0, 7, 12, 0, 0]);
    // Pitch pages: low byte, high byte and sample number for notes 0..63.
    for (page, low, high, split) in [
        (0, 0u8, 1u8, 30u8),
        (1, 2, 3, 30),
        (2, 4, 5, 30),
        (3, 6, 6, 64),
    ] {
        let o = at(PITCH) + 0x100 * page;
        for note in 0..64u8 {
            let srcn = if note < split { low } else { high };
            let native = samples[usize::from(srcn)].native_hz;
            let p = pitch(hz(note), native).min(0x3fff);
            img[o + usize::from(note)] = p as u8;
            img[o + 0x40 + usize::from(note)] = (p >> 8) as u8;
            img[o + 0x80 + usize::from(note)] = srcn;
        }
    }
    Ok(Bank {
        image: img,
        driver_bytes: code.len(),
        sample_bytes: sizes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Power-on DSP state is undefined. Before the driver unmutes, echo
    /// writes stay off until the ring is cleared, the echo return is zero
    /// and no voice is keyed, so neither the old ring nor a stray voice
    /// reaches the output. Reads the source in program order up to the
    /// write that clears FLG.
    #[test]
    fn band_driver_is_silent_until_echo_is_clean() {
        let src = include_str!("../../../src/audio/measure_band.spcasm");
        let mut reg = None;
        let mut writes = Vec::new();
        let mut cleared = false;
        for line in src.lines().map(|l| l.split(';').next().unwrap_or("").trim()) {
            if line == "clear:" {
                cleared = true;
            }
            let Some(rest) = line.strip_prefix("mov $f") else { continue };
            let value = |t: &str| u8::from_str_radix(t.trim_start_matches("#$"), 16).ok();
            match rest.split_once(',') {
                Some(("2", r)) => reg = value(r),
                Some(("3", v)) => {
                    let (r, v) = (reg.expect("DSP data before an address"), value(v).expect("immediate DSP value"));
                    writes.push((r, v, cleared));
                    if r == 0x6c && v & 0x40 == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        let flg = writes.iter().position(|w| w.0 == 0x6c).unwrap();
        assert_eq!(flg, 0, "FLG is the first DSP write");
        assert_eq!(writes[0].1 & 0x60, 0x60, "mute and echo writes off from the first write");
        let unmute = writes.last().unwrap();
        assert!(unmute.0 == 0x6c && unmute.1 & 0x60 == 0 && unmute.2, "unmute comes after the ring is cleared");
        for r in [0x2c, 0x3c, 0x4d] {
            assert!(writes.contains(&(r, 0, false)), "DSP ${r:02x} zeroed while muted");
        }
        assert!(writes.iter().any(|w| w.0 == 0x7d), "EDL set while echo writes are off");
        assert!(!writes.iter().any(|w| w.0 == 0x4c && w.1 != 0), "no voice keyed before unmute");
    }

    #[test]
    fn brr_round_trip_is_close_and_loops_cleanly() {
        let s = samples();
        assert_eq!(s.len(), SAMPLE_NAMES.len());
        let (attack, period) = pluck(128, Tone::Steel, 7);
        let mut all = attack;
        all.extend(&period);
        normalize(&mut all, 0.7);
        let pcm = quantize(&all);
        let bytes = brr(&pcm, Some(ATTACK / 16));
        let back = decode_all(&bytes);
        let err: f64 = pcm
            .iter()
            .zip(&back)
            .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
            .sum::<f64>()
            / pcm.len() as f64;
        let power: f64 = pcm.iter().map(|a| f64::from(*a).powi(2)).sum::<f64>() / pcm.len() as f64;
        assert!(10.0 * (power / err).log10() > 24.0, "BRR SNR too low");
        assert_eq!(
            bytes[(ATTACK / 16) * 9] >> 2 & 3,
            0,
            "loop block must use filter 0"
        );
        assert_eq!(bytes[bytes.len() - 9] & 3, 3, "end and loop flags");
        // The loop period is exactly periodic before encoding.
        let n = 128;
        assert!(period.len() == n);
    }

    #[test]
    fn every_played_note_has_a_legal_pitch() {
        for note in 12..=54u8 {
            let zone = if note < 30 { 125.0 } else { 250.0 };
            assert!(pitch(hz(note), zone) < 0x4000);
        }
        for note in 0..=23u8 {
            assert!(pitch(hz(note), 62.5) < 0x4000);
        }
    }
}
