//! Measure filter-zero native BRR units before choosing a speech inventory.
use crate::{emu, flag_path, flag_value, rombuild, sfc, sound};
use std::path::Path;

fn level(nibble: i32, shift: u8) -> i32 {
    ((nibble << shift) >> 1) * 2
}

pub(crate) fn block(samples: &[i16]) -> ([u8; 9], u64) {
    let mut best = ([0; 9], u64::MAX);
    for shift in 0..=12 {
        let mut bytes = [0; 9];
        bytes[0] = shift << 4;
        let mut error = 0;
        for (i, &sample) in samples.iter().enumerate() {
            let input = i32::from(sample);
            // The sixteen legal filter-zero levels increase monotonically.
            let step = 1 << shift;
            let lower = input.div_euclid(step).clamp(-8, 7);
            let upper = (lower + 1).min(7);
            let nibble =
                if (level(upper, shift) - input).abs() < (level(lower, shift) - input).abs() {
                    upper
                } else {
                    lower
                };
            let delta = i64::from(level(nibble, shift) - input);
            error += (delta * delta) as u64;
            bytes[1 + i / 2] |= (nibble as u8 & 15) << (4 * (1 - i % 2));
        }
        if error < best.1 {
            best = (bytes, error);
        }
    }
    best
}

/// Filter zero's only full negative level is nibble 8 at shift 12.
/// Keep the chosen block scales. For each offending window change the
/// source sample nearest the next legal level, preferring the latest on ties.
fn encode(samples: &[i16], looped: bool) -> (Vec<u8>, u64, usize) {
    let mut bytes = Vec::with_capacity(samples.len().div_ceil(16) * 9);
    let mut error = 0;
    for chunk in samples.chunks(16) {
        let (b, e) = block(chunk);
        bytes.extend(b);
        error += e;
    }
    let mut changes = 0;
    // The padding nibble is zero. A loop wrapping directly onto its first
    // real sample needs two more windows for the seam.
    let seam = if looped && !samples.is_empty() && samples.len().is_multiple_of(16) {
        2
    } else {
        0
    };
    for i in 2..samples.len() + seam {
        let indices = [i - 2, i - 1, i].map(|j| j % samples.len());
        let full = |j: usize| {
            let b = j / 16 * 9;
            let shift = 4 * (1 - j % 2);
            bytes[b] >> 4 == 12 && (bytes[b + 1 + j % 16 / 2] >> shift) & 15 == 8
        };
        if indices.into_iter().all(full) {
            // For input x near -32768, moving to -28672 costs less as x
            // approaches -28672. max_by_key resolves ties to the last item.
            let j = indices.into_iter().max_by_key(|&j| samples[j]).unwrap();
            let diff = i64::from(samples[j]) + 32768;
            error += (4096 * (4096 - 2 * diff)) as u64;
            bytes[j / 16 * 9 + 1 + j % 16 / 2] |= 1 << (4 * (1 - j % 2)); // nibble 8 -> 9
            changes += 1;
        }
    }
    (bytes, error, changes)
}

pub(crate) fn study(repo: &Path, args: &[String]) -> Result<String, String> {
    let path = flag_path(args, "--pcm")
        .ok_or("voice-study needs --pcm (mono signed 16-bit little-endian)")?;
    let rate: u32 = flag_value(args, "--rate")
        .and_then(|s| s.parse().ok())
        .ok_or("voice-study needs --rate")?;
    if !matches!(rate, 8000 | 12000 | 16000) {
        return Err("choose 8000, 12000 or 16000 Hz".into());
    }
    let pcm = sfc::read_capped(&path, 1024 * 1024)?;
    if pcm.is_empty() || pcm.len() % 2 != 0 {
        return Err("expected complete nonempty mono s16le samples".into());
    }
    analyze(repo, args, rate, &pcm, false)
}

