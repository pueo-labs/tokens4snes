//! Night Bus, an eight-voice electronic set for the stock sound CPU.
use crate::{emu, flag_path, pulse, rombuild, scene_tiles, sfc, sound};
use std::path::Path;
#[path = "night_bus_art.rs"]
mod art;
#[path = "night_bus_score.rs"]
mod music;
const MARK: &[u8] = b"NIGHT-BUS-ART\0";
pub(crate) fn image(repo: &Path) -> Result<Vec<u8>, String> {
    let bank = music::bank()?;
    let (art, n) = art::build();
    let defines = [
        format!("APU_IMAGE_BYTES={}", bank.len()),
        format!("TILE_BYTES={n}"),
    ];
    let mut rom = rombuild::diagnostic(
        repo,
        "examples/night_bus/deck.s",
        &[&defines[0], &defines[1]],
        MARK,
    )?;
    pulse::put(&mut rom, b"TOKENS4SNES-AUDIO\0", &bank)?;
    pulse::put(&mut rom, MARK, &art)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}
pub(crate) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    let rom = image(repo)?;
    let hash = sfc::sha256_hex(&rom);
    if !check {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/night-bus.sfc"));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|a| a == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|a| a == "--force"))?;
        }
        return Ok(format!("Night Bus, 32 KiB, {hash}"));
    }
    let core = flag_path(args, "--core").ok_or("night-bus-check needs --core")?;
    let out = flag_path(args, "--out-dir");
    check_controls(&core, &rom)?;
    check_override(&core, &rom)?;
    for (song, (name, pad)) in [("salt-air", 256), ("slipstream", 1), ("blue-hour", 2)]
        .into_iter()
        .enumerate()
    {
        let duration = u32::from(music::DIVISORS[song]) * 256 * 60 / 1000;
        let buttons = |f| if (100..103).contains(&f) { pad } else { 0 };
        let (run, mut audio) = emu::drive_audio_song(&core, &rom, duration + 130, buttons, &[312])?;
        if run.wram[0x3c..0x3e] != [0, 1] || run.wram[0x36] > 12 {
            return Err(format!("{name} missed loop {:?}", &run.wram[0x30..0x40]));
        }
        let lanes = music::score(song);
        for (i, row) in run.wram[0x1000..0x1200]
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
        {
            let mask = lanes
                .iter()
                .enumerate()
                .fold(0, |m, (v, lane)| m | (u8::from(lane[i] != 0) << v));
            if *row != [i as u8, mask] {
                return Err(format!("{name} step {i} expected {mask} got {row:?}"));
            }
        }
        let peak = audio
            .samples
            .iter()
            .flatten()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap_or(0);
        if !(4000..31000).contains(&peak) {
            return Err(format!("{name} peak {peak}"));
        }
        let frame = |at| u16::from_le_bytes([run.wram[at], run.wram[at + 1]]) as usize;
        let span = frame(0x1400) - frame(0x1200);
        if span.abs_diff(duration as usize) > 6 {
            return Err(format!("{name} loop span {span}"));
        }
        check_cues(&core, &rom, song, pad, &run, &audio, out.as_deref())?;
        check_fill(&core, &rom, song, pad, &run, &audio, out.as_deref())?;
        if let Some(dir) = &out {
            if song == 0 {
                scene_tiles::publish_capture(
                    &emu::crop_black(&audio.views[0].1),
                    &dir.join("night-bus.png"),
                )?;
            }
            audio.samples.truncate(audio.ends[96 + span]);
            audio.samples.drain(..audio.ends[96]);
            sound::publish_wav(&audio, &dir.join(format!("{name}.wav")))?;
        }
    }
    Ok(format!("Night Bus {hash} three complete loops"))
}

