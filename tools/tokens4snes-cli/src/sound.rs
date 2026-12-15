//! Original SPC700 source and BRR packer. The assembler accepts just the
//! documented native forms used by the audio driver, with no imported code.
use std::path::Path;
/// Assemble a native SPC700 program with the project's own assembler.
pub(crate) fn assemble(text: &str) -> Result<Vec<u8>, String> {
    crate::spc700::assemble_at(text).map(|(_, code)| code)
}

pub(crate) fn install_stage(repo: &Path, rom: &mut [u8]) -> Result<(), String> {
    let raw = crate::sfc::read_capped(&repo.join("src/audio/stage.spcasm"), 16384)?;
    let driver = assemble(std::str::from_utf8(&raw).map_err(|e| e.to_string())?)?;
    if driver.len() > 256 {
        return Err(format!(
            "stage driver is {} bytes and overlaps the directory at $0300",
            driver.len()
        ));
    }
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing sound image")?
        + MARKER.len();
    let apu = rom.get_mut(at..at + 281).ok_or("truncated sound image")?;
    apu[..256].fill(0);
    apu[..driver.len()].copy_from_slice(&driver);
    apu[256..260].copy_from_slice(&[0x10, 0x03, 0x10, 0x03]);
    // Crisp, gentle bell-like looping waveform (16 signed 4-bit samples).
    apu[272..281].copy_from_slice(&[0xa3, 0x02, 0x57, 0x64, 0x31, 0x0f, 0xda, 0x9b, 0xce]);
    Ok(())
}

const MARKER: &[u8] = b"TOKENS4SNES-AUDIO\0";
pub(crate) fn install(repo: &Path, rom: &mut [u8]) -> Result<(), String> {
    let raw = crate::sfc::read_capped(&repo.join("src/audio/station.spcasm"), 16384)?;
    let driver = assemble(std::str::from_utf8(&raw).map_err(|e| e.to_string())?)?;
    if driver.len() > 256 {
        return Err(format!("station driver is {} bytes and overlaps the directory at $0300", driver.len()));
    }
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing sound image")?
        + MARKER.len();
    let apu = rom.get_mut(at..at + 281).ok_or("truncated sound image")?;
    apu[..driver.len()].copy_from_slice(&driver);
    apu[256..260].copy_from_slice(&[0x10, 0x03, 0x10, 0x03]);
    // Sixteen signed four-bit amplitudes, one original looping waveform.
    apu[272..281].copy_from_slice(&[0xb3, 0x03, 0x56, 0x76, 0x53, 0x0d, 0xba, 0x9a, 0xbd]);
    // Only the station diagnostic has a legend. Its 2bpp capitals take one
    // plane-0 byte per pixel row. Other cartridges share this sound image.
    let Some(at) = rom
        .windows(FONT_MARKER.len())
        .position(|w| w == FONT_MARKER)
        .map(|at| at + FONT_MARKER.len())
    else {
        return Ok(());
    };
    let font = rom.get_mut(at..at + 27 * 8).ok_or("truncated station font")?;
    for (glyph, rows) in crate::scene_tiles::lettering()
        .iter()
        .zip(font.as_chunks_mut::<8>().0)
    {
        for (y, row) in rows.iter_mut().enumerate() {
            *row = glyph[2 * y];
        }
    }
    Ok(())
}
const FONT_MARKER: &[u8] = b"STATION-FONT\0";

pub(crate) fn image(repo: &Path) -> Result<Vec<u8>, String> {
    let mut rom = crate::rombuild::diagnostic(repo, "bench_sound.s", &[], MARKER)?;
    if !rom.windows(FONT_MARKER.len()).any(|w| w == FONT_MARKER) {
        return Err("missing station font slot".into());
    }
    install(repo, &mut rom)?;
    crate::sfc::fix_lorom_checksum(&mut rom)?;
    crate::sfc::preflight(&rom)?;
    Ok(rom)
}

fn cue_buttons(frame: u32) -> u16 {
    match frame {
        30..=34 => 1 << 8,
        80..=84 => 1 << 9,
        130..=134 => 1,
        _ => 0,
    }
}
pub(crate) fn check(repo: &Path, core: &Path) -> Result<String, String> {
    check_capture(repo, core, None)
}