fn analyze(
    repo: &Path,
    args: &[String],
    rate: u32,
    pcm: &[u8],
    require_contour: bool,
) -> Result<String, String> {
    let samples: Vec<i16> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect();
    let signal = samples
        .iter()
        .map(|&s| i64::from(s).pow(2) as u64)
        .sum::<u64>();
    let (mut encoded, squared_error, changes) = encode(&samples, false);
    // Extra silent END block avoids truncating the final data block at key-off.
    encoded.extend([1, 0, 0, 0, 0, 0, 0, 0, 0]);
    let quality = if signal == 0 {
        "silent".into()
    } else if squared_error == 0 {
        "exact".into()
    } else {
        format!(
            "{:.2} dB",
            10.0 * (signal as f64 / squared_error as f64).log10()
        )
    };
    let mut result = format!(
        "{rate} Hz, {} samples, {} BRR bytes including END, pitch ${:04X}, {changes} Gaussian guard adjustments, same-rate pre-interpolation SNR {quality}, PCM {}, BRR {}",
        pcm.len() / 2,
        encoded.len(),
        rate * 4096 / 32000,
        sfc::sha256_hex(pcm),
        sfc::sha256_hex(&encoded)
    );
    let capture = flag_path(args, "--capture");
    if let Some(core) = flag_path(args, "--core") {
        if rate != 8000 || pcm.len() > 80000 {
            return Err("native control takes up to five seconds of 8 kHz PCM".into());
        }
        result.push_str(&playback(
            repo,
            &core,
            &encoded,
            pcm,
            capture.as_deref(),
            require_contour,
        )?);
    } else if capture.is_some() {
        return Err("--capture requires --core".into());
    }
    Ok(result)
}

// The regular station driver plays sample zero at one quarter of 32 kHz
// on an A edge. Change only the size and contents of its local BRR slot.
fn playback(
    repo: &Path,
    core: &Path,
    encoded: &[u8],
    pcm: &[u8],
    capture: Option<&Path>,
    require_contour: bool,
) -> Result<String, String> {
    let (audio, size, rom_sha, end) = capture_control(repo, core, encoded, pcm.len() / 2)?;
    let active = &audio.samples[audio.ends[PLAY - 1]..audio.ends[end - 1]];
    let mut peaks = [0u16; 2];
    for pair in active {
        for ch in 0..2 {
            peaks[ch] = peaks[ch].max(pair[ch].unsigned_abs());
        }
    }
    let envelope = envelope_match(pcm, &audio, PLAY);
    if require_contour && envelope.is_none_or(|r| r < 0.90) {
        return Err("synthetic voice control lost its four-part volume contour".into());
    }
    let envelope_text = envelope
        .map(|r| format!("{r:.3}"))
        .unwrap_or_else(|| "undefined for this clip".into());
    if let Some(path) = capture {
        sound::publish_wav(&audio, path)?;
    }
    Ok(format!(
        "\nNative one-shot: {size} uploaded ARAM bytes, stereo peaks {}/{}, silent before and after, 50 ms envelope correlation {envelope_text}, ROM {}",
        peaks[0], peaks[1], rom_sha
    ))
}

const PLAY: usize = 180;

fn capture_control(
    repo: &Path,
    core: &Path,
    encoded: &[u8],
    count: usize,
) -> Result<(emu::AudioTrace, usize, String, usize), String> {
    const MARKER: &[u8] = b"TOKENS4SNES-AUDIO\0";
    let size = (272 + encoded.len()).next_multiple_of(16);
    let define = format!("APU_IMAGE_BYTES={size}");
    let mut rom = rombuild::diagnostic(repo, "bench_sound.s", &[&define], MARKER)?;
    sound::install(repo, &mut rom)?;
    let start = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing native audio slot")?
        + MARKER.len()
        + 272;
    rom.get_mut(start..start + encoded.len())
        .ok_or("native speech data exceeds its ROM slot")?
        .copy_from_slice(encoded);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;

    let end = PLAY + (count * 61).div_ceil(8000) + 12;
    let (run, audio) = emu::drive_audio(core, &rom, (end + 12) as u32, |f| {
        if (PLAY as u32..PLAY as u32 + 4).contains(&f) {
            1 << 8
        } else {
            0
        }
    })?;
    if !matches!(run.wram.get(0x14..0x18),Some([0xa5,sent,ack,1]) if sent==ack) {
        return Err("speech sample start was not acknowledged".into());
    }
    sound::verify_windows(&audio, &[(PLAY - 18, PLAY - 3, 0), (end, end + 8, 0)])?;
    Ok((audio, size, sfc::sha256_hex(&rom), end))
}

