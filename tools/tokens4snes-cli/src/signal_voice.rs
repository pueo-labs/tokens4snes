//! Concurrent Option A Formant-Wave Signal Voice (#8, speech.md H1/H2).
//!
//! Synthesizes 16 looped one-period Klatt-style formant-wave BRR targets (36 B
//! each = 576 B) + 3 stop-burst one-shots (P, T, K = 621 B) inside a <= 4 KiB
//! ARAM bank driven by `src/audio/formant_voice.spcasm`, and verifies concurrent
//! 5A22 token compute + speech streaming + mouth sync + mute/cancel/fault drills
//! on both Snes9x 1.63 and Mesen-S (`signal-voice-check`).

use crate::speech_fe::SpeechFrontEnd;
use crate::{emu, flag_path, rombuild, scene_tiles, sfc, spc700, voice};
use std::path::Path;

const AUDIO_MARKER: &[u8] = b"TOKENS4SNES-AUDIO\0";
const STREAM_MARKER: &[u8] = b"SIG-VOICE-STREAM\0";
const ARAM_BUDGET_BYTES: usize = 4096;
const CANARY_VAL: u16 = 0xac35;

const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_X: u16 = 1 << 9;

/// Formant parameters `(F1, B1, F2, B2, F3, B3)` in Hz for the 16 Option A
/// voiced formant-wave targets (0..15, matching `speech_fe` phone IDs).
const FORMANT_TARGETS: [(f64, f64, f64, f64, f64, f64); 16] = [
    (270.0, 60.0, 2290.0, 100.0, 3010.0, 140.0), // 0 IY
    (390.0, 60.0, 1990.0, 100.0, 2550.0, 140.0), // 1 IH
    (530.0, 65.0, 1840.0, 100.0, 2480.0, 140.0), // 2 EH
    (660.0, 75.0, 1720.0, 110.0, 2410.0, 140.0), // 3 AE
    (730.0, 80.0, 1090.0, 95.0, 2440.0, 140.0),  // 4 AA
    (570.0, 70.0, 840.0, 85.0, 2410.0, 140.0),   // 5 AO
    (440.0, 65.0, 1020.0, 90.0, 2240.0, 140.0),  // 6 UH
    (300.0, 60.0, 870.0, 85.0, 2240.0, 140.0),   // 7 UW
    (600.0, 75.0, 1200.0, 95.0, 2390.0, 140.0),  // 8 AH
    (490.0, 70.0, 1350.0, 95.0, 1690.0, 120.0),  // 9 ER
    (280.0, 90.0, 950.0, 140.0, 2200.0, 180.0),  // 10 M (nasal)
    (300.0, 90.0, 1450.0, 140.0, 2300.0, 180.0), // 11 N (nasal)
    (360.0, 70.0, 1050.0, 110.0, 2600.0, 160.0), // 12 L
    (420.0, 70.0, 1300.0, 110.0, 1650.0, 130.0), // 13 R
    (300.0, 65.0, 620.0, 80.0, 2200.0, 150.0),   // 14 W
    (280.0, 65.0, 2250.0, 105.0, 2900.0, 150.0), // 15 Y
];

/// Mouth pose (0=pressed/bilabial, 1=wide, 2=rounded/narrow, 3=relaxed) for phones 0..23.
const MOUTH_POSES: [u8; 24] = [
    2, 2, 1, 1, 1, 2, 2, 2, 1, 1, 0, 2, 1, 1, 2, 2, // 0..15 voiced
    2, 2, 2, 1, // 16..19 S, SH, F, HH
    0, 1, 1, 3, // 20..23 P, T, K, PAU
];

