//! A complete sixteen-bar set. Audio timing and both return briefs run on the SPC.
use crate::{emu, flag_path, pulse, rombuild, scene_tiles, sfc, sound};
use std::path::Path;
#[path = "afterimage_art.rs"]
mod art;
const MARK: &[u8] = b"AFTERIMAGE-ART\0";

// The River Room starts with an exposed question, then leaves bar seven
// to the keys. Each pattern is a list of sixteenth-note onsets.
fn score(step: usize, held: bool) -> (u8, u16, u16) {
    let bar = step / 16;
    let tick = step % 16;
    let kick = match bar {
        0 | 6 | 7 => false,
        1 => tick == 12,
        8 | 9 if held => false,
        15 => tick == 0,
        4 | 5 | 8..=11 => matches!(tick, 0 | 5 | 8 | 14),
        _ => matches!(tick, 0 | 7 | 10),
    };
    let bass = match bar {
        0 | 6 | 7 => false,
        15 => tick == 0,
        8..=13 => matches!(tick, 0 | 3 | 7 | 11 | 14),
        _ => matches!(tick, 0 | 6 | 11),
    };
    let brush = match bar {
        0 | 6 | 15 => false,
        1 | 7 | 14 => matches!(tick, 8 | 15),
        _ => matches!(tick, 3 | 8 | 10 | 13) || (bar % 4 == 3 && tick == 15),
    };
    // D minor pentatonic. Each note holds its pitch through the rests.
    let keys: &[(usize, u16)] = match bar {
        0 | 2 | 4 => &[(0, 2406), (3, 2859), (7, 3604), (13, 3211)],
        1 | 3 | 5 => &[(2, 2859), (5, 2406), (11, 2143)],
        6 => &[(0, 1802), (10, 2143)],
        7 => &[(3, 2406), (13, 3604), (15, 4286)],
        8 | 10 | 12 => &[(1, 4812), (4, 4286), (9, 3604), (12, 3211)],
        9 | 11 | 13 => &[(2, 2859), (6, 3211), (9, 3604), (15, 2406)],
        14 => &[(0, 2859), (5, 2406), (9, 2143)],
        _ => &[(0, 2406)],
    };
    let (onset, piano) = keys
        .iter()
        .rev()
        .find(|&&(t, _)| t <= tick)
        .copied()
        .unwrap_or((16, 2406));
    let root = [
        1203u16, 1203, 1203, 1072, 954, 901, 901, 901, 1203, 1072, 954, 901, 1203, 1072, 901, 1203,
    ][bar];
    let pitch = if tick >= 11 { root * 3 / 2 } else { root };
    (
        u8::from(kick) | u8::from(bass) << 1 | u8::from(brush) << 2 | u8::from(onset == tick) << 3,
        pitch,
        piano,
    )
}