// Compare the same four bars with and without a performed break.
fn check_cues(
    core: &Path,
    rom: &[u8],
    song: usize,
    pad: u16,
    plain: &emu::EmuRun,
    baseline: &emu::AudioTrace,
    out: Option<&Path>,
) -> Result<(), String> {
    const UP: u16 = 1 << 4;
    const DOWN: u16 = 1 << 5;
    let bar = u32::from(music::DIVISORS[song]) * 16 * 60 / 1000;
    let start = |i| 100 + i * bar;
    let buttons = |f| match f {
        100..=102 => pad,
        // Replace a build with a cut and hold through the downbeat.
        114..=116 => DOWN,
        130.. if f < start(1) + 10 => UP,
        _ if (start(1) + 24..start(2) + 12).contains(&f) => DOWN,
        // Two fresh taps cancel the following cut.
        _ if [start(2) + 24, start(2) + 40].contains(&f) => UP,
        _ => 0,
    };
    let (take, mut audio) =
        emu::drive_audio_song(core, rom, start(4) + 12, buttons, &[start(1) + 48])?;
    if take.wram[0x3c] < 64 || take.wram[0x40..0x44] != [0; 4] {
        return Err(format!(
            "unresolved cues on record {song}: {:?}",
            &take.wram[0x34..0x44]
        ));
    }
    for i in 0..64 {
        let row = 0x1000 + 2 * i;
        let written = plain.wram[row + 1];
        let expected = match i {
            16..=31 => written & !7,
            32..=47 => {
                (written & !2)
                    | if matches!(i - 32, 0 | 4 | 6 | 8..=14) {
                        2
                    } else {
                        0
                    }
            }
            _ => written,
        };
        let onset = |r: &emu::EmuRun| u16::from_le_bytes([r.wram[row + 512], r.wram[row + 513]]);
        if take.wram[row..row + 2] != [i as u8, expected] || onset(&take).abs_diff(onset(plain)) > 1
        {
            return Err(format!(
                "cue record {song} step {i}: expected {expected}, got {} at {} vs {}",
                take.wram[row + 1],
                onset(&take),
                onset(plain)
            ));
        }
    }
    for i in 0..3 {
        let range = |a: &emu::AudioTrace| {
            a.ends[(start(i) + 12) as usize]..a.ends[(start(i + 1) - 8) as usize]
        };
        if (audio.samples[range(&audio)] == baseline.samples[range(baseline)]) != (i == 0) {
            return Err(format!("unexpected cue audio on record {song} bar {i}"));
        }
    }
    if let Some(dir) = out.filter(|_| song == 0) {
        scene_tiles::publish_capture(
            &emu::crop_black(&audio.views[0].1),
            &dir.join("night-bus-cue.png"),
        )?;
        audio.samples.truncate(audio.ends[start(4) as usize]);
        audio.samples.drain(..audio.ends[96]);
        sound::publish_wav(&audio, &dir.join("salt-air-break.wav"))?;
    }
    Ok(())
}

fn check_fill(
    core: &Path,
    rom: &[u8],
    song: usize,
    pad: u16,
    plain: &emu::EmuRun,
    baseline: &emu::AudioTrace,
    out: Option<&Path>,
) -> Result<(), String> {
    const RIGHT: u16 = 1 << 7;
    const UP: u16 = 1 << 4;
    let bar = u32::from(music::DIVISORS[song]) * 16 * 60 / 1000;
    let buttons = |f| match f {
        100..=102 => pad,
        116 => UP,
        122..=124 => UP | RIGHT, // rolling into a diagonal leaves the cut alone
        130.. if f < 116 + bar => RIGHT,
        _ if f == 130 + bar || f == 146 + bar => RIGHT, // cancel the repeat
        _ => 0,
    };
    let views = [128, 142, 124 + bar, 132 + 2 * bar];
    let (take, mut audio) = emu::drive_audio_song(core, rom, 112 + 3 * bar, buttons, &views)?;
    // Check NEXT after the diagonal, then replacement, LIVE, then release.
    let labels = [
        (21, "DRUM CUT"),
        (21, "DRUM FILL"),
        (20, "FILL    ONE BAR"),
        (20, "FULL MIX"),
    ];
    if audio.views.len() != labels.len() {
        return Err("missing Night Bus fill views".into());
    }
    for ((_, frame), (row, caption)) in audio.views.iter().zip(labels) {
        let image = emu::crop_black(frame);
        let expected = art::strip(caption);
        for y in 0..8 {
            for x in 0..128 {
                let color = art::PALETTE[usize::from(expected[y * 256 + x])];
                let actual = image.rgb[(row * 8 + y) * 256 + 64 + x];
                for (value, channel) in color.into_iter().zip(actual) {
                    if ((value * 255 / 31) as u8).abs_diff(channel) > 8 {
                        return Err(format!("Night Bus {caption} differs at {x},{y}"));
                    }
                }
            }
        }
    }
    // Independent kick, snare and hat lanes, first sixteenth in bit zero.
    let lanes: [u16; 3] = [
        [0x0949, 0x7210, 0x4444],
        [0x4609, 0x10d0, 0x2513],
        [0x0241, 0x3010, 0x0488],
    ][song];
    for i in 0..48 {
        let row = 0x1000 + 2 * i;
        let mut mask = plain.wram[row + 1];
        if (16..32).contains(&i) {
            mask &= !7;
            for (v, lane) in lanes.iter().enumerate() {
                mask |= (((lane >> (i - 16)) & 1) as u8) << v;
            }
        }
        let onset = |r: &emu::EmuRun| u16::from_le_bytes([r.wram[row + 512], r.wram[row + 513]]);
        if take.wram[row..row + 2] != [i as u8, mask] || onset(&take).abs_diff(onset(plain)) > 1 {
            return Err(format!(
                "record {song} fill step {i} expected {mask}, got {}",
                take.wram[row + 1]
            ));
        }
    }
    let middle =
        |a: &emu::AudioTrace| a.ends[(112 + bar) as usize]..a.ends[(92 + 2 * bar) as usize];
    if audio.samples[middle(&audio)] == baseline.samples[middle(baseline)]
        || take.wram[0x40..0x44] != [0; 4]
    {
        return Err(format!("record {song} fill was silent or stayed queued"));
    }
    if let Some(dir) = out.filter(|_| song == 1) {
        audio.samples.truncate(audio.ends[(100 + 3 * bar) as usize]);
        audio.samples.drain(..audio.ends[96]);
        sound::publish_wav(&audio, &dir.join("slipstream-fill.wav"))?;
    }
    Ok(())
}

