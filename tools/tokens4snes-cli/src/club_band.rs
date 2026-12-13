//! Six original pit-band cues for the existing 1424-byte Club APU slot.
use crate::{sound, voice};

const SIZE: usize = 1424;
const CLAP: u16 = 1100;
const RIM: u16 = 2400;
// One period of the mallet patch is 64 samples. Pitch 4096 plays 500 Hz.
const C: u16 = 2143;
const D: u16 = 2406;
const E: u16 = 2700;
const F: u16 = 2859;
const G: u16 = 3211;
const A: u16 = 3604;
const BF: u16 = 3819;

fn score() -> Result<Vec<u8>, String> {
    let mut data = vec![0; 7];
    // Stereo mallets, left and right palms, two voices in the stalls.
    let mut phrase = |id: usize, rows: &[(u8, [u16; 6])]| {
        data[id] = u8::try_from(data.len()).map_err(|_| "cue index overflow")?;
        for &(ticks, notes) in rows {
            let mut mask = 0;
            for (i, &pitch) in notes.iter().enumerate() {
                if pitch > 0 {
                    mask |= 1 << i;
                }
            }
            data.extend([ticks, mask]);
            for pitch in notes.into_iter().filter(|&p| p != 0) {
                data.extend(pitch.to_le_bytes());
            }
        }
        data.push(0);
        Ok::<_, String>(())
    };
    // A rising C6 figure and a falling, syncopated minor seventh.
    phrase(
        1,
        &[
            (6, [C, G / 2, 0, 0, 0, 0]),
            (5, [E, 0, 0, 0, 0, 0]),
            (7, [G, C, 0, 0, 0, 0]),
            (4, [A, 0, 0, 0, 0, 0]),
            (14, [G, E, 0, 0, 0, 0]),
        ],
    )?;
    phrase(
        2,
        &[
            (8, [BF, D / 2, 0, 0, 0, 0]),
            (3, [A, 0, 0, 0, 0, 0]),
            (8, [F, C, 0, 0, 0, 0]),
            (4, [D, 0, 0, 0, 0, 0]),
            (14, [F, A / 2, 0, 0, 0, 0]),
        ],
    )?;
    // Stagger the chuckles behind the sting, then leave room for the choice.
    phrase(
        3,
        &[
            (4, [G, E, CLAP, 0, 0, 0]),
            (5, [C * 2, G, 0, CLAP + 120, 0, 0]),
            (3, [0, 0, 0, 0, 1110, 0]),
            (4, [0, 0, 0, 0, 0, 880]),
            (4, [0, 0, 0, 0, 980, 0]),
            (5, [0, 0, 0, 0, 0, 780]),
        ],
    )?;
    phrase(
        4,
        &[
            (2, [0, 0, RIM, 0, 0, 0]),
            (2, [0, 0, 0, RIM - 140, 0, 0]),
            (3, [0, 0, RIM + 120, 0, 0, 0]),
            (4, [F * 2, A, RIM, RIM + 160, 0, 0]),
            (4, [0, 0, 0, 0, 0, 960]),
            (4, [0, 0, 0, 0, 1230, 0]),
            (6, [0, 0, 0, 0, 0, 890]),
        ],
    )?;
    for (id, root, p) in [(5, C, CLAP), (6, D, RIM)] {
        phrase(
            id,
            &[
                (2, [root * 2, root, p, 0, 0, 0]),
                (2, [0, 0, 0, p + 150, 0, 0]),
                (1, [0, 0, p - 160, 0, 0, 0]),
                (3, [0, 0, 0, p, 0, 0]),
            ],
        )?;
    }
    // The last two voices use the vowel instrument at a distance.
    data[0] = u8::try_from(data.len()).map_err(|_| "entrance index overflow")?;
    for (ticks, mask, pitch) in [
        (5, 64, 620u16),
        (6, 128, 750),
        (5, 64, 510),
        (8, 128, 660),
        (9, 64, 575),
    ] {
        data.extend([ticks, mask]);
        data.extend(pitch.to_le_bytes());
    }
    data.push(0);
    if data.len() > 256 {
        return Err("club score exceeds its page".into());
    }
    Ok(data)
}