/// Use a strictly negative plateau so a large positive output is measurable
/// without aligning individual samples between different output resamplers.
fn gaussian_control(repo: &Path, core: &Path) -> Result<String, String> {
    let mut samples = vec![-24576i16; 8000];
    for start in (14..samples.len() - 2).step_by(64) {
        samples[start..start + 3].fill(i16::MIN);
    }
    // Raw blocks preserve the exact signed input and reproduce the old encoder.
    let mut raw: Vec<u8> = samples.chunks(16).flat_map(|v| block(v).0).collect();
    let (mut fixed, err, changes) = encode(&samples, false);
    if changes != 125 || err != 125 * (4096u64.pow(2)) {
        return Err("cross-block clamp accounting changed".into());
    }
    let mut report = Vec::new();
    for (b, guarded) in [(&mut raw, false), (&mut fixed, true)] {
        b.extend([1, 0, 0, 0, 0, 0, 0, 0, 0]);
        let (audio, _, _, _) = capture_control(repo, core, b, samples.len())?;
        let active = &audio.samples[audio.ends[PLAY + 8]..audio.ends[PLAY + 48]];
        let mut peaks = [i16::MIN; 2];
        let mut counts = [0usize; 2];
        for pair in active {
            for ch in 0..2 {
                peaks[ch] = peaks[ch].max(pair[ch]);
                counts[ch] += usize::from(pair[ch] > 1000);
            }
        }
        // Absolute gain and optional interpolation modes differ across cores.
        // Require an audible negative plateau on both repaired channels.
        if guarded && (active.is_empty() || peaks.iter().any(|&x| x >= -1000)) {
            return Err(format!(
                "Gaussian guarded negative plateau lost polarity: {peaks:?}"
            ));
        }
        report.push(format!(
            "{} max L/R {peaks:?}, samples above +1000 {counts:?}",
            if guarded { "guarded" } else { "raw" }
        ));
    }
    Ok(format!(
        "\nGaussian three-sample control: 125 cross-block triples, {}.",
        report.join("; ")
    ))
}

// Align RMS envelopes near the recorded controller edge. Compare energy
// variation independently of the gain applied by each emulator mixer.
fn envelope_match(pcm: &[u8], audio: &emu::AudioTrace, play: usize) -> Option<f64> {
    let mut reference: Vec<f64> = pcm
        .as_chunks::<800>()
        .0
        .iter()
        .map(|window| {
            let energy: f64 = window
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&v| f64::from(i16::from_le_bytes(v)).powi(2))
                .sum();
            (energy / 400.0).sqrt()
        })
        .collect();
    if reference.len() < 3 {
        return None;
    }
    let mean = reference.iter().sum::<f64>() / reference.len() as f64;
    for rms in &mut reference {
        *rms -= mean;
    }
    let ref_power = reference.iter().map(|v| v * v).sum::<f64>();
    let mut prefix = Vec::with_capacity(audio.samples.len() + 1);
    prefix.push(0u64);
    let mut energy = 0;
    for pair in &audio.samples {
        energy += i64::from(pair[0]).pow(2) as u64;
        prefix.push(energy);
    }
    let width = (audio.sample_rate * 0.05).round() as usize;
    let mut best: Option<f64> = None;
    for start in (audio.ends[play - 4]..audio.ends[play + 4])
        .step_by((audio.sample_rate / 1000.0).round() as usize)
    {
        if start + reference.len() * width >= prefix.len() {
            break;
        }
        let mut cross = 0.0;
        let mut sum = 0.0;
        let mut squares = 0.0;
        for (i, target) in reference.iter().enumerate() {
            let at = start + i * width;
            let rms = ((prefix[at + width] - prefix[at]) as f64 / width as f64).sqrt();
            cross += target * rms;
            sum += rms;
            squares += rms * rms;
        }
        let scale = (ref_power * (squares - sum * sum / reference.len() as f64)).sqrt();
        if scale > 0.0 {
            best = Some(best.map_or(cross / scale, |prior| prior.max(cross / scale)));
        }
    }
    best
}

