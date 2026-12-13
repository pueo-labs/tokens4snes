//! Night Bus, an eight-voice electronic set for the stock sound CPU.
use crate::{emu, flag_path, pulse, rombuild, scene_tiles, sfc, sound};
use std::path::Path;
#[path = "night_bus_art.rs"]
mod art;
#[path = "night_bus_score.rs"]
mod music;
const MARK: &[u8] = b"NIGHT-BUS-ART\0";
fn image(repo: &Path) -> Result<Vec<u8>, String> {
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

fn check_controls(core: &Path, rom: &[u8]) -> Result<(), String> {
    let buttons = |f| match f {
        100..=102 => 256,
        140..=202 => 1 << 10,
        203..=264 => 1 << 11,
        320..=322 => 1,
        361..=363 => 1 << 9,
        _ => 0,
    };
    let (run, audio) = emu::drive_audio_window(core, rom, 0, 410, buttons, &[])?;
    if run.wram[0x34] != 0
        || audio.samples[audio.ends[390]..]
            .iter()
            .flatten()
            .any(|v| v.unsigned_abs() > 3)
    {
        return Err("Night Bus failed to stop after changing tracks".into());
    }
    emu::drive_pad_checkpoints(core, rom, buttons, &[200, 262, 315, 353], 0x1402, |r| {
        if r.frames == 353 {
            if r.wram[0x34] != 2 || r.wram[0x36] >= 10 {
                return Err("track switch failed".into());
            }
            return Ok(());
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