fn patch(kind: usize, n: usize, noise: i32) -> i16 {
    // Periodic integer parabola, zero at both ends of each half-cycle.
    let wave = |phase: usize| {
        let x = (phase % 32) as i32;
        x * (32 - x) * if phase % 64 < 32 { 1 } else { -1 }
    };
    let t = n as i32;
    let v = match kind {
        0 => wave(n) * 52 + wave(2 * n) * 18 + wave(3 * n) * 8,
        1 => {
            let age = if t >= 117 { t - 117 } else { t };
            let env = (260 - age).max(0);
            (noise + wave(n) * 16) * env / 260 * env / 260
        }
        _ => {
            // Breath onset and a descending open vowel, with two resonances.
            let phase = n * 2 - n * n / 2500;
            let env = (t * 5).min(410).min(672 - t);
            (wave(phase) * 24 + wave(phase * 3) * 30 + wave(phase * 5) * 16 + noise / 5) * env / 410
        }
    };
    v as i16
}

pub(super) fn install(rom: &mut [u8]) -> Result<(), String> {
    install_score(rom, score()?, &[])
}

pub(crate) fn install_waltz(rom: &mut [u8]) -> Result<(), String> {
    let mut data = vec![0; 8];
    // Cue zero points at the silent byte after the six offsets.
    data[0] = 7;
    let mut phrase = |id: usize, rows: &[(u8, u16, u16, u16)]| {
        data[id] = u8::try_from(data.len()).map_err(|_| "waltz index overflow")?;
        for &(ticks, high, low, beat) in rows {
            data.extend([
                ticks,
                u8::from(high != 0) | (u8::from(low != 0) << 1) | (u8::from(beat != 0) << 2),
            ]);
            for pitch in [high, low, beat].into_iter().filter(|&p| p != 0) {
                data.extend(pitch.to_le_bytes());
            }
        }
        data.push(0);
        Ok::<_, String>(())
    };
    phrase(1, &[(15, G * 2, G, 0)])?;
    phrase(2, &[(15, C, C / 2, CLAP)])?;
    phrase(3, &[(5, A, 0, 0), (7, BF, 0, 0), (8, F, 0, 0)])?;
    for id in 4..=6 {
        let rows: Vec<_> = [C, E, G, A, G, E, F, D, C]
            .into_iter()
            .enumerate()
            .map(|(i, note)| {
                let drum = if i % 3 == 0 { CLAP } else { RIM };
                match id {
                    4 => (12, note * 2, note, 0),
                    5 => (12, 0, if i % 3 == 0 { C / 2 } else { G / 2 }, drum),
                    _ => (12, note * 2, if i % 3 == 0 { C } else { G }, drum),
                }
            })
            .collect();
        phrase(id, &rows)?;
    }
    // The three knocks (low low high, high low high, high high low)
    // alternate with the mice. Leave a gap before their last stomp.
    let mut dance = Vec::new();
    for (ticks, pitch, tap) in [
        (10, C, CLAP),
        (6, C, RIM),
        (16, G * 2, 0),
        (6, 0, RIM),
        (4, 0, RIM),
        (6, E * 2, CLAP),
        (16, D * 2, 0),
        (10, G * 2, CLAP),
        (6, D, RIM),
        (16, A * 2, 0),
        (6, 0, RIM),
        (4, 0, RIM),
        (6, F * 2, CLAP),
        (16, E * 2, 0),
        (10, A * 2, CLAP),
        (6, G * 2, RIM),
        (16, C, 0),
        (6, D * 2, RIM),
        (4, E * 2, RIM),
        (6, F * 2, CLAP),
        (10, G * 2, RIM),
        (6, A * 2, RIM),
        (8, 0, 0),
        (24, C * 4, CLAP),
    ] {
        dance.extend([ticks, u8::from(pitch != 0) | u8::from(tap != 0) << 2]);
        for word in [pitch, tap].into_iter().filter(|&w| w != 0) {
            dance.extend(word.to_le_bytes());
        }
    }
    dance.push(0);
    install_score(rom, data, &dance)
}