pub(crate) fn native_control(repo: &Path, args: &[String]) -> Result<String, String> {
    // A synthetic four-part volume contour needs no external recording in CI.
    let mut pcm = Vec::new();
    for i in 0..8000 {
        let amp: i16 = [1600, 6200, 3200, 9000][i / 2000];
        let value = if i % 40 < 20 { amp } else { -amp };
        pcm.extend(value.to_le_bytes());
    }
    let mut result = analyze(repo, args, 8000, &pcm, true)?;
    if let Some(core) = flag_path(args, "--core") {
        result.push_str(&gaussian_control(repo, &core)?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(bytes: &[u8]) -> Vec<i16> {
        bytes
            .as_chunks::<9>()
            .0
            .iter()
            .flat_map(|b| {
                b[1..].iter().flat_map(move |&byte| {
                    [byte >> 4, byte & 15].map(|n| {
                        let signed = ((n << 4) as i8) >> 4;
                        ((i32::from(signed) * (1 << (b[0] >> 4))) & !1) as i16
                    })
                })
            })
            .collect()
    }

    #[test]
    fn guard_chooses_nearest_level_across_the_boundary_and_accounts_for_error() {
        for first in [13, 14, 15, 16] {
            for closest in 0..3 {
                let mut source = [-24576; 32];
                source[first..first + 3].fill(i16::MIN);
                source[first + closest] = -30722;
                let (bytes, sse, changes) = encode(&source, false);
                let mut expected = source;
                expected[first + closest] = -28672;
                assert_eq!(decode(&bytes), expected);
                assert_eq!(changes, 1);
                assert_eq!(sse, (2050u64).pow(2));
            }
        }
    }
    #[test]
    fn loop_guard_checks_both_wrapping_windows_and_padding() {
        for run in [[30, 31, 0], [31, 0, 1]] {
            let mut source = [-24576; 32];
            for i in run {
                source[i] = i16::MIN;
            }
            assert_eq!(encode(&source, false).2, 0);
            let (bytes, _, changes) = encode(&source, true);
            assert_eq!(changes, 1);
            let pcm = decode(&bytes);
            let wrap: Vec<_> = pcm.iter().cycle().take(34).copied().collect();
            assert!(wrap.windows(3).all(|w| w != [i16::MIN; 3]));
        }
        let mut pcm = [-24576; 17];
        pcm[15..].fill(i16::MIN);
        pcm[0] = i16::MIN;
        let (bytes, _, changes) = encode(&pcm, true);
        assert_eq!(changes, 0);
        assert_eq!(&decode(&bytes)[17..], &[0; 15]);
    }
    #[test]
    fn unaffected_ranges_are_bit_identical_and_long_runs_decode_safely() {
        for amplitude in [1, 8192, 16384, 28672] {
            let pcm = [-amplitude; 32];
            let (bytes, _, changes) = encode(&pcm, true);
            assert_eq!(changes, 0);
            assert_eq!(bytes, block(&pcm[..16]).0.repeat(2));
        }
        for n in [3, 15, 16, 17, 32, 33, 64] {
            let pcm = vec![i16::MIN; n];
            let (bytes, sse, _) = encode(&pcm, true);
            let decoded = decode(&bytes);
            let wrap: Vec<_> = decoded
                .iter()
                .cycle()
                .take(decoded.len() + 2)
                .copied()
                .collect();
            assert!(wrap.windows(3).all(|w| w != [i16::MIN; 3]));
            let expected = decoded[..n]
                .iter()
                .map(|&v| (i64::from(v) - i64::from(i16::MIN)).pow(2) as u64)
                .sum::<u64>();
            assert_eq!(sse, expected);
        }
    }
    #[test]
    fn packed_nibbles_decode_to_the_measured_error() {
        let samples = [-32768, 32767, -9, 0, 35, 222, -3023, 16488, -1];
        let (bytes, error) = block(&samples);
        let mut measured = 0;
        for (i, sample) in samples.into_iter().enumerate() {
            let byte = bytes[1 + i / 2];
            let signed = (if i % 2 == 0 { byte } else { byte << 4 }) as i8 >> 4;
            let recovered = ((i32::from(signed) * (1 << (bytes[0] >> 4))) & !1) as i16;
            measured += (i64::from(recovered) - i64::from(sample)).pow(2) as u64;
        }
        assert_eq!(error, measured);
        assert_eq!(block(&[0; 16]), ([0; 9], 0));
    }
}

pub(crate) fn encode_brr(samples: &[i16], looped: bool) -> (Vec<u8>, u64, usize) {
    encode(samples, looped)
}

#[path = "voice_units.rs"]
mod units;
pub(crate) use units::portrait::{MARKER as PORTRAIT_MARKER, art_for as portrait_art_for};
pub(crate) use units::text::{build_text, pronounce};
pub(crate) use units::timing;
pub(crate) use units::{build, compose};