/// Original Apache-2.0 Klatt-style 3-formant cascade resonator rendering one
/// 64-sample periodic glottal wave at 8 kHz (F0_ref = 125 Hz) -> 36-byte BRR loop.
fn synthesize_formant_brr(f: (f64, f64, f64, f64, f64, f64)) -> [u8; 36] {
    let fs = 8000.0f64;
    let n = 64usize;
    let mut wave = [0.0f64; 64];
    // Periodic harmonic synthesis weighted by cascade of 3 digital 2-pole resonators.
    let res_gain = |freq: f64, fc: f64, bw: f64| -> (f64, f64) {
        let r = (-std::f64::consts::PI * bw / fs).exp();
        let th = std::f64::consts::TAU * fc / fs;
        let w = std::f64::consts::TAU * freq / fs;
        // H(e^jw) = (1 - 2r cos(th) + r^2) / (1 - 2r cos(th) e^-jw + r^2 e^-2jw)
        let num = 1.0 - 2.0 * r * th.cos() + r * r;
        let re = 1.0 - 2.0 * r * th.cos() * w.cos() + r * r * (2.0 * w).cos();
        let im = 2.0 * r * th.cos() * w.sin() - r * r * (2.0 * w).sin();
        let d2 = (re * re + im * im).max(1e-9);
        (num * re / d2, -num * im / d2)
    };
    let cmul = |a: (f64, f64), b: (f64, f64)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    for h in 1..=28usize {
        let hz = 125.0 * h as f64;
        // Rosenberg-like glottal spectral tilt (-12 dB/oct rolloff above fundamental).
        let src = 1.0 / (h as f64).powf(1.25);
        let h1 = res_gain(hz, f.0, f.1);
        let h2 = res_gain(hz, f.2, f.3);
        let h3 = res_gain(hz, f.4, f.5);
        let total = cmul(cmul(h1, h2), h3);
        let amp = src * (total.0 * total.0 + total.1 * total.1).sqrt();
        let phase = total.1.atan2(total.0);
        for (i, slot) in wave.iter_mut().enumerate() {
            let th = std::f64::consts::TAU * (h * i) as f64 / n as f64 + phase;
            *slot += amp * th.sin();
        }
    }
    let peak = wave.iter().map(|v| v.abs()).fold(1e-6f64, f64::max);
    let pcm: [i16; 64] = std::array::from_fn(|i| {
        ((wave[i] / peak) * 22000.0).clamp(-28000.0, 28000.0) as i16
    });
    let (mut brr, _, _) = voice::encode_brr(&pcm, true);
    brr[27] |= 0x03; // END + LOOP back to sample 0
    brr.try_into().expect("64-sample formant wave is 36 BRR bytes")
}

/// Original stop-burst one-shot BRR (20 ms closure + 24 ms shaped release + END = 207 B).
fn synthesize_stop_burst_brr(kind: usize) -> Vec<u8> {
    let mut seed = [0xace1u16, 0x51a7, 0x3b9d][kind];
    let mut prev = 0i32;
    let mut pcm = vec![0i16; 352]; // 44 ms at 8 kHz (22 blocks * 9 = 198 B + 9 B END = 207 B)
    for (i, slot) in pcm.iter_mut().enumerate() {
        seed = (seed >> 1) ^ (0xb400 & 0u16.wrapping_sub(seed & 1));
        let n = i32::from(seed as i16) / 3;
        let shaped = match kind {
            0 => (n + prev) / 2,         // P: low-passed bilabial burst
            1 => n - prev,               // T: crisp high-passed alveolar burst
            _ => (n * 2 - prev) / 2,     // K: mid-band velar burst
        };
        prev = n;
        if (160..352).contains(&i) {
            let env = (352 - i) as i32;
            *slot = ((shaped * env) / 192).clamp(-26000, 26000) as i16;
        }
    }
    let (mut brr, _, _) = voice::encode_brr(&pcm, false);
    brr.extend_from_slice(&[0x01, 0, 0, 0, 0, 0, 0, 0, 0]);
    brr
}

pub(crate) struct SoundPackBudget {
    pub driver_bytes: usize,
    pub dir_and_tables_bytes: usize,
    pub voiced_brr_bytes: usize,
    pub burst_brr_bytes: usize,
    /// The 9 B silent stub sample behind directory entry 19.
    pub stub_brr_bytes: usize,
    /// Bytes of the `$0200..` upload that no named part occupies: the unused tail of the
    /// driver page range, gaps between the tables, and the final 16 B alignment pad.
    pub unused_bytes: usize,
    pub echo_bytes: usize,
    pub total_aram_bytes: usize,
}

impl SoundPackBudget {
    /// Sum of every part. `build_apu_bank` refuses a budget where this is not the total.
    pub(crate) fn parts_sum(&self) -> usize {
        self.driver_bytes
            + self.dir_and_tables_bytes
            + self.voiced_brr_bytes
            + self.burst_brr_bytes
            + self.stub_brr_bytes
            + self.unused_bytes
            + self.echo_bytes
    }
}