pub(crate) fn check_capture(
    repo: &Path,
    core: &Path,
    capture: Option<&Path>,
) -> Result<String, String> {
    let rom = image(repo)?;
    let (run, audio) =
        crate::emu::drive_audio_views(core, &rom, 180, cue_buttons, &[20, 70, 120, 175])?;
    // The legend stays put while the gold status row follows each press.
    let mut shown = Vec::new();
    for ((field, frame), state) in audio.views.iter().zip(["OFF", "LOW", "HIGH", "OFF"]) {
        let view = crate::emu::crop_black(frame);
        for (row, text) in [
            (4, "STATION SOUND CHECK".to_string()),
            (8, "A   LOW TONE".to_string()),
            (10, "X   HIGH TONE".to_string()),
            (12, "B   MUTE".to_string()),
            (16, format!("TONE   {state}")),
        ] {
            crate::scene_tiles::verify_caption(&view, row, &text)
                .map_err(|e| format!("station screen at field {field}: {e}"))?;
        }
        let ink = |row: usize| {
            view.rgb[row * 8 * 256..(row * 8 + 8) * 256]
                .iter()
                .copied()
                .find(|px| px[0] > 160)
        };
        if ink(16).is_none() || ink(16) == ink(4) || view.rgb[0] == [0, 0, 0] {
            return Err(format!(
                "station screen at field {field} lacks its field, ink and gold status colors"
            ));
        }
        shown.push(state);
    }
    if run.wram.get(0x14..0x18) != Some(&[0xa5, 29, 29, 0]) {
        return Err(format!(
            "audio boot/event acknowledgement differs: {:?}",
            run.wram.get(0x14..0x18)
        ));
    }
    let stats = verify_windows(
        &audio,
        &[(10, 25, 0), (45, 75, 500), (95, 125, 750), (150, 175, 0)],
    )?;
    if let Some(path) = capture {
        publish_wav(&audio, path)?;
    }
    Ok(format!(
        "Station cue {}: 281 ARAM bytes, three acknowledged pad events, tone rows {} at fields 20, 70, 120 and 175, stereo peak/positive crossings by frame interval: {}",
        crate::sfc::sha256_hex(&rom),
        shown.join("/"),
        stats
    ))
}

pub(crate) fn publish_wav(audio: &crate::emu::AudioTrace, path: &Path) -> Result<(), String> {
    if path.extension().and_then(|s| s.to_str()) != Some("wav") {
        return Err("sound capture requires a .wav destination".into());
    }
    let data_len = u32::try_from(audio.samples.len() * 4).map_err(|_| "PCM exceeds WAV size")?;
    let rate = audio.sample_rate.round() as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + data_len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 4).to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data_len.to_le_bytes());
    for pair in &audio.samples {
        for sample in pair {
            wav.extend(sample.to_le_bytes());
        }
    }
    crate::rombuild::publish_file(path, &wav, false)
}

