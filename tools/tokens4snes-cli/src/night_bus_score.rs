//! Eight monophonic lanes. Melodic entries are MIDI note numbers.
//! The last voice either answers the hook or takes over as an arpeggiator.
use crate::{sound, voice};
pub(super) const DIVISORS: [u8; 3] = [119, 88, 150];

const CHORDS: [[[u8; 3]; 4]; 3] = [
    [[29, 57, 64], [31, 59, 62], [33, 60, 64], [36, 55, 64]],
    [[26, 53, 60], [34, 57, 62], [29, 57, 64], [36, 55, 62]],
    [[36, 59, 64], [28, 55, 62], [33, 60, 67], [29, 57, 64]],
];

fn hook(song: usize, bar: usize) -> &'static [(usize, u8)] {
    match (song, bar % 4) {
        (0, 0) => &[(2, 76), (5, 72), (6, 76), (10, 81), (13, 79)],
        (0, 1) => &[(2, 74), (5, 71), (6, 74), (10, 79), (14, 76)],
        (0, 2) => &[(0, 72), (3, 76), (6, 81), (9, 81), (12, 83), (14, 79)],
        (0, _) => &[(2, 76), (6, 74), (10, 72), (15, 67)],
        (1, 0) => &[(0, 69), (6, 72), (9, 76), (14, 77)],
        (1, 1) => &[(1, 76), (4, 74), (11, 69)],
        (1, 2) => &[(0, 72), (3, 69), (7, 67), (10, 69), (14, 76)],
        (1, _) => &[(2, 74), (8, 67), (11, 64), (15, 65)],
        (_, 0) => &[(0, 79), (3, 76), (7, 71), (10, 74), (12, 76)],
        (_, 1) => &[(1, 71), (5, 67), (11, 66), (12, 67)],
        (_, 2) => &[(0, 72), (3, 76), (5, 79), (8, 83), (12, 81)],
        _ => &[(1, 79), (4, 76), (7, 72), (13, 67)],
    }
}

pub(super) fn score(song: usize) -> [[u8; 256]; 8] {
    let mut lanes = [[0; 256]; 8];
    for bar in 0..16 {
        let [root, lo, hi] = CHORDS[song][bar % 4];
        let air = match song {
            0 => (8..11).contains(&bar),
            1 => (4..8).contains(&bar),
            _ => (10..12).contains(&bar),
        };
        let lift = bar == [11, 7, 11][song];
        for t in 0..16 {
            let i = 16 * bar + t;
            let on = |pattern: u16| pattern & (1 << t) != 0;
            let kick = match song {
                0 => on(0x1111),
                1 => on([0x0401, 0x0481, 0x0421, 0x4141][bar % 4]),
                _ => on(if bar % 2 == 0 { 0x0241 } else { 0x0481 }),
            };
            if !(air || lift && t >= 8) && kick {
                lanes[0][i] = 1;
            }
            if !air && on(0x1010) {
                lanes[1][i] = 2;
            }
            if !air && on([0x4444, 0x5d55, 0xc4c4][song]) {
                lanes[2][i] = if t % 4 == 2 { 3 } else { 4 };
            }
            if lift && (t >= 12 || t.is_multiple_of(2)) {
                lanes[1][i] = 5 + t as u8 / 4;
            }
            if !air && bar % 4 == 3 && t == 14 {
                lanes[1][i] = 6;
            }
            if !air && on([0x4444, 0x0481, 0x2141][song]) {
                lanes[3][i] = root
                    + if t >= 13 {
                        12
                    } else if t == 7 {
                        7
                    } else {
                        0
                    };
            }
            if on(if air {
                0x0101
            } else {
                [0x4242, 0x0201, 0x0481][song]
            }) {
                lanes[4][i] = lo;
                lanes[5][i] = hi;
            }
            if (12..15).contains(&bar) || lift {
                lanes[7][i] = [lo, hi, root + 36, hi + 12][t % 4];
            }
        }
        for &(t, n) in hook(song, bar) {
            let i = bar * 16 + t;
            // First statement, a low answer, then a fragmented bridge.
            if (8..12).contains(&bar) && t > 6 {
                continue;
            }
            let pitch = if (4..8).contains(&bar) { n - 12 } else { n };
            lanes[6][i] = pitch;
            if bar < 11 && i + 3 < 176 {
                lanes[7][i + 3] = pitch;
            }
        }
    }
    // Leave a breath before the loop. The last pickup is unaccompanied.
    for lane in &mut lanes[..6] {
        lane[250..].fill(0);
    }
    lanes
}