/// ARAM origin of the upload.
const BANK_ORG: usize = 0x0200;
/// Bank offset of the DSP sample directory (ARAM `$0600`).
const DIR_OFF: usize = 0x0400;
/// Directory entries the builder writes: 16 voiced, 3 bursts, 1 stub.
const DIR_ENTRIES: usize = 20;
/// Bank offset of the mouth pose map (ARAM `$0680`).
const MOUTH_OFF: usize = 0x0480;
/// Bank offset where the samples start (ARAM `$0700`).
const SAMPLES_OFF: usize = 0x0500;
/// The S-DSP echo ring is 4 B when `EDL = 0`. The driver points `ESA` at `$0c00`.
const ECHO_EDL0_BYTES: usize = 4;
const ECHO_START: usize = 0x0c00;

/// Value of a `name = $hhhh` equate in the driver source.
fn driver_equate(src: &str, name: &str) -> Result<usize, String> {
    src.lines()
        .find_map(|l| {
            let (lhs, rhs) = l.split_once('=')?;
            (lhs.trim() == name).then(|| rhs.trim().trim_start_matches('$'))
        })
        .and_then(|h| usize::from_str_radix(h.split_whitespace().next()?, 16).ok())
        .ok_or_else(|| format!("formant_voice driver has no `{name}` equate"))
}

pub(crate) fn build_apu_bank(repo: &Path) -> Result<(Vec<u8>, SoundPackBudget), String> {
    let raw = sfc::read_capped(&repo.join("src/audio/formant_voice.spcasm"), 32_768)?;
    let src = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let (origin, code) = spc700::assemble_at(src)?;
    if origin != 0x0200 || code.len() > 0x0400 {
        return Err(format!(
            "formant_voice driver at ${origin:04x} ({} B) exceeds $0200..$05ff",
            code.len()
        ));
    }
    // The event queue is four parallel arrays the driver declares as equates.
    let q_phone = driver_equate(src, "q_phone")?;
    let q_dur = driver_equate(src, "q_dur")?;
    let q_phi = driver_equate(src, "q_phi")?;
    let mouth_tab = driver_equate(src, "mouth_tab")?;
    let queue_bytes = (q_phi + (q_dur - q_phone))
        .checked_sub(q_phone)
        .ok_or("formant_voice queue equates are out of order")?;
    let dir_bytes = DIR_ENTRIES * 4;
    if mouth_tab != BANK_ORG + MOUTH_OFF
        || DIR_OFF + dir_bytes > MOUTH_OFF
        || q_phone < mouth_tab + MOUTH_POSES.len()
        || q_phone + queue_bytes > BANK_ORG + SAMPLES_OFF
        || code.len() > DIR_OFF
    {
        return Err("formant_voice directory, mouth map and queue overlap or leave the table page".into());
    }
    let mut bank = vec![0u8; SAMPLES_OFF]; // covers $0200..$06ff
    bank[..code.len()].copy_from_slice(&code);
    // Mouth pose table at ARAM $0680 (offset $0480)
    bank[MOUTH_OFF..MOUTH_OFF + MOUTH_POSES.len()].copy_from_slice(&MOUTH_POSES);

    // Samples start at ARAM $0700 (offset $0500)
    let mut voiced_bytes = 0usize;
    for (id, &f) in FORMANT_TARGETS.iter().enumerate() {
        let aram_addr = (0x0200 + bank.len()) as u16;
        let dir_off = 0x0400 + id * 4;
        bank[dir_off..dir_off + 2].copy_from_slice(&aram_addr.to_le_bytes());
        bank[dir_off + 2..dir_off + 4].copy_from_slice(&aram_addr.to_le_bytes());
        let brr = synthesize_formant_brr(f);
        voiced_bytes += brr.len();
        bank.extend_from_slice(&brr);
    }
    let mut burst_bytes = 0usize;
    for kind in 0..3usize {
        let aram_addr = (0x0200 + bank.len()) as u16;
        let dir_off = 0x0400 + (16 + kind) * 4;
        bank[dir_off..dir_off + 2].copy_from_slice(&aram_addr.to_le_bytes());
        bank[dir_off + 2..dir_off + 4].copy_from_slice(&aram_addr.to_le_bytes());
        let brr = synthesize_stop_burst_brr(kind);
        burst_bytes += brr.len();
        bank.extend_from_slice(&brr);
    }
    // Silent stub at entry 19
    let stub_addr = (0x0200 + bank.len()) as u16;
    bank[0x0400 + 19 * 4..0x0400 + 19 * 4 + 2].copy_from_slice(&stub_addr.to_le_bytes());
    bank[0x0400 + 19 * 4 + 2..0x0400 + 19 * 4 + 4].copy_from_slice(&stub_addr.to_le_bytes());
    let stub = [0x03u8, 0, 0, 0, 0, 0, 0, 0, 0];
    bank.extend_from_slice(&stub);

    if BANK_ORG + bank.len() > ECHO_START {
        return Err(format!(
            "formant voice bank ends at ${:04x}, overlapping $0c00 echo buffer",
            0x0200 + bank.len()
        ));
    }
    bank.resize(bank.len().next_multiple_of(16), 0);
    // The total is the padded upload plus the 4 B EDL=0 echo ring at $0c00, which lies
    // outside the upload.
    let total_aram_bytes = bank.len() + ECHO_EDL0_BYTES;
    if total_aram_bytes > ARAM_BUDGET_BYTES {
        return Err(format!(
            "formant voice ARAM {total_aram_bytes} B > 4 KiB Option A budget"
        ));
    }
    let budget = SoundPackBudget {
        driver_bytes: code.len(),
        dir_and_tables_bytes: dir_bytes + MOUTH_POSES.len() + queue_bytes,
        voiced_brr_bytes: voiced_bytes,
        burst_brr_bytes: burst_bytes,
        stub_brr_bytes: stub.len(),
        unused_bytes: 0,
        echo_bytes: ECHO_EDL0_BYTES,
        total_aram_bytes,
    };
    let named = budget.parts_sum();
    let budget = SoundPackBudget {
        unused_bytes: total_aram_bytes
            .checked_sub(named)
            .ok_or_else(|| format!("formant voice parts total {named} B, more than {total_aram_bytes} B"))?,
        ..budget
    };
    Ok((bank, budget))
}

