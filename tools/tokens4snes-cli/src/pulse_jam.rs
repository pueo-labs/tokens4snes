//! The left mallet records a bar. The right reed answers it one bar later.
use super::*;

pub(super) fn install(bank: &mut Vec<u8>) -> Result<(), String> {
    if bank.len() > 0x1800 {
        return Err("kit overlaps duet sequencer".into());
    }
    bank.resize(0x1b00, 0);
    let mut setup = String::from("mov $10,#$00\nmov $11,#$ff\nmov $12,#$00\n");
    for index in 0x18..0x40 {
        writeln!(setup, "mov ${index:02x},#$00").unwrap();
    }
    for (id, l, r) in [(4, 102, 0), (5, 0, 99)] {
        for (reg, value) in [(0, l), (1, r), (4, id), (5, 0), (7, 112)] {
            writeln!(
                setup,
                "mov $f2,#${:02x}\nmov $f3,#${value:02x}",
                id * 16 + reg
            )
            .unwrap();
        }
        let addr = (bank.len() + 512) as u16;
        let dir = 0x300 + 4 * id;
        bank[dir..dir + 4].copy_from_slice(&addr.to_le_bytes().repeat(2));
        for row in 0..40 {
            let pcm: [i16; 16] = std::array::from_fn(|s| {
                let i = row * 16 + s;
                let wave = |p: usize| {
                    let t = (p % 16) as i32;
                    t * (16 - t) * if p % 32 < 16 { 1 } else { -1 }
                };
                let tail = 640 - i as i32;
                let body = if id == 4 {
                    220 * wave(i) + 100 * wave(3 * i + i / 9) * tail / 640
                } else {
                    195 * wave(i) + 85 * wave(2 * i) + 45 * wave(3 * i)
                };
                (body * tail / 640 * i.min(16) as i32 / 16) as i16
            });
            bank.extend(voice::block(&pcm).0);
        }
        bank.extend([1, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    setup.push_str("ret");
    for (at, limit, src) in [
        (
            0x1800,
            0x1900,
            include_str!("../../../src/audio/pulse_jam.spcasm"),
        ),
        (
            0x1920,
            0x1a00,
            include_str!("../../../src/audio/pulse_tap.spcasm"),
        ),
        (0x1a00, 0x1b00, setup.as_str()),
    ] {
        let code = sound::assemble(src)?;
        if code.len() > limit - at {
            return Err("duet program exceeds slot".into());
        }
        bank[at..at + code.len()].copy_from_slice(&code);
    }
    for (key, (call, reply)) in [(1534u16, 1534u16), (1024, 2048), (1367, 1534), (1534, 1218)]
        .into_iter()
        .enumerate()
    {
        for (page, value) in [
            call as u8,
            (call >> 8) as u8,
            if key == 0 { 0 } else { 16 },
            reply as u8,
            (reply >> 8) as u8,
            if key == 0 { 0 } else { 32 },
            if key == 0 { 0 } else { ((4 - key) * 4) as u8 },
            if key == 0 { 0 } else { 255 },
        ]
        .into_iter()
        .enumerate()
        {
            bank[0x1900 + page * 4 + key] = value;
        }
    }
    Ok(())
}
const LOW: u16 = 1 << 5;
const MID: u16 = 1 << 1;
const HIGH: u16 = 1 << 4;
const HOLD: u16 = 1 << 11;
const CLEAR: u16 = 1;

fn play(f: u32) -> u16 {
    match f {
        50..=52 => 1 << 9, // pin the bass
        63..=71 => LOW,    // a hold must not repeat
        81..=83 => MID,
        101..=103 => HIGH,
        230..=233 => HOLD,
        265..=267 => HIGH,
        282..=284 => LOW,
        304..=306 => MID,
        326..=328 => HIGH,
        355..=357 => CLEAR,
        _ => 0,
    }
}

fn lamps(view: &emu::RgbImage, row: usize, notes: &[(usize, usize)]) -> Result<(), String> {
    for col in 0..16 {
        let pitch = notes.iter().find(|n| n.0 == col).map_or(0, |n| n.1);
        for y in 1..7 {
            let ink = if y < 7 - 2 * pitch {
                if pitch == 0 && y == 1 {
                    3
                } else if pitch == 0 && y == 6 {
                    0
                } else {
                    2
                }
            } else if pitch == 2 {
                14
            } else {
                12
            };
            let pixel = view.rgb[(8 * row + y) * 256 + 8 * (10 + col) + 4];
            if pixel
                .iter()
                .zip(art::RGB[ink])
                .any(|(&v, c)| v.abs_diff((c * 255 / 31) as u8) > 6)
            {
                return Err(format!(
                    "Jam lamp row {row} column {col} expected pitch {pitch}, row offset {y}"
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check(args: &[String], rom: &[u8], hash: &str) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("pulse-check --jam needs --core")?;
    let (run, audio) = emu::drive_audio_views(&core, rom, 590, play, &[245, 368, 515])?;
    let (steps, n) = events(&run)?;
    let (idle, baseline) = emu::drive_audio(&core, rom, 590, |_| 0)?;
    if events(&idle)? != (steps.clone(), n) || steps.len() < 70 {
        return Err("tap changed the accompaniment or clock".into());
    }
    downbeat_pcm(&audio, &steps, 590 - n)?;
    for (i, &(_, step, mode)) in steps.iter().enumerate() {
        let call = match i {
            7 | 36 => 1,
            10 | 39 => 2,
            12 | 34 | 42 => 3,
            _ => 0,
        };
        let answer = match i {
            23 | 39 => 3,
            26 | 42 => 2,
            28 | 44 => 1,
            _ => 0,
        };
        let expected = call | (answer << 2) | if (32..48).contains(&i) { 16 } else { 0 };
        let pair = run.wram[0x1300 + 4 * i];
        if i != usize::from(step) || mode != 0 || pair != expected {
            return Err(format!(
                "Jam step {i}: got {step}/{mode}/{pair}, expected {expected}"
            ));
        }
    }
    let call = differences(&audio, &baseline, 50, 132, 2)?;
    let reply = differences(&audio, &baseline, 140, 245, 2)?;
    let both = differences(&audio, &baseline, 258, 361, 2)?;
    let clear = differences(&audio, &baseline, 400, 580, 2)?;
    if call[0] < 1000
        || call[1] != 0
        || reply[0] != 0
        || reply[1] < 1000
        || both.iter().any(|&n| n < 1000)
        || clear != [0, 0]
    {
        return Err(format!(
            "Jam stereo differences {call:?} {reply:?} {both:?} {clear:?}"
        ));
    }
    let mut shot = None;
    for (field, frame) in &audio.views {
        let view = emu::crop_black(frame);
        verify_hud(&view, 0, false, true)?;
        let held = *field == 368;
        lamps(
            &view,
            17,
            if held {
                &[(2, 3), (4, 1), (7, 2), (10, 3)]
            } else {
                &[]
            },
        )?;
        lamps(
            &view,
            18,
            if *field == 515 {
                &[]
            } else {
                &[(7, 3), (10, 2), (12, 1)]
            },
        )?;
        let light = view.rgb[(18 * 8 + 4) * 256 + 27 * 8 + 4];
        if light
            .iter()
            .zip(art::RGB[if held { 14 } else { 2 }])
            .any(|(&v, c)| v.abs_diff((c * 255 / 31) as u8) > 6)
        {
            return Err("loop lamp disagrees with playing bar".into());
        }
        if held {
            shot = Some(view);
        }
    }
    // Cancel a take before the downbeat. A contradictory pair of keys
    // must not turn into a note. The following bar is free to record.
    let cancel = |f| match f {
        50..=52 => MID | HIGH,
        63..=65 => HIGH,
        90..=93 => HOLD,
        110..=112 => CLEAR,
        205..=208 => LOW,
        _ => 0,
    };
    let (other, cut) = emu::drive_audio(&core, rom, 590, cancel)?;
    if events(&other)? != (steps.clone(), n) || differences(&cut, &baseline, 135, 190, 2)? != [0, 0]
    {
        return Err("cancelled call leaked or moved a step".into());
    }
    for i in 0..steps.len() {
        let expected = match i {
            7 => 3,
            26 => 1,
            42 => 12,
            _ => 0,
        };
        if other.wram[0x1300 + 4 * i] != expected {
            return Err(format!(
                "cancel route mismatch at {i} got {}",
                other.wram[0x1300 + 4 * i]
            ));
        }
    }
    battery(&core, rom)?;
    if let Some(path) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&shot.ok_or("missing loop screen")?, &path)?;
    }
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&audio, &path)?;
    }
    Ok(format!(
        "Pulse Deck Jam {hash}: {} steps, call {call:?}, reply {reply:?}, duet {both:?}, restored {clear:?}, pin, cancellation, save, replacement prompt, timeout, 26 interrupted writes, restore and recall passed",
        steps.len()
    ))
}

fn battery(core: &Path, rom: &[u8]) -> Result<(), String> {
    use crate::save::reply;
    let mut save = vec![0xff; 2048];
    let take = |f| match f {
        63..=65 => LOW,
        81..=83 => MID,
        101..=103 => HIGH,
        175..=177 => 1 << 2,
        _ => 0,
    };
    // A River Room performance must survive a Jam save attempt unchanged.
    let mut foreign = vec![0; 2048];
    foreign[..9].copy_from_slice(&[0xd6, 1, 1, 0, 2, 2, 0, 65, 3]);
    let crc = crate::ref_model::crc16_ccitt(&foreign[1..73], 0xffff);
    foreign[73..75].copy_from_slice(&crc.to_le_bytes());
    let before = foreign.clone();
    let locked = emu::drive_battery(core, rom, 270, take, &mut foreign)?;
    if foreign != before {
        return Err("Jam changed a River Room battery".into());
    }
    let view = emu::crop_black(locked.frame.as_ref().ok_or("missing save warning")?);
    scene_tiles::verify_caption(&view, 25, "OTHER GAME SAVE")?;
    for before in crate::turtle::pond_batteries() {
        let mut pond = before.clone();
        let locked = emu::drive_battery(core, rom, 270, take, &mut pond)?;
        if pond != before {
            return Err("Jam changed a pond journal".into());
        }
        let view = emu::crop_black(locked.frame.as_ref().ok_or("missing pond warning")?);
        scene_tiles::verify_caption(&view, 25, "OTHER GAME SAVE")?;
    }
    let mut phrase = [0; 16];
    phrase[7] = 1;
    phrase[10] = 2;
    phrase[12] = 3;
    let lamp = |run: &emu::EmuRun, color: usize| -> Result<(), String> {
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing save lamp")?);
        if view.rgb[(9 * 8 + 4) * 256 + 27 * 8 + 4]
            .iter()
            .zip(art::RGB[color])
            .any(|(&v, c)| v.abs_diff((c * 255 / 31) as u8) > 6)
        {
            return Err(format!("wrong save lamp at field {}", run.frames));
        }
        Ok(())
    };
    let armed = emu::drive_battery(core, rom, 195, take, &mut save)?;
    lamp(&armed, 12)?;
    if save.iter().any(|&v| v != 255) {
        return Err("partial bar written to SRAM".into());
    }
    let first = emu::drive_battery(core, rom, 270, take, &mut save)?;
    lamp(&first, 14)?;
    if reply::read(&save) != Some((1, phrase)) || save[26..].iter().any(|&v| v != 255) {
        return Err(format!(
            "first Pilot save mismatch {:02x?}, flags {:02x?}",
            &save[..26],
            &first.wram[0x52..0x62]
        ));
    }
    let old = save.clone();
    // Hold Select past a full answer and a bar boundary. A second edge
    // is required even if the first press lasts longer than the prompt.
    let held = |f| match f {
        63..=65 => MID,
        // A chord must not open the question before the held press.
        150..=152 => (1 << 2) | (1 << 9),
        175..=385 => 1 << 2,
        _ => 0,
    };
    let question = emu::drive_battery(core, rom, 270, held, &mut save)?;
    let view = emu::crop_black(
        question
            .frame
            .as_ref()
            .ok_or("missing overwrite question")?,
    );
    scene_tiles::verify_caption(&view, 25, "REPLACE  SELECT YES  B NO")?;
    lamp(&question, 14)?;
    if save != old || question.wram[0x58] != 0 {
        return Err("held Select overwrote or armed a reply".into());
    }
    let expired = emu::drive_battery(core, rom, 390, held, &mut save)?;
    if save != old || expired.wram[0x58] != 0 || expired.wram[0x62..0x66] != [0; 4] {
        return Err("overwrite question did not expire safely".into());
    }
    // Pin the new reply, decline replacement with B and let the loop
    // come in. The cancel edge must never reach the SPC clear command.
    let decline = |f| match f {
        63..=65 => MID,
        161..=163 => 1 << 11,
        175..=177 => 1 << 2,
        191..=193 => CLEAR,
        _ => 0,
    };
    let kept = emu::drive_battery(core, rom, 315, decline, &mut save)?;
    if save != old || kept.wram[0x50] & 16 == 0 || kept.wram[0x62..0x66] != [0; 4] {
        return Err("declining replacement changed the loop or battery".into());
    }
    let replace = |f| match f {
        63..=65 => MID,
        175..=177 | 191..=193 => 1 << 2,
        _ => 0,
    };
    emu::drive_battery(core, rom, 270, replace, &mut save)?;
    let mut new = [0; 16];
    new[7] = 2;
    if reply::read(&save) != Some((2, new))
        || save[..1024] != old[..1024]
        || save[1050..] != old[1050..]
    {
        return Err(format!(
            "second Pilot save mismatch {:02x?}",
            &save[1024..1050]
        ));
    }
    // Interrupt after each store, from clearing the commit tag through
    // the last CRC byte. The actual 65816 reader must agree with Rust.
    let mut cut = old.clone();
    for at in std::iter::once(0).chain(1..26) {
        cut[1024 + at] = if at == 0 { 0 } else { save[1024 + at] };
        let mut bytes = cut.clone();
        let boot = emu::drive_battery(core, rom, 24, |_| 0, &mut bytes)?;
        if bytes != cut
            || boot.wram[0x56] != 1
            || boot.wram[0x1640..0x1650] != phrase
            || reply::read(&bytes) != Some((1, phrase))
        {
            return Err(format!("lost old phrase at store {}", at + 1));
        }
    }
    let mut cancelled = save.clone();
    let stopped = emu::drive_battery(
        core,
        rom,
        270,
        |f| match f {
            40..=42 => 1 << 10,
            50..=52 | 212..=214 => CLEAR,
            75..=77 => 1 << 2,
            _ => 0,
        },
        &mut cancelled,
    )?;
    let (trace, _) = events(&stopped)?;
    if cancelled != save
        || stopped.wram[0x58] != 0
        || (0..trace.len()).any(|i| stopped.wram[0x1300 + 4 * i] != 0)
    {
        return Err(format!(
            "aborted recall: saved {:?} flags {:?} trace {:?}",
            reply::read(&cancelled),
            &stopped.wram[0x52..0x62],
            (0..trace.len())
                .map(|i| stopped.wram[0x1300 + 4 * i])
                .collect::<Vec<_>>()
        ));
    }
    lamp(&stopped, 14)?;
    // The full 144-entry diagnostic trace must never touch the recall buffer.
    let long = emu::drive_battery(
        core,
        rom,
        1280,
        |f| {
            if (1130..1133).contains(&f) {
                1 << 10
            } else {
                0
            }
        },
        &mut cancelled,
    )?;
    if long.wram[0x1640..0x1650] != new || long.wram[0x50] & 16 == 0 || cancelled != save {
        return Err("late recall after natural wrap lost the saved phrase".into());
    }
    let clean = reply::round_trip(&save)?;
    if clean[26..].iter().any(|&v| v != 0) {
        return Err("shared reply includes history".into());
    }
    for (mut bytes, notes) in [(old, phrase), (save, new), (clean, new)] {
        let before = bytes.clone();
        let replay = emu::drive_battery(
            core,
            rom,
            395,
            |f| match f {
                40..=42 => 1 << 10,
                301..=303 => CLEAR,
                _ => 0,
            },
            &mut bytes,
        )?;
        if bytes != before {
            return Err("recall changed SRAM".into());
        }
        let (steps, _) = events(&replay)?;
        if steps.len() < 49 {
            return Err("incomplete Pilot recall".into());
        }
        for i in 0..steps.len() {
            let expected = if (16..48).contains(&i) {
                16 | ((4 - notes[i % 16]) % 4) << 2
            } else {
                0
            };
            let got = replay.wram[0x1300 + i * 4];
            if got != expected {
                return Err(format!(
                    "Pilot recall step {i}: got {got} expected {expected}"
                ));
            }
        }
    }
    Ok(())
}