fn sample(id: usize) -> Vec<u8> {
    let blocks = match id {
        0 => 80,
        1 => 64,
        2 => 24,
        _ => 8,
    };
    let mut out = Vec::new();
    let mut seed = 0x7251u16;
    let mut last = 0;
    let wave = |phase: usize| {
        let x = (phase % 64) as i32;
        x * (64 - x) * if phase % 128 < 64 { 1 } else { -1 }
    };
    for b in 0..blocks {
        let pcm: [i16; 16] = std::array::from_fn(|j| {
            let i = b * 16 + j;
            let t = i as i32;
            let len = (blocks * 16) as i32;
            let fade = |v: i32| v * (len - t) / len;
            seed = (seed >> 1) ^ (0xb400 & 0u16.wrapping_sub(seed & 1));
            let noise = i32::from(seed as i16);
            let high = (noise - last) / 2;
            last = noise;
            let w = |k| wave(i * k);
            let v = match id {
                0 => {
                    let p = i.min(128);
                    fade(25 * wave(i * 7 / 8 + 4 * p - p * p / 64))
                }
                1 => {
                    let flam = if t < 240 { (120 - t % 120) * 90 } else { 0 };
                    fade(noise / 2 + fade(11 * w(2)) + high * flam / 32768)
                }
                2 => fade(fade(high)),
                3 => 19 * w(1) + 4 * w(2) + 2 * w(3),
                4 => 16 * w(1) + 6 * w(3) + 4 * w(5) + 2 * w(7),
                5 => 19 * w(1) + 6 * wave(i * 2 + 32),
                6 => 12 * w(1) + 5 * w(2) + 4 * w(3) + 3 * w(4) + 2 * w(5) + w(6),
                7 => 16 * w(1) + 4 * w(2) + 3 * w(5),
                8 => 16 * w(1) + 5 * w(3) + 2 * w(9),
                9 => 14 * w(1) + 7 * wave(2 * i + 32) + 3 * w(6),
                _ => 18 * w(1) + 3 * w(4),
            };
            v.clamp(-30000, 30000) as i16
        });
        out.extend(voice::block(&pcm).0);
    }
    if id < 3 {
        out.extend([1, 0, 0, 0, 0, 0, 0, 0, 0]);
    } else {
        let end = out.len() - 9;
        out[end] |= 3;
    }
    out
}

