//! Three sixteen-bar takes. The SPC keeps time and arranges the piano response.
use crate::{emu, flag_path, pulse, rombuild, scene_tiles, sfc, sound};
use std::path::Path;
#[path = "afterimage_art.rs"]
mod art;
#[path = "afterimage_battery.rs"]
mod battery;
const MARK: &[u8] = b"AFTERIMAGE-ART\0";

// The River Room starts with an exposed question, then leaves bar seven
// to the keys. Each pattern is a list of sixteenth-note onsets.
pub(crate) fn score(step: usize, held: bool) -> (u8, u16, u16) {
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
pub(crate) fn bank() -> Result<Vec<u8>, String> {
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
    // Use the unused tail of the sample directory page. Four sources
    // end at $050f. Keep both original mask and pitch pages intact.
    for (at, end, src) in [
        (
            0x310,
            0x350,
            include_str!("../../../src/audio/afterimage_tine.spcasm"),
        ),
        (
            0x350,
            0x3d0,
            include_str!("../../../src/audio/afterimage_glass.spcasm"),
        ),
    ] {
        let code = sound::assemble(src)?;
        if code.len() > end - at {
            return Err(format!("Glass Ferry at {at:x} needs {} bytes", code.len()));
        }
        bank[at..at + code.len()].copy_from_slice(&code);
    }
    // Kick, bass and brush bits. A two-bar bass response follows the break.
    bank[0x3d0..0x400].copy_from_slice(&[
        1, 0, 6, 0, 4, 1, 0, 2, 1, 0, 4, 2, 4, 0, 3, 4, 1, 0, 2, 4, 4, 0, 3, 0, 1, 0, 6, 0, 4, 1,
        2, 4, 1, 2, 0, 4, 4, 1, 2, 0, 1, 0, 4, 2, 4, 0, 3, 5,
    ]);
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
    Ok(bank)
}

pub(crate) fn image_bytes(repo: &Path) -> Result<Vec<u8>, String> {
    image(repo)
}

fn image(repo: &Path) -> Result<Vec<u8>, String> {
    let bank = bank()?;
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

// Independent transcription of the three Glass Ferry rhythm cells.
pub(crate) fn glass(step: usize) -> u8 {
    let mut notes = score(step, false).0;
    let bar = step / 16;
    let t = step % 16;
    let part = |kick: &[usize], bass: &[usize], brush: &[usize]| {
        u8::from(kick.contains(&t))
            | u8::from(bass.contains(&t)) << 1
            | u8::from(brush.contains(&t)) << 2
    };
    let rhythm = match bar {
        2..=5 => part(&[0, 5, 8, 14], &[2, 7, 11, 14], &[2, 4, 10, 12, 15]),
        8 | 10 | 12 => part(&[0, 6, 8, 13], &[2, 6, 10, 14], &[3, 4, 10, 12, 15]),
        9 | 11 | 13 => part(&[0, 5, 8, 14, 15], &[1, 6, 11, 14], &[3, 4, 10, 12, 15]),
        _ => notes & 7,
    };
    notes = (notes & 8) | rhythm;
    if (128..136).contains(&step) {
        notes &= !1;
    }
    if step >= 3 && bar != 6 && bar != 15 && notes & 8 == 0 && score(step - 3, false).0 & 8 != 0 {
        notes |= 16;
    }
    notes
}

fn check_desk(core: &Path, rom: &[u8]) -> Result<(), String> {
    const L: u16 = 1 << 10;
    const R: u16 = 1 << 11;
    let pad = |f| match f {
        65..=68 => 2,
        395..=434 => L,
        435..=475 | 517..=557 => L | R,
        476..=516 => R,
        558..=598 => L,
        664 => 8,
        709 => 1 << 9,
        _ => 0,
    };
    emu::drive_pad_checkpoints(
        core,
        rom,
        pad,
        &[380, 430, 472, 511, 553, 595, 649, 690, 725],
        0x1400,
        |run| {
            let f = run.frames;
            let view = emu::crop_black(run.frame.as_ref().ok_or("no desk frame")?);
            let w = &run.wram;
            let mix = match f {
                430 | 595 => 2,
                472 | 553 => 3,
                511 => 1,
                _ => 0,
            };
            if w[0x40] != mix * 16 || !caption_at(&view, 22, 8, art::MIX[mix as usize]) {
                return Err(format!("wrong mix at {f}"));
            }
            if f == 725 {
                return if w[0x34] == 0
                    && w[0x38] == 0xfe
                    && caption_at(&view, 15, 14, art::TAKES[0])
                {
                    Ok(())
                } else {
                    Err("Glass Ferry failed to stop".into())
                };
            }
            let step = usize::from(w[0x36]);
            if w[0x34] != 3 || !caption_at(&view, 15, 14, art::TAKES[3]) || (f == 690 && step > 4) {
                return Err(format!("Glass Ferry transport at {f}"));
            }
            for i in step.saturating_sub(2)..=step {
                let expected = glass(i) & [31, 7, 24, 2][mix as usize];
                if w[0x1001 + 2 * i] != expected {
                    return Err(format!(
                        "solo {mix} step {i}: expected {expected} at {f}, got {}",
                        w[0x1001 + 2 * i]
                    ));
                }
            }
            let light = view.rgb[96 * 256 + 84 + 4 * (step / 8)];
            if light[0] < 220 || light[1] < 190 {
                return Err(format!(
                    "missing ferry lamp at step {step} field {f}: {light:?}"
                ));
            }
            Ok(())
        },
    )
}

// Inspect the committed audio masks before supplying a scripted guess.
// Include guesses held across the opening, simultaneous guesses, a replay,
// a miss that breaks a streak and a fresh round after winning.
fn check_quiz(core: &Path, rom: &[u8], capture: Option<&Path>) -> Result<(), String> {
    use std::cell::Cell;
    let answer = Cell::new(0u16);
    const A: u16 = 256;
    const B: u16 = 1;
    const FIRST: u32 = 65;
    const ROUND: u32 = 225;
    let pad = |f: u32| {
        if f < FIRST {
            return 0;
        }
        let n = (f - FIRST) / ROUND;
        match (n, (f - FIRST) % ROUND) {
            (6, 0) => 8,
            (6, 30) => 4,
            (6, 100) => 8,
            (6, 175) => 1 << 9,
            (6, _) => 0,
            (_, 0) => 4,
            (_, 80..=172) => A,
            (_, 177) => A | B,
            (1, 194) => answer.get() ^ (A | B),
            (_, 194) => answer.get(),
            _ => 0,
        }
    };
    let mut fields = Vec::new();
    for i in 0..6 {
        for delta in [60, 186, 211] {
            fields.push(FIRST + i * ROUND + delta);
        }
    }
    fields.extend([18, 90, 150, 190].map(|delta| FIRST + 6 * ROUND + delta));
    let mut seen = 0;
    let mut hidden = None;
    let mut replay = 0;
    emu::drive_pad_checkpoints(core, rom, pad, &fields, 0x1400, |r| {
        let n = ((r.frames - FIRST) / ROUND) as usize;
        let delta = (r.frames - FIRST) % ROUND;
        let w = &r.wram;
        let view = emu::crop_black(r.frame.as_ref().ok_or("no quiz screen")?);
        let quiz = w[0x46];
        let streak = w[0x48];
        let take = w[0x34] as usize;
        let valid = match delta {
            60 => quiz == 1 && w[0x1000] == 112 && caption_at(&view, 20, 8, art::QUIZ[1]),
            186 => {
                if !(1..=2).contains(&take) || w[0x3c] < 18 {
                    return Err("missing quiz return".into());
                }
                for i in 0..18 {
                    if w[0x1000 + 2 * i..0x1002 + 2 * i]
                        != [(112 + i) as u8, score(112 + i, take == 2).0]
                    {
                        return Err(format!("quiz take {take} step {i}"));
                    }
                }
                // Only the three score lamps can differ before the guess.
                let mut pixels = view.rgb.clone();
                for (i, x) in [12, 15, 18].into_iter().enumerate() {
                    let start = 131 * 256 + x * 8 + 3;
                    let lit = pixels[start][0] > 150;
                    if lit != (i < usize::from(streak)) {
                        return Err("wrong quiz score lamps".into());
                    }
                    for y in 130..134 {
                        pixels[y * 256 + x * 8 + 1..y * 256 + x * 8 + 7].fill([0; 3]);
                    }
                }
                if let Some(first) = &hidden {
                    if first != &pixels {
                        return Err("blind desk changed before the guess".into());
                    }
                } else {
                    hidden = Some(pixels);
                }
                seen |= take;
                answer.set(if w[0x1021] & 1 != 0 { A } else { B });
                quiz == 1
                    && caption_at(&view, 15, 14, art::QUIZ[0])
                    && caption_at(&view, 20, 8, art::QUIZ[2])
            }
            211 => {
                let score = [1, 0, 1, 2, 3, 1][n];
                let label = if n == 1 {
                    4
                } else if score == 3 {
                    5
                } else {
                    3
                };
                if n == 4
                    && let Some(path) = capture
                {
                    scene_tiles::publish_capture(&view, path)?;
                }
                quiz == if n == 1 { 3 } else { 2 }
                    && streak == score
                    && caption_at(&view, 20, 8, art::QUIZ[label])
                    && caption_at(&view, 15, 14, art::TAKES[take])
            }
            18 => quiz == 0 && streak == 0 && w[0x36] < 4,
            90 => {
                replay = take;
                quiz == 1 && (118..=120).contains(&w[0x36])
            }
            150 => quiz == 1 && take == replay && (116..=119).contains(&w[0x36]),
            _ => quiz == 0 && take == 0 && w[0x38] == 0xfe,
        };
        if !valid {
            return Err(format!(
                "quiz round {n} field {delta}: {:?}",
                &w[0x34..0x4a]
            ));
        }
        Ok(())
    })?;
    if seen != 3 {
        return Err("missing blind take".into());
    }
    Ok(())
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
    // Start at the selector names all three take buttons.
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
    battery::check(&core, &rom)?;
    check_transport(&core, &rom)?;
    check_desk(&core, &rom)?;
    check_quiz(&core, &rom, flag_path(args, "--quiz-capture").as_deref())?;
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
    for take in 1..=3 {
        let (run, mut end) = if take == 3 {
            emu::drive_audio_song(
                &core,
                &rom,
                2440,
                |f| if (65..=67).contains(&f) { 2 } else { 0 },
                &[1660],
            )?
        } else {
            emu::drive_audio_window(&core, &rom, 2320, 120, |f| pad(take == 2, f), &[])?
        };
        if end.samples[end.ends[end.ends.len() - 20]..]
            .iter()
            .any(|p| p.iter().any(|&v| v.unsigned_abs() > 3))
        {
            return Err("completed take failed to settle".into());
        }
        if run.wram.get(0x38) != Some(&0xff) || run.wram.get(0x3c..0x3e) != Some(&[0, 1][..]) {
            return Err(format!(
                "incomplete take {take}, state {:?}, frame {:?}",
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
            return Err(format!("take {take} tempo drift: {span} fields"));
        }
        for (i, pair) in fields.windows(2).enumerate() {
            // Timer 0 counts every 128 SPC cycles. Use the pinned NTSC
            // clock ratio, with one video field of observation uncertainty.
            let ticks = (i / 2 * 16 + i % 2 * 9) as u64;
            let field = 15664 * (1364 * 262 - 2u64);
            let elapsed = u64::from(pair[0].wrapping_sub(fields[0]));
            if (elapsed * field).abs_diff(ticks * 150 * 128 * 328125) > field {
                return Err(format!(
                    "take {take} step {i} phase drift: {elapsed} fields"
                ));
            }
            let gap = pair[1].wrapping_sub(pair[0]);
            let expected = if i % 2 == 0 { 10..=11 } else { 7..=8 };
            if !expected.contains(&gap) {
                return Err(format!("take {take} step {i} swing gap {gap} fields"));
            }
        }
        for i in 0..256 {
            if run.wram[0x1000 + 2 * i..0x1002 + 2 * i]
                != [
                    i as u8,
                    if take == 3 {
                        glass(i)
                    } else {
                        score(i, take == 2).0
                    },
                ]
            {
                return Err(format!("take {take} score mismatch at step {i}"));
            }
        }
        if take == 3 {
            if end
                .samples
                .iter()
                .flatten()
                .any(|v| v.unsigned_abs() >= 32000)
            {
                return Err("Glass Ferry exceeds mix margin".into());
            }
            // The exposed first note is on the right. The first unoccupied
            // answer (step six) crosses left before the next lead attack.
            for (lo, hi, side) in [(67, 74, 1), (120, 125, 0)] {
                let window = &end.samples[end.ends[lo]..end.ends[hi]];
                let level = |ch: usize| {
                    window
                        .iter()
                        .map(|p| u64::from(p[ch].unsigned_abs()))
                        .sum::<u64>()
                };
                if level(side) < 100 * window.len() as u64 || 2 * level(side) <= 3 * level(1 - side)
                {
                    return Err(format!("missing Glass Ferry stereo answer at {lo}"));
                }
            }
            if let Some(path) = flag_path(args, "--glass-capture") {
                scene_tiles::publish_capture(&emu::crop_black(&end.views[0].1), &path)?;
            }
            if let Some(path) = flag_path(args, "--glass-wav") {
                end.samples.drain(..end.ends[60]);
                sound::publish_wav(&end, &path)?;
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
        "Afterimage Sessions {hash}: three complete 256-step takes, {returning} changed stereo pairs on the return, quiet ending."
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