fn check_override(core: &Path, rom: &[u8]) -> Result<(), String> {
    const L: u16 = 1 << 10;
    const R: u16 = 1 << 11;
    let buttons = |f| match f {
        100 => 256,
        150 => 1 << 4,
        230..=253 => R,
        254..=274 | 286..=298 => L | R,
        275..=285 => L,
        299..=311 => R,
        _ => 0,
    };
    emu::drive_pad_checkpoints(
        core,
        rom,
        buttons,
        &[175, 226, 250, 271, 283, 297, 310, 325],
        0x44,
        |r| {
            let (hint, pending, active, drums) = match r.frames {
                175 => (0, 2, 0, None),
                226 | 325 => (9, 0, 2, Some(0)),
                250 | 310 => (1, 0, 2, Some(2)),
                _ => (3 - u8::from(r.frames == 283), 0, 2, Some(0)),
            };
            if [r.wram[0x3e], r.wram[0x40], r.wram[0x42]] != [hint, pending, active]
                || drums.is_some_and(|mask| r.wram[0x38] & (if mask == 0 { 7 } else { 2 }) != mask)
            {
                return Err(format!(
                    "live override at {}: {:?}",
                    r.frames,
                    &r.wram[0x34..0x44]
                ));
            }
            Ok(())
        },
    )
}

pub(crate) fn check_controls(core: &Path, rom: &[u8]) -> Result<(), String> {
    let chord = emu::drive_pad(core, rom, None, 180, |f| match f {
        100 => 256,
        130 => 1 << 7,
        150 => (1 << 9) | 1,
        _ => 0,
    })?;
    if chord.wram[0x34] != 0 || chord.wram[0x40..0x44] != [0; 4] {
        return Err("stop lost to a simultaneous track change".into());
    }
    let buttons = |f| match f {
        100..=102 => 256,
        140..=202 => 1 << 10,
        203..=264 => 1 << 11,
        291 | 356 => 1 << 5,
        320..=322 => 1,
        361..=363 => 1 << 9,
        _ => 0,
    };
    let (run, audio) = emu::drive_audio_window(core, rom, 0, 410, buttons, &[])?;
    if run.wram[0x34] != 0
        || run.wram[0x40..0x44] != [0; 4]
        || audio.samples[audio.ends[390]..]
            .iter()
            .flatten()
            .any(|v| v.unsigned_abs() > 3)
    {
        return Err("Night Bus failed to stop after changing tracks".into());
    }
    emu::drive_pad_checkpoints(core, rom, buttons, &[200, 262, 315, 353], 0x1402, |r| {
        if r.frames == 353 {
            if r.wram[0x34] != 2 || r.wram[0x36] >= 10 || r.wram[0x40..0x44] != [0; 4] {
                return Err("track switch failed".into());
            }
            return Ok(());
        }
        if r.frames == 315 && r.wram[0x40] != 1 {
            return Err("missing pending build before changing tracks".into());
        }
        let n = usize::from(r.wram[0x3c]);
        if n < 6 {
            return Err("missing live command trace".into());
        }
        let masks = &r.wram[0x1000 + 2 * (n - 6)..0x1000 + 2 * n];
        let drums = masks.iter().skip(1).step_by(2);
        let ok = match r.frames {
            200 => drums.clone().all(|m| m & 7 == 0),
            262 => drums.clone().all(|m| m & 2 != 0),
            _ => drums.clone().any(|m| m & 1 != 0) && drums.clone().any(|m| m & 2 == 0),
        };
        if !ok {
            return Err(format!("live control failed at {}: {masks:?}", r.frames));
        }
        Ok(())
    })
}