pub(super) fn bank() -> Result<Vec<u8>, String> {
    let mut bytes = sound::assemble(include_str!("../../../src/audio/night_bus.spcasm"))?;
    if bytes.len() > 512 {
        return Err("Night Bus code crossed sample directory".into());
    }
    bytes.resize(0x2000, 0);
    for (i, offset) in [
        0i16, 8, 14, 18, 20, 18, 14, 8, 0, -8, -14, -18, -20, -18, -14, -8,
    ]
    .into_iter()
    .enumerate()
    {
        let [lo, hi] = offset.to_le_bytes();
        bytes[0x240 + i] = lo;
        bytes[0x250 + i] = hi;
    }
    // Quarter notes open into eighths and sixteenths. Leave a breath before the drop.
    bytes[0x260..0x270].copy_from_slice(&[5, 0, 0, 0, 5, 0, 6, 0, 6, 6, 7, 7, 7, 8, 8, 0]);
    // One bar per record. Bit 0 kick, 1 snare, 2 closed hat.
    // Salt Air breaks the four on the floor with a pair of pushed kicks.
    bytes[0x270..0x280].copy_from_slice(&[1, 0, 4, 1, 2, 0, 5, 0, 1, 2, 4, 1, 2, 2, 6, 0]);
    // Slipstream answers the backbeat with a displaced double snare.
    bytes[0x280..0x290].copy_from_slice(&[5, 4, 0, 1, 6, 0, 2, 2, 4, 1, 5, 0, 2, 4, 1, 0]);
    // Blue Hour leaves room around the swung pickup and ends in silence.
    bytes[0x290..0x2a0].copy_from_slice(&[1, 0, 0, 4, 2, 0, 1, 4, 0, 1, 4, 0, 2, 2, 0, 0]);
    for id in 0..11 {
        let address = (bytes.len() + 512) as u16;
        let p = 0x200 + id * 4;
        bytes[p..p + 4].copy_from_slice(&address.to_le_bytes().repeat(2));
        bytes.extend(sample(id));
    }
    let mut pitch = |index: usize, v: u16| {
        bytes[0x600 + index] = v as u8;
        bytes[0x700 + index] = (v >> 8) as u8;
    };
    for (i, v) in [1024, 1400, 2176, 3456, 1240, 1470, 1700, 2000]
        .into_iter()
        .enumerate()
    {
        pitch(i + 1, v);
    }
    for n in 24..=83 {
        let top = [
            8573, 9083, 9623, 10195, 10801, 11444, 12124, 12845, 13609, 14418, 15276, 16184,
        ][n % 12];
        pitch(n, top >> ((83 - n) / 12));
    }
    for (song, divisor) in DIVISORS.into_iter().enumerate() {
        bytes[0x2f1 + song] = divisor;
        let mut setup = vec![0x5d, 4, 0x0c, 126, 0x1c, 126, 0x2d, 0, 0x3d, 0, 0x4d, 0];
        let patches = [
            [0, 1, 2, 3, 6, 6, 8, 10],
            [0, 1, 2, 4, 7, 10, 9, 7],
            [0, 1, 2, 5, 10, 7, 7, 9],
        ][song];
        let rates = [
            [0, 0, 0, 21, 22, 22, 20, 21],
            [0, 0, 0, 17, 17, 17, 18, 19],
            [0, 0, 0, 19, 18, 18, 19, 21],
        ][song];
        for (v, (l, r)) in [
            (54, 54),
            (41, 41),
            (20, 28),
            (37, 37),
            (28, 12),
            (12, 28),
            (31, 26),
            (10, 17),
        ]
        .into_iter()
        .enumerate()
        {
            let base = v as u8 * 16;
            setup.extend([
                base,
                l,
                base + 1,
                r,
                base + 4,
                patches[v],
                base + 5,
                0x8f,
                base + 6,
                0xe0 | rates[v],
            ]);
        }
        setup.push(255);
        let p = 0x300 + song * 256;
        bytes[p..p + setup.len()].copy_from_slice(&setup);
        for (v, lane) in score(song).iter().enumerate() {
            let p = 0x800 + song * 2048 + v * 256;
            bytes[p..p + 256].copy_from_slice(lane);
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_distinct_openings_and_breaks() {
        for (song, kicks) in [(0, vec![0, 4, 8, 12]), (1, vec![0, 10]), (2, vec![0, 6, 9])] {
            let lanes = score(song);
            let hits: Vec<_> = (0..16).filter(|&i| lanes[0][i] != 0).collect();
            assert_eq!(hits, kicks);
            let start = [8, 4, 10][song] * 16;
            assert!(
                lanes[..4]
                    .iter()
                    .all(|lane| lane[start..start + 16].iter().all(|n| *n == 0))
            );
            assert_ne!(lanes[4][start], 0);
            assert!(lanes[7][192..240].iter().all(|&n| n > 0));
        }
    }

    #[test]
    fn all_scored_pitches_fit_even_at_full_bend() {
        let bank = bank().unwrap();
        for id in 0..3 {
            for (v, lane) in score(id).iter().enumerate() {
                for &note in lane.iter().filter(|&&n| n != 0) {
                    let i = usize::from(note);
                    let pitch = u16::from_le_bytes([bank[0x600 + i], bank[0x700 + i]]);
                    assert!((21..=16363).contains(&pitch));
                    assert_eq!(v < 3, i < 24);
                }
            }
        }
    }
}