/// Exact Rust reference for the 65816 deterministic 8-token compute workload.
fn ref_tokens_and_crc() -> ([u8; 8], u16) {
    let mut state = [0u8; 64];
    for (i, s) in state.iter_mut().enumerate() {
        *s = ((i as u8).wrapping_shl(1)) ^ 0x5a;
    }
    let mut crc = 0xffffu16;
    let mut tokens = [0u8; 8];
    let mut step = 0usize;
    let mut tok_idx = 0usize;
    while tok_idx < 8 {
        for _ in 0..48 {
            let mut a = state[63];
            for s in &mut state {
                let (s1, c1) = a.overflowing_add(*s);
                let c2 = (s1 & 0x80) != 0;
                let s2 = s1 << 1;
                let s3 = s2.wrapping_add(*s).wrapping_add(u8::from(c2));
                let _ = c1;
                a = s3 ^ 0x3d;
                *s = a;
            }
        }
        step += 1;
        if step.is_multiple_of(2) {
            let t = state[0] ^ state[21] ^ state[42];
            tokens[tok_idx] = t;
            crc ^= u16::from(t) << 8;
            for _ in 0..8 {
                if crc & 0x8000 != 0 {
                    crc = (crc << 1) ^ 0x1021;
                } else {
                    crc <<= 1;
                }
            }
            tok_idx += 1;
        }
    }
    (tokens, crc)
}

fn encode_utterance_stream(fe: &SpeechFrontEnd, text: &str) -> Vec<u8> {
    let utt = fe.synthesize_utterance(text);
    let mut out = Vec::new();
    for ev in utt.events.iter().take(32) {
        let pid = ev.phone & 0x1f;
        let dur = ev.dur_ticks.clamp(3, 20);
        // Pack pitch into compact f0_idx (0..63): pitch = $0280 + (idx << 4)
        let idx = ((ev.f0_pitch.saturating_sub(0x0280) + 8) >> 4).min(63) as u8;
        out.push(pid);
        out.push(dur);
        out.push(idx);
    }
    out
}