fn kit() -> Result<Vec<u8>, String> {
    let mut bank = vec![0; 0xa00];
    let mut setup = pulse::four_voice_setup([(96, 96), (86, 64), (72, 45), (52, 96)]);
    // A tine attack hands off to a single period under DSP decay.
    setup.push_str("mov $f2,#$35\nmov $f3,#$bf\nmov $f2,#$36\nmov $f3,#$14\nret\n");
    let program = sound::assemble(&setup)?;
    if program.len() > 256 {
        return Err("River Room setup overlaps the sequencer".into());
    }
    bank[0x100..0x100 + program.len()].copy_from_slice(&program);
    let wave = |phase: usize| {
        let x = (phase % 64) as i32;
        x * (64 - x) * if phase % 128 < 64 { 1 } else { -1 }
    };
    let mut seed = 0x7251u16;
    let mut smooth = 0;
    for (id, blocks) in [64, 104, 42, 172].into_iter().enumerate() {
        let address = (bank.len() + 512) as u16;
        let at = 0x300 + id * 4;
        bank[at..at + 4].copy_from_slice(&address.to_le_bytes().repeat(2));
        let rows = if id == 3 { blocks } else { blocks - 1 };
        let length = rows * 16;
        for b in 0..rows {
            let pcm: [i16; 16] = std::array::from_fn(|j| {
                let i = b * 16 + j;
                let n = length as i32;
                let t = i as i32;
                let tap = |v: i32| v * (n - t) / n;
                let v = match id {
                    // Falling felt beater, rounded bass, two brush sweeps,
                    // and a bright tine whose overtone dies before the body.
                    0 => tap(tap(22 * wave(i + 4 * i.min(96) - i.min(96).pow(2) / 48))),
                    1 => tap(15 * wave(i) + tap(5 * wave(2 * i) + 2 * wave(3 * i))),
                    2 => {
                        seed = (seed >> 1) ^ (0xb400 & 0u16.wrapping_sub(seed & 1));
                        smooth = (smooth + i32::from(seed as i16)) / 2;
                        let env = 320 - (t % 320 - 160).abs() * 2;
                        smooth * env / 320
                    }
                    _ => 13 * wave(2 * i) + tap(tap(7 * wave(6 * i + i / 12))),
                };
                (v * t.min(12) / 12) as i16
            });
            bank.extend(crate::voice::block(&pcm).0);
        }
        if id == 3 {
            let end = bank.len();
            bank[end - 9] |= 3;
            let tail = (512 + end - 4 * 9) as u16;
            bank[at + 2..at + 4].copy_from_slice(&tail.to_le_bytes());
        } else {
            bank.extend([1, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
    }
    if bank.len() > 6000 {
        return Err("River Room kit exceeds upload".into());
    }
    bank.resize(6000, 0);
    Ok(bank)
}
fn image(repo: &Path) -> Result<Vec<u8>, String> {
    let mut bank = kit()?;
    for (at, src) in [
        (
            0,
            include_str!("../../../src/audio/afterimage_clock.spcasm"),
        ),
        (
            0x200,
            include_str!("../../../src/audio/afterimage_step.spcasm"),
        ),
    ] {
        let code = sound::assemble(src)?;
        if code.len() > 256 {
            return Err("River Room driver exceeds page".into());
        }
        bank[at..at + code.len()].copy_from_slice(&code);
    }
    for step in 0..256 {
        let (mask, bass, piano) = score(step, false);
        for (page, value) in [
            mask,
            score(step, true).0,
            bass as u8,
            (bass >> 8) as u8,
            piano as u8,
            (piano >> 8) as u8,
        ]
        .into_iter()
        .enumerate()
        {
            bank[0x400 + 256 * page + step] = value;
        }
    }
    let (art, n) = art::build();
    let defines = [
        format!("APU_IMAGE_BYTES={}", bank.len()),
        format!("TILE_BYTES={n}"),
    ];
    let mut rom = rombuild::diagnostic(
        repo,
        "examples/afterimage_sessions/session.s",
        &[&defines[0], &defines[1]],
        MARK,
    )?;
    pulse::put(&mut rom, b"TOKENS4SNES-AUDIO\0", &bank)?;
    pulse::put(&mut rom, MARK, &art)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}
/// Compare a native 128 by 8 caption strip with the original lettering.
fn caption_at(view: &emu::RgbImage, row: usize, col: usize, caption: &str) -> bool {
    let line = art::strip(caption);
    (0..8).all(|y| {
        (0..128).all(|x| {
            let pixel = view.rgb[(8 * row + y) * 256 + 8 * col + x];
            let color = art::PALETTE[usize::from(line[y * 256 + x])];
            pixel
                .iter()
                .zip(color)
                .all(|(&v, c)| v.abs_diff((c * 255 / 31) as u8) <= 6)
        })
    })
}

fn check_transport(core: &Path, rom: &[u8]) -> Result<(), String> {
    let buttons = |f| match f {
        65..=67 => 1 << 8,
        170..=172 => 1 << 9,
        190..=192 => 1,
        290..=292 => 1 << 3,
        _ => 0,
    };
    let chapters = [1, 1, 2, 2, 2, 2, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5];
    emu::drive_pad_checkpoints(core, rom, buttons, &[61, 158, 185, 279, 300], 0x40, |run| {
        let brief = run.wram[0x34];
        let step = run.wram[0x36];
        let mask = run.wram[0x38];
        let ok = match run.frames {
            61 | 185 => brief == 0 && mask == 0xfe,
            158 => brief == 1 && step >= 8 && mask < 16,
            279 => brief == 2 && step >= 8 && mask < 16,
            300 => brief == 2 && step <= 2 && mask < 16,
            _ => false,
        };
        if !ok {
            return Err(format!(
                "transport field {}: brief {brief}, step {step}, mask {mask}",
                run.frames
            ));
        }
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing transport screen")?);
        if view.width != 256 || view.height < 168 {
            return Err("bad listening view dimensions".into());
        }
        // The chapter strip follows the reported step, and the take strip
        // names the brief: EARLY RETURN for A, LATE RETURN for B.
        let chapter = if mask == 0xfe {
            0
        } else {
            chapters[usize::from(step >> 4)]
        };
        if !caption_at(&view, 20, 8, art::CAPTIONS[chapter])
            || !caption_at(&view, 15, 14, art::TAKES[usize::from(brief)])
        {
            return Err(format!(
                "field {} does not show {:?} and take {:?}",
                run.frames,
                art::CAPTIONS[chapter],
                art::TAKES[usize::from(brief)]
            ));
        }
        Ok(())
    })?;
    // Start at the selector has nothing to replay; it explains A and B.
    let start = |f| if (40..=42).contains(&f) { 1 << 3 } else { 0 };
    emu::drive_pad_checkpoints(core, rom, start, &[52], 0x40, |run| {
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing selector screen")?);
        if run.wram[0x34] != 0
            || run.wram[0x38] != 0xfe
            || !caption_at(&view, 20, 8, art::CAPTIONS[7])
            || !caption_at(&view, 15, 14, art::TAKES[0])
        {
            return Err("Start at the selector gave no visible hint".into());
        }
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    let rom = image(repo)?;
    let hash = sfc::sha256_hex(&rom);
    if !check {
        let out =
            flag_path(args, "--out").unwrap_or_else(|| repo.join("build/afterimage-sessions.sfc"));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|a| a == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|a| a == "--force"))?;
        }
        return Ok(format!("Afterimage Sessions, 32 KiB, {hash}"));
    }
    let core = flag_path(args, "--core").ok_or("afterimage-check needs --core")?;
    check_transport(&core, &rom)?;
    let pad = |held, f| {
        if (65..=67).contains(&f) {
            if held { 1 } else { 1 << 8 }
        } else {
            0
        }
    };
    let play = |held| {
        emu::drive_audio_window(
            &core,
            &rom,
            1080,
            600,
            |f| pad(held, f),
            &[1121, 1320, 1660],
        )
    };
    let (_, a) = play(false)?;
    let (_, b) = play(true)?;
    for take in [&a, &b] {
        if take
            .samples
            .iter()
            .flatten()
            .any(|v| v.unsigned_abs() >= 32000)
        {
            return Err("River Room mix reaches clipping margin".into());
        }
        // Bar eight, step three is an exposed tine. Both channels must
        // still ring after the 2,752-sample attack has played out.
        for ch in 0..2 {
            if !take.samples[take.ends[38]..take.ends[43]]
                .iter()
                .any(|p| p[ch].unsigned_abs() > 100)
            {
                return Err(format!("missing piano decay in channel {ch}"));
            }
        }
    }
    for held in [false, true] {
        let (run, end) = emu::drive_audio_window(&core, &rom, 2320, 120, |f| pad(held, f), &[])?;
        if end.samples[end.ends[100]..]
            .iter()
            .any(|p| p.iter().any(|&v| v.unsigned_abs() > 3))
        {
            return Err("completed take failed to settle".into());
        }
        if run.wram.get(0x38) != Some(&0xff) || run.wram.get(0x3c..0x3e) != Some(&[0, 1][..]) {
            return Err(format!(
                "incomplete take {held}, state {:?}, frame {:?}",
                run.wram.get(0x32..0x3e),
                run.frames
            ));
        }
        let fields: Vec<_> = run.wram[0x1200..0x1400]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&p| u16::from_le_bytes(p))
            .collect();
        let span = fields[255].wrapping_sub(fields[0]);
        if span != 2297 {
            return Err(format!("take {held} tempo drift: {span} fields"));
        }
        for (i, pair) in fields.windows(2).enumerate() {
            // Timer 0 counts every 128 SPC cycles. Use the pinned NTSC
            // clock ratio, with one video field of observation uncertainty.
            let ticks = (i / 2 * 16 + i % 2 * 9) as u64;
            let field = 15664 * (1364 * 262 - 2u64);
            let elapsed = u64::from(pair[0].wrapping_sub(fields[0]));
            if (elapsed * field).abs_diff(ticks * 150 * 128 * 328125) > field {
                return Err(format!(
                    "take {held} step {i} phase drift: {elapsed} fields"
                ));
            }
            let gap = pair[1].wrapping_sub(pair[0]);
            let expected = if i % 2 == 0 { 10..=11 } else { 7..=8 };
            if !expected.contains(&gap) {
                return Err(format!("take {held} step {i} swing gap {gap} fields"));
            }
        }
        for i in 0..256 {
            if run.wram[0x1000 + 2 * i..0x1002 + 2 * i] != [i as u8, score(i, held).0] {
                return Err(format!("take {held} score mismatch at step {i}"));
            }
        }
    }
    // Audio callbacks can batch a different final sample into adjacent video fields.
    // Compare both performances on the same continuous stereo-sample axis.
    let boundary_jitter = a
        .ends
        .iter()
        .zip(&b.ends)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or_default();
    if a.samples.len().abs_diff(b.samples.len()) > 1 || boundary_jitter > 1 {
        return Err(format!(
            "take clocks disagree: {} and {} samples, maximum field discrepancy {boundary_jitter}",
            a.samples.len(),
            b.samples.len()
        ));
    }
    let changed = |lo: usize, hi: usize| {
        a.samples[a.ends[lo]..a.ends[hi]]
            .iter()
            .zip(&b.samples[a.ends[lo]..a.ends[hi]])
            .filter(|(x, y)| (0..2).any(|ch| i32::from(x[ch]).abs_diff(i32::from(y[ch])) > 2))
            .count()
    };
    let returning = changed(150, 310);
    if changed(0, 90) != 0 || returning < 500 || changed(475, 590) != 0 {
        return Err(format!(
            "brief differences outside return or missing: {} / {returning} / {}",
            changed(0, 90),
            changed(475, 590)
        ));
    }
    if let Some(path) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&emu::crop_black(&a.views[1].1), &path)?;
    }
    if let Some(path) = flag_path(args, "--late-wav") {
        sound::publish_wav(&b, &path)?;
    }
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&a, &path)?;
    }
    Ok(format!(
        "Afterimage Sessions {hash}: two complete 256-step takes, {returning} changed stereo pairs on the return, quiet ending."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_briefs_only_move_eight_kicks() {
        let mut removed = Vec::new();
        for i in 0..256 {
            let (a, bass, keys) = score(i, false);
            let (b, low, high) = score(i, true);
            assert_eq!((a & !1, bass, keys), (b & !1, low, high));
            if a != b {
                assert_eq!(a, b + 1);
                removed.push(i);
            }
        }
        assert_eq!(removed, [128, 133, 136, 142, 144, 149, 152, 158]);
    }

    #[test]
    fn river_room_uses_four_independent_patches_and_one_loop() {
        let river = kit().unwrap();
        let deck = pulse::bank(false).unwrap();
        assert_eq!(river.len(), 6000);
        let address =
            |bank: &[u8], p| usize::from(u16::from_le_bytes([bank[p], bank[p + 1]])) - 512;
        for id in 0..4 {
            let p = 0x300 + 4 * id;
            let start = address(&river, p);
            let other = address(&deck, p);
            assert_ne!(river[start..start + 36], deck[other..other + 36]);
            let end = if id == 3 {
                5998
            } else {
                address(&river, p + 4)
            };
            assert_eq!((end - start) % 9, 0);
            assert!(
                river[start..end - 9]
                    .as_chunks::<9>()
                    .0
                    .iter()
                    .all(|b| b[0] & 3 == 0)
            );
            assert_eq!(river[end - 9] & 3, if id == 3 { 3 } else { 1 });
            assert_eq!(
                address(&river, p + 2),
                if id == 3 { end - 36 } else { start }
            );
        }
    }
}