pub(crate) fn verify_windows(
    audio: &crate::emu::AudioTrace,
    windows: &[(usize, usize, i32)],
) -> Result<String, String> {
    let mut stats = Vec::new();
    for (from, to, frequency) in windows.iter().copied() {
        let pcm = audio
            .samples
            .get(audio.ends[from - 1]..audio.ends[to - 1])
            .filter(|s| !s.is_empty())
            .ok_or("missing emulator PCM")?;
        let mut channel_stats = Vec::new();
        for channel in 0..2 {
            let peak = pcm.iter().map(|p| p[channel].unsigned_abs()).max().unwrap();
            let crosses = pcm
                .windows(2)
                .filter(|p| p[0][channel] <= 0 && p[1][channel] > 0)
                .count();
            let hz = crosses as f64 * audio.sample_rate / pcm.len() as f64;
            if (frequency == 0 && peak > 32)
                || (frequency > 0 && (peak < 512 || (hz - f64::from(frequency)).abs() > 30.0))
            {
                return Err(format!(
                    "frames {from}..{to} channel {channel}: peak {peak}, crossings {crosses}, about {hz:.1} Hz, expected {frequency}"
                ));
            }
            channel_stats.push(format!("{peak}/{crosses}"));
        }
        stats.push(format!("{from}..{to} {}", channel_stats.join(",")));
    }
    Ok(stats.join(" / "))
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let out =
        crate::flag_path(args, "--out").unwrap_or_else(|| repo.join("build/station-sound.sfc"));
    if out.extension().and_then(|ext| ext.to_str()) != Some("sfc") {
        return Err("expected .sfc output".into());
    }
    let rom = image(repo)?;
    if !args.iter().any(|s| s == "--dry-run") {
        crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    }
    Ok(format!(
        "{}: station sound {}",
        out.display(),
        crate::sfc::sha256_hex(&rom)
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_branches_and_immediate_byte_order() {
        assert_eq!(
            assemble("again:\nmov $f2,#$5d\nbra again").unwrap(),
            [0x8f, 0x5d, 0xf2, 0x2f, 0xfb]
        );
        for src in [
            "bra missing",
            ".incbin \"driver.bin\"",
            "lda #$00",
            "mov $f3,#$100",
            "foo:\nfoo:\nclrp",
        ] {
            assert!(assemble(src).is_err());
        }
    }

    /// DSP register writes in program order, read as the subset this
    /// assembler emits: `MOV $F2,#reg` then `MOV $F3,#value` or `MOV $F3,A`,
    /// and `MOVW $F2,YA` after `MOV A,#` and `MOV Y,#`.
    fn dsp_writes(code: &[u8]) -> Vec<(u8, u8)> {
        let (mut i, mut a, mut y, mut reg) = (0, None, None, None);
        let mut writes = Vec::new();
        while i < code.len() {
            let op = code[i];
            let len = match op {
                0x6f | 0x20 | 0x80 => 1,
                0x3f | 0xf5 | 0x8f => 3,
                _ => 2,
            };
            match (op, code.get(i + 1..i + len)) {
                (0xe8, Some(&[v])) => a = Some(v),
                (0x8d, Some(&[v])) => y = Some(v),
                (0x8f, Some(&[r, 0xf2])) => reg = Some(r),
                (0x8f, Some(&[v, 0xf3])) => writes.push((reg.unwrap(), v)),
                (0xc4, Some(&[0xf3])) => writes.push((reg.unwrap(), a.unwrap_or(0xee))),
                (0xda, Some(&[0xf2])) => {
                    reg = a;
                    writes.push((a.unwrap(), y.unwrap()));
                }
                (0xe4 | 0xf5, _) => a = None,
                _ => {}
            }
            i += len;
        }
        writes
    }

    /// FLG keeps echo writes off first. EVOL left and right and EDL are zero
    /// before any voice is keyed on.
    fn echo_is_quiet_before_key_on(name: &str, code: &[u8]) {
        let writes = dsp_writes(code);
        // Reset leaves FLG muted with echo writes off. The first FLG write
        // must keep echo writes off, and the echo return must already be
        // silent when it unmutes, or one sample of the power-on ring plays.
        let flg = writes.iter().position(|&(r, _)| r == 0x6c).unwrap_or(writes.len());
        assert_eq!(writes.get(flg), Some(&(0x6c, 0x20)), "{name}: first FLG write");
        for reg in [0x2c, 0x3c, 0x7d] {
            let at = writes.iter().position(|&(r, _)| r == reg);
            assert!(at.is_some_and(|at| at < flg), "{name}: DSP ${reg:02x} is not written before FLG unmutes");
            assert_eq!(writes[at.unwrap()].1, 0, "{name}: DSP ${reg:02x}");
        }
    }

    #[test]
    fn every_driver_silences_power_on_echo_before_keying() {
        for (name, src) in [
            ("station", include_str!("../../../src/audio/station.spcasm")),
            ("stage", include_str!("../../../src/audio/stage.spcasm")),
            ("club", include_str!("../../../src/audio/club.spcasm")),
            ("measure", include_str!("../../../src/audio/measure.spcasm")),
            ("voice_init", include_str!("../../../src/audio/voice_init.spcasm")),
            ("voice_units", include_str!("../../../src/audio/voice_units.spcasm")),
        ] {
            echo_is_quiet_before_key_on(name, &assemble(src).unwrap());
        }
        for echo in [false, true] {
            let bank = crate::pulse::bank(echo).unwrap();
            echo_is_quiet_before_key_on("pulse setup", &bank[0x100..0x200]);
        }
    }
}