fn build_rom(repo: &Path) -> Result<(Vec<u8>, SoundPackBudget, usize), String> {
    let (apu, budget) = build_apu_bank(repo)?;
    let (art, art_bytes) = voice::portrait_art_for(true);
    let fe = SpeechFrontEnd::train()?;
    let stream = encode_utterance_stream(&fe, "LOUD NOISE.");
    let phone_count = stream.len() / 3;

    let d_apu = format!("APU_IMAGE_BYTES={}", apu.len());
    let d_art = format!("PORTRAIT_BYTES={art_bytes}");
    let mut rom = rombuild::diagnostic(
        repo,
        "bench_signal_voice.s",
        &[d_apu.as_str(), d_art.as_str()],
        AUDIO_MARKER,
    )?;

    let fill = |rom: &mut [u8], marker: &[u8], data: &[u8]| -> Result<(), String> {
        let at = rom
            .windows(marker.len())
            .position(|w| w == marker)
            .ok_or_else(|| format!("missing slot {:?}", String::from_utf8_lossy(marker)))?
            + marker.len();
        rom.get_mut(at..at + data.len())
            .ok_or("slot overflows ROM")?
            .copy_from_slice(data);
        Ok(())
    };
    fill(&mut rom, AUDIO_MARKER, &apu)?;
    fill(&mut rom, voice::PORTRAIT_MARKER, &art)?;
    let mut st_payload = Vec::with_capacity(2 + stream.len());
    st_payload.extend_from_slice(&(phone_count as u16).to_le_bytes());
    st_payload.extend_from_slice(&stream);
    fill(&mut rom, STREAM_MARKER, &st_payload)?;

    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok((rom, budget, phone_count))
}

fn frame_peak(audio: &emu::AudioTrace, frame_1based: usize) -> u16 {
    if frame_1based == 0 || frame_1based > audio.ends.len() {
        return 0;
    }
    let start = if frame_1based == 1 {
        0
    } else {
        audio.ends[frame_1based - 2]
    };
    let end = audio.ends[frame_1based - 1];
    audio.samples[start..end]
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0)
}