fn install_score(rom: &mut [u8], notes: Vec<u8>, dance: &[u8]) -> Result<(), String> {
    if notes.len() > 256 {
        return Err("pit score exceeds its page".into());
    }
    let marker = b"TOKENS4SNES-AUDIO\0";
    let at = rom
        .windows(marker.len())
        .position(|s| s == marker)
        .ok_or("missing club APU")?
        + marker.len();
    let bank = rom.get_mut(at..at + SIZE).ok_or("short club bank")?;
    let mut src = include_str!("../../../src/audio/club.spcasm").to_string();
    if !dance.is_empty() {
        // Use the second page only for cue seven. Keep the original
        // attack path for the club cartridge byte for byte.
        src = src.replace("mov a,$0300+x", "call read_byte");
        let (start, command) = src
            .split_once("; Moon Post command")
            .ok_or("missing cue entry")?;
        let (ordinary, timer) = command.split_once("timer:").ok_or("missing cue timer")?;
        let dispatch = include_str!("../../../src/audio/moon.spcasm")
            .replace("; Ordinary cue lookup", ordinary);
        src = format!("{start}{dispatch}timer:{timer}");
        src = src
            .replace("; Moon Post reset", "mov $07,#$00")
            .replace("; Moon Post beat", "inc $08\nmov $f6,$08");
    }
    let driver = sound::assemble(&src)?;
    if driver.len() > 256 {
        return Err(format!(
            "{} byte club driver overlaps cue page",
            driver.len()
        ));
    }
    bank[..driver.len()].copy_from_slice(&driver);
    bank[256..256 + notes.len()].copy_from_slice(&notes);
    let mut setup = vec![0x0c, 110, 0x1c, 110, 0x5d, 5, 0x2d, 0, 0x3d, 0, 0x4d, 0];
    for (i, (l, r, src)) in [
        (78, 52, 0),
        (44, 70, 0),
        (112, 53, 1),
        (57, 108, 1),
        (82, 40, 2),
        (38, 77, 2),
        (16, 8, 2),
        (9, 14, 2),
    ]
    .into_iter()
    .enumerate()
    {
        let base = (i * 16) as u8;
        let adsr = if src == 0 { 0xbf } else { 0 };
        setup.extend([
            base,
            l,
            base + 1,
            r,
            base + 4,
            src,
            base + 5,
            adsr,
            base + 6,
            0x13,
            base + 7,
            118,
        ]);
    }
    setup.push(255);
    if setup.len() > 0x70 || dance.len() > 0x90 {
        return Err("pit setup or dance crossed its allocation".into());
    }
    bank[0x270..0x270 + dance.len()].copy_from_slice(dance);
    bank[512..512 + setup.len()].copy_from_slice(&setup);
    let mut cursor = 784;
    let mut seed = 0x2635u32;
    for (kind, blocks) in [4, 24, 42].into_iter().enumerate() {
        let addr = (512 + cursor) as u16;
        let dir = 768 + 4 * kind;
        bank[dir..dir + 4].copy_from_slice(&addr.to_le_bytes().repeat(2));
        for b in 0..blocks {
            let pcm: [i16; 16] = std::array::from_fn(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                patch(kind, b * 16 + i, (seed >> 17) as i32 - 16384)
            });
            let (mut packed, _) = voice::block(&pcm);
            if b + 1 == blocks {
                packed[0] |= if kind == 0 { 3 } else { 1 };
            }
            bank[cursor..cursor + 9].copy_from_slice(&packed);
            cursor += 9;
        }
    }
    Ok(())
}
