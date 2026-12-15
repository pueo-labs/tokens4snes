//! Three 8 kHz voiced units share a 125 Hz source period. The SPC700 keys
//! the same BRR directory entries in either order from its own timer.
use super::{Path, emu, encode, flag_path, rombuild, sfc, sound};

#[path = "voice_portrait.rs"]
pub(super) mod portrait;
#[path = "voice_text.rs"]
pub(super) mod text;
#[path = "voice_timing.rs"]
pub(crate) mod timing;

const START: usize = 0x0200;
const DIRECTORY: usize = 0x0300 - START;
const LISTS: usize = DIRECTORY + 3 * 4;
const ORDERS: [u8; 10] = [0, 1, 0, 2, 0xff, 0, 2, 0, 1, 0xff];
const MARKER: &[u8] = b"TOKENS4SNES-AUDIO\0";

// One quadrant of a sine at 64 phases, scaled to 256. Integer synthesis
// gives every host the same waveforms and bank checksum.
const QUARTER: [i32; 17] = [
    0, 25, 50, 74, 98, 121, 142, 162, 181, 198, 213, 226, 237, 245, 251, 255, 256,
];

fn sine(phase: usize) -> i32 {
    let i = phase % 16;
    match (phase / 16) % 4 {
        0 => QUARTER[i],
        1 => QUARTER[16 - i],
        2 => -QUARTER[i],
        _ => -QUARTER[16 - i],
    }
}

fn bank() -> Result<Vec<u8>, String> {
    let mut data = sound::assemble(include_str!("../../../src/audio/voice_units.spcasm"))?;
    if data.len() > DIRECTORY {
        return Err("voice program overlaps the sample directory".into());
    }
    data.resize(LISTS, 0);
    data.extend(ORDERS);

    // Harmonic number and amplitude. M has a strong fundamental, AH a
    // strong sixth harmonic, and OO a strong third harmonic.
    let units: [&[(usize, i32)]; 3] = [
        &[(1, 35), (2, 12), (3, 2)],
        &[(1, 8), (5, 7), (6, 38), (9, 18), (10, 6)],
        &[(1, 12), (2, 8), (3, 38), (7, 16), (8, 6)],
    ];
    for (id, harmonics) in units.into_iter().enumerate() {
        let address = ((START + data.len()) as u16).to_le_bytes();
        let entry = DIRECTORY + id * 4;
        data[entry..entry + 4].copy_from_slice(&[address[0], address[1], address[0], address[1]]);
        let pcm: [i16; 64] = std::array::from_fn(|i| {
            harmonics
                .iter()
                .map(|(h, amp)| sine(i * h) * amp)
                .sum::<i32>() as i16
        });
        let (mut encoded, _, _) = encode(&pcm, true);
        encoded[27] |= 3; // END and LOOP back to the same full period.
        data.extend(encoded);
    }
    data.resize(data.len().next_multiple_of(16), 0);
    Ok(data)
}

fn buttons(frame: u32) -> u16 {
    match frame {
        60..=63 | 220..=223 => 1 << 8,
        140..=143 => 1 << 9,
        237..=240 => 1,
        _ => 0,
    }
}

// Check the dominant band of each unit in each channel. Absolute mixer
// gain varies between cores, so compare against the other two units' bands.
fn unit(audio: &emu::AudioTrace, from: usize, to: usize, expected: usize) -> Result<(), String> {
    let pcm = &audio.samples[audio.ends[from - 1]..audio.ends[to - 1]];
    for ch in 0..2 {
        let mut peaks = [0.0; 3];
        for (peak, hz) in peaks.iter_mut().zip([125., 750., 375.]) {
            let step = std::f64::consts::TAU * hz / audio.sample_rate;
            let (mut x, mut y) = (0., 0.);
            for (i, pair) in pcm.iter().enumerate() {
                let (sin, cos) = (i as f64 * step).sin_cos();
                x += f64::from(pair[ch]) * cos;
                y += f64::from(pair[ch]) * sin;
            }
            *peak = x.hypot(y) / pcm.len() as f64;
        }
        let best_other = peaks
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != expected)
            .map(|(_, &p)| p)
            .fold(0.0, f64::max);
        if !peaks[expected].is_finite()
            || peaks[expected] < 100.
            || peaks[expected] < 2. * best_other
        {
            return Err(format!(
                "voice frames {from}..{to} channel {ch}: expected unit {expected}, band amplitudes {peaks:?}"
            ));
        }
    }
    Ok(())
}