/// Run `signal-voice-check --core <libretro.so>`: exercises all #8 acceptance gates
/// on the real concurrent Option A formant-wave cartridge.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("signal-voice-check requires --core <libretro.so>")?;
    let (rom, budget, phone_count) = build_rom(repo)?;
    let (want_toks, want_crc) = ref_tokens_and_crc();

    // 1. Voice ON concurrent run (8-token compute + live caption + formant speech + mouth sync).
    let (run_on, audio_on) = emu::drive_audio_views(&core, &rom, 120, |_| 0, &[10, 115])?;
    let w_on = run_on.wram_prefix(0x0340)?;
    let canary_on = u16::from_le_bytes([w_on[0x01b0], w_on[0x01b1]]);
    let got_crc_on = u16::from_le_bytes([w_on[0x030a], w_on[0x030b]]);
    let sent_on = u16::from_le_bytes([w_on[0x030c], w_on[0x030d]]) as usize;
    let first_sent_f = u16::from_le_bytes([w_on[0x030e], w_on[0x030f]]) as usize;
    let total_vblanks = u16::from_le_bytes([w_on[0x0314], w_on[0x0315]]) as usize;
    let first_mouth_f = u16::from_le_bytes([w_on[0x032e], w_on[0x032f]]) as usize;
    let mouth_seen = w_on[0x032c];
    if canary_on != CANARY_VAL
        || w_on[0x0300] != 1
        || w_on[0x0302..0x030a] != want_toks
        || got_crc_on != want_crc
        || sent_on != phone_count
    {
        return Err(format!(
            "voice-on run failed: done={} sent={sent_on}/{phone_count} crc=${got_crc_on:04x} (want ${want_crc:04x}) canary=${canary_on:04x}",
            w_on[0x0300]
        ));
    }
    // Convert post-IPL VBlank counters into absolute emulator frame indices.
    let ipl_frames = 120usize.saturating_sub(total_vblanks);
    let abs_sent_f = ipl_frames + first_sent_f;
    let abs_mouth_f = ipl_frames + first_mouth_f;
    // Check audible onset latency & mouth sync skew.
    let first_audible_f = (1..=120)
        .find(|&f| frame_peak(&audio_on, f) > 256)
        .ok_or("voice-on produced no audible formant speech")?;
    let peak_on = audio_on
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    if !(1500..32_500).contains(&peak_on) {
        return Err(format!("voice-on peak {peak_on} out of clean speech range"));
    }
    let onset_latency_f = first_audible_f.abs_diff(abs_sent_f);
    let mouth_skew_f = abs_mouth_f.abs_diff(first_audible_f);
    if onset_latency_f > 3 {
        return Err(format!(
            "caption-to-audible latency {onset_latency_f} frames > 3 (sent abs f={abs_sent_f}, audible f={first_audible_f})"
        ));
    }
    if first_mouth_f == 0 || mouth_skew_f > 2 || mouth_seen == 0 {
        return Err(format!(
            "mouth sync failed: mouth abs f={abs_mouth_f}, audible f={first_audible_f}, mask=${mouth_seen:02x}"
        ));
    }
    // Check rendered caption row 26 ("LOUD NOISE") matches on screen.
    let view_on = emu::crop_black(&audio_on.views[1].1);
    scene_tiles::verify_caption(&view_on, 26, "LOUD NOISE")?;

    // 2. Voice MUTED run (hold Y through IPL boot): MUST produce identical tokens, CRC, caption, and silent PCM!
    let (run_mute, audio_mute) = emu::drive_audio_views(
        &core,
        &rom,
        120,
        |f| if f <= 16 { BTN_Y } else { 0 },
        &[115],
    )?;
    let w_mute = run_mute.wram_prefix(0x0340)?;
    let got_crc_mute = u16::from_le_bytes([w_mute[0x030a], w_mute[0x030b]]);
    if w_mute[0x0300] != 1 || w_mute[0x0302..0x030a] != want_toks || got_crc_mute != want_crc {
        return Err("voice-muted run diverged in tokens or CRC from voice-on".into());
    }
    let peak_mute = audio_mute
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    if peak_mute > 32 {
        return Err(format!("voice-muted run leaked audio (peak {peak_mute})"));
    }
    let view_mute = emu::crop_black(&audio_mute.views[0].1);
    scene_tiles::verify_caption(&view_mute, 26, "LOUD NOISE")?;

    // 3. Mid-utterance B-cancel / scene-switch drill: press B on frame 20 -> silent within <=3 frames!
    let (run_can, audio_can) = emu::drive_audio(
        &core,
        &rom,
        85,
        |f| if (20..=22).contains(&f) { BTN_B } else { 0 },
    )?;
    let w_can = run_can.wram_prefix(0x0340)?;
    let cancel_f_rel = u16::from_le_bytes([w_can[0x0312], w_can[0x0313]]) as usize;
    let can_vblanks = u16::from_le_bytes([w_can[0x0314], w_can[0x0315]]) as usize;
    let cancel_f = 85usize.saturating_sub(can_vblanks) + cancel_f_rel;
    if w_can[0x0318] != 1 || cancel_f_rel == 0 {
        return Err("mid-utterance B-cancel did not trigger".into());
    }
    // Verify it sounded BEFORE cancel and stayed dead silent AFTER cancel+3..80!
    let pre_peak = (1..cancel_f).map(|f| frame_peak(&audio_can, f)).max().unwrap_or(0);
    let post_peak = (cancel_f + 3..=80)
        .map(|f| frame_peak(&audio_can, f))
        .max()
        .unwrap_or(0);
    if pre_peak < 1000 || post_peak > 32 {
        return Err(format!(
            "B-cancel stale audio check failed at frame {cancel_f}: pre_peak={pre_peak}, post_peak={post_peak}"
        ));
    }

    // 4. Fault drill (hold X through IPL boot): invalid phone ID $77 + 20-event queue overflow + clean cancel!
    let (run_flt, _) = emu::drive_audio(
        &core,
        &rom,
        65,
        |f| if f <= 16 { BTN_X } else { 0 },
    )?;
    let w_flt = run_flt.wram_prefix(0x0340)?;
    let flt_status = w_flt[0x0310];
    let flt_crc = u16::from_le_bytes([w_flt[0x030a], w_flt[0x030b]]);
    let flt_canary = u16::from_le_bytes([w_flt[0x01b0], w_flt[0x01b1]]);
    if flt_canary != CANARY_VAL
        || w_flt[0x0300] != 1
        || w_flt[0x0302..0x030a] != want_toks
        || flt_crc != want_crc
        || (flt_status & 0xc0) != 0xc0
    {
        return Err(format!(
            "fault drill failed: done={} status=${flt_status:02x} (want $c0 bits) crc=${flt_crc:04x} canary=${flt_canary:04x}",
            w_flt[0x0300]
        ));
    }

    Ok(format!(
        "signal-voice-check {} OK (T0/T2 invariant CRC ${want_crc:04x}, ARAM {} B <= 4 KiB [drv {} + dir, mouth map and queue {} + 16 formant {} + 3 bursts {} + stub {} + unused and pad {} + echo {}]) | ON peak={peak_on} onset={onset_latency_f}f mouth_skew={mouth_skew_f}f | MUTE peak={peak_mute} | CANCEL@{cancel_f}f post_peak={post_peak} | FAULT status=${flt_status:02x}",
        &sfc::sha256_hex(&rom)[..12],
        budget.total_aram_bytes,
        budget.driver_bytes,
        budget.dir_and_tables_bytes,
        budget.voiced_brr_bytes,
        budget.burst_brr_bytes,
        budget.stub_brr_bytes,
        budget.unused_bytes,
        budget.echo_bytes,
    ))
}

