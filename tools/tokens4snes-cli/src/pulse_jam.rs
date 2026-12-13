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
            0x19c0,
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
    if let Some(path) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&shot.ok_or("missing loop screen")?, &path)?;
    }
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&audio, &path)?;
    }
    Ok(format!(
        "Pulse Deck Jam {hash}: {} steps, call {call:?}, reply {reply:?}, duet {both:?}, restored {clear:?}, pin and cancellation passed",
        steps.len()
    ))
}