// Compare the first whole video frame showing the target pose with
// the first mixed PCM frame crossing the same silence floor as verify_windows.
fn transition(audio: &emu::AudioTrace, from: u32, to: u32, pose: u8) -> Result<(u32, u32), String> {
    let display = audio
        .views
        .iter()
        .find(|(frame, view)| (from..=to).contains(frame) && portrait::verify(view, pose).is_ok())
        .map(|(frame, _)| *frame)
        .ok_or("missing visible speech transition")?;
    let audible = (from..=to)
        .find(|&frame| {
            let start = audio.ends[frame as usize - 2];
            let end = audio.ends[frame as usize - 1];
            let pcm = &audio.samples[start..end];
            !pcm.is_empty()
                && (0..2).all(|ch| {
                    let active = pcm.iter().any(|pair| pair[ch].unsigned_abs() > 32);
                    active == (pose != 3)
                })
        })
        .ok_or("missing audible speech transition")?;
    if display.abs_diff(audible) > 2 {
        return Err(format!(
            "speech transition exceeded two frames: video {display}, PCM {audible}"
        ));
    }
    Ok((display, audible))
}

// Both diagnostic payloads live entirely in the program area of bank zero.
fn fill_slot(rom: &mut [u8], marker: &[u8], data: &[u8]) -> Result<(), String> {
    let program = rom
        .get_mut(..sfc::LOROM_HEADER)
        .ok_or("truncated voice cartridge")?;
    let mut hits = program
        .windows(marker.len())
        .enumerate()
        .filter(|(_, w)| *w == marker);
    let (offset, _) = hits.next().ok_or("missing voice cartridge slot")?;
    if hits.next().is_some() {
        return Err("duplicate voice cartridge slot".into());
    }
    let slot = program
        .get_mut(offset + marker.len()..)
        .and_then(|rest| rest.get_mut(..data.len()))
        .ok_or("voice cartridge slot crosses the header")?;
    slot.copy_from_slice(data);
    Ok(())
}

fn image(repo: &Path, data: &[u8]) -> Result<Vec<u8>, String> {
    let define = format!("APU_IMAGE_BYTES={}", data.len());
    let (art, tile_bytes) = portrait::art();
    let tiles = format!("PORTRAIT_BYTES={tile_bytes}");
    let mut rom = rombuild::diagnostic(
        repo,
        "bench_sound.s",
        &[&define, &tiles, "VOICE_PORTRAIT=1"],
        MARKER,
    )?;
    fill_slot(&mut rom, portrait::MARKER, &art)?;
    fill_slot(&mut rom, MARKER, data)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/signal-voice.sfc"));
    if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
        return Err("expected .sfc output".into());
    }
    let rom = image(repo, &bank()?)?;
    if !args.iter().any(|s| s == "--dry-run") {
        rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    }
    Ok(format!(
        "{}: speaking portrait, {} bytes, SHA-256 {}",
        out.display(),
        rom.len(),
        sfc::sha256_hex(&rom)
    ))
}