/// Labelled SHA-256 digest of the cartridge `signal-voice-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![("bench_signal_voice".to_string(), sfc::sha256_hex(&build_rom(repo)?.0))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdsp::{FaultMode, Spc700Runner};

    #[test]
    fn formant_voice_bank_fits_4k_and_runs_in_independent_sdsp() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (bank, budget) = build_apu_bank(&repo).unwrap();
        assert!(budget.total_aram_bytes <= ARAM_BUDGET_BYTES);
        assert_eq!(budget.voiced_brr_bytes, 16 * 36);
        assert_eq!(budget.burst_brr_bytes, 3 * 207);
        // Every part, the unused remainder included, sums to the printed total, and the
        // total is the padded upload plus the echo ring.
        assert_eq!(budget.parts_sum(), budget.total_aram_bytes);
        assert_eq!(budget.total_aram_bytes, bank.len() + budget.echo_bytes);
        assert_eq!(budget.dir_and_tables_bytes, 20 * 4 + MOUTH_POSES.len() + 4 * 16);
        assert!(budget.unused_bytes < bank.len());

        // Execute the assembled formant_voice.spcasm directly inside our independent
        // Rust Spc700Runner + Sdsp (zero emulator needed!).
        let mut cpu = Spc700Runner::new(0x0200, FaultMode::None);
        cpu.load(0x0200, &bank);
        let mut boot_pcm = Vec::new();
        while cpu.read_spc_port(3) != 0xa5 {
            cpu.step(&mut boot_pcm).unwrap();
        }
        // Send L (12), AA (4), S (16 - NON + EDL=0 FIR), P (20 - burst)
        let mut epoch = cpu.read_spc_port(0);
        for &(pid, dur, f0) in &[(12u8, 6u8, 24u8), (4, 8, 28), (16, 6, 20), (20, 6, 20)] {
            epoch = epoch.wrapping_add(1).max(1);
            cpu.write_cpu_port(1, pid);
            cpu.write_cpu_port(2, dur);
            cpu.write_cpu_port(3, f0);
            cpu.write_cpu_port(0, epoch);
            let mut tmp = Vec::new();
            while cpu.read_spc_port(0) != epoch {
                cpu.step(&mut tmp).unwrap();
            }
        }
        let pcm = cpu.run_samples(16_000).unwrap(); // 0.5 s
        let peak = pcm.iter().flatten().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 1500 && peak < 32_000, "unexpected formant peak {peak}");

        // Send invalid phone $77 -> bit 7 ($80) must assert cleanly.
        epoch = epoch.wrapping_add(1).max(1);
        cpu.write_cpu_port(1, 0x77);
        cpu.write_cpu_port(0, epoch);
        let mut tmp = Vec::new();
        while cpu.read_spc_port(0) != epoch {
            cpu.step(&mut tmp).unwrap();
        }
        assert_eq!(cpu.read_spc_port(1) & 0x80, 0x80);
    }
}