pub(crate) fn compose(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("voice-compose needs --core")?;
    let data = bank()?;
    let rom = image(repo, &data)?;
    let poses = [
        (49, 3),
        (66, 0),
        (78, 1),
        (93, 0),
        (105, 2),
        (124, 3),
        (146, 0),
        (158, 2),
        (173, 0),
        (185, 1),
        (204, 3),
        (235, 1),
        (245, 3),
    ];
    let mut frames = poses.map(|(frame, _)| frame).to_vec();
    frames.extend(60..=65);
    frames.extend(237..=244);
    frames.sort_unstable();
    let (run, audio) = emu::drive_audio_views(&core, &rom, 300, buttons, &frames)?;
    if !audio.views.iter().map(|(actual, _)| actual).eq(&frames) {
        return Err("incomplete portrait trace".into());
    }
    let mut screenshot = None;
    for &(frame, pose) in &poses {
        let view = &audio.views[frames.binary_search(&frame).expect("requested video frame")].1;
        let view = portrait::verify(view, pose).map_err(|e| format!("frame {frame}: {e}"))?;
        if frame == 78 {
            screenshot = Some(view);
        }
    }
    let (on_screen, on_audio) = transition(&audio, 60, 65, 0)?;
    let (off_screen, off_audio) = transition(&audio, 237, 244, 3)?;
    let epoch = (data.len() as u8).wrapping_add(1).wrapping_add(4);
    if run.wram.get(0x14..0x18) != Some(&[0xa5, epoch, epoch, 0]) {
        return Err("voice driver did not acknowledge both orders, replay and mute".into());
    }
    for (start, first, second) in [(60, 1, 2), (140, 2, 1)] {
        unit(&audio, start + 4, start + 8, 0)?;
        unit(&audio, start + 14, start + 23, first)?;
        unit(&audio, start + 31, start + 35, 0)?;
        unit(&audio, start + 40, start + 49, second)?;
    }
    unit(&audio, 233, 237, 1)?;
    sound::verify_windows(
        &audio,
        &[(40, 56, 0), (119, 135, 0), (199, 215, 0), (242, 295, 0)],
    )?;
    if let (Some(view), Some(path)) = (screenshot, flag_path(args, "--screenshot")) {
        crate::scene_tiles::publish_capture(&view, &path)?;
    }
    if let Some(path) = flag_path(args, "--capture") {
        sound::publish_wav(&audio, &path)?;
    }
    if let Some(path) = flag_path(args, "--out") {
        rombuild::publish_file(&path, &rom, false)?;
    }
    Ok(format!(
        "Three shared BRR units (108 bytes), {} bytes uploaded. Both stereo orders M-AH M-OO and M-OO M-AH, automatic key-off, interrupted replay and 13 portrait checkpoints passed. Visible/PCM onset frames {on_screen}/{on_audio}, interrupted close/silence frames {off_screen}/{off_audio}. ROM {}",
        data.len(),
        sfc::sha256_hex(&rom)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_slots_cannot_cross_header_or_choose_duplicate_markers() {
        let mut rom = vec![0; 32768];
        rom[sfc::LOROM_HEADER - 3..sfc::LOROM_HEADER - 1].copy_from_slice(b"XY");
        assert!(fill_slot(&mut rom, b"XY", &[1, 2]).is_err());
        assert_eq!(rom[sfc::LOROM_HEADER - 1], 0);
        assert!(fill_slot(&mut rom, b"XY", &[1]).is_ok());
        rom[..2].copy_from_slice(b"XY");
        assert!(fill_slot(&mut rom, b"XY", &[2]).is_err());
        assert!(fill_slot(&mut rom[..64], b"XY", &[3]).is_err());
    }

    #[test]
    fn bank_directory_addresses_cover_three_complete_brr_loops() {
        let data = bank().unwrap();
        assert_eq!(START + DIRECTORY, 0x0300);
        assert_eq!(START + LISTS, 0x030c);
        assert_eq!(&data[LISTS..LISTS + ORDERS.len()], &ORDERS);
        for (unit, entry) in data[DIRECTORY..LISTS].as_chunks::<4>().0.iter().enumerate() {
            let start = usize::from(u16::from_le_bytes([entry[0], entry[1]])) - START;
            assert_eq!(start, LISTS + ORDERS.len() + unit * 36);
            assert_eq!(entry[..2], entry[2..]);
            let flags: Vec<_> = data[start..start + 36]
                .as_chunks::<9>()
                .0
                .iter()
                .map(|b| b[0] & 3)
                .collect();
            assert_eq!(flags, [0, 0, 0, 3]);
        }
    }

    #[test]
    fn unit_check_rejects_the_wrong_vowel_and_a_muted_channel() {
        let mut audio = emu::AudioTrace {
            sample_rate: 8000.,
            samples: (0..640).map(|i| [((sine(i * 6) * 30) as i16); 2]).collect(),
            ends: vec![0, 640],
            ..Default::default()
        };
        assert!(unit(&audio, 1, 2, 1).is_ok());
        assert!(unit(&audio, 1, 2, 2).is_err());
        for frame in &mut audio.samples {
            frame[1] = 0;
        }
        assert!(unit(&audio, 1, 2, 1).is_err());
    }
}
