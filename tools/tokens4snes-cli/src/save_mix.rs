//! River Room performance journal and a portable, swung MIDI transcription.
use super::{PAGE, Path, crc16_ccitt, fs, rombuild, sfc};
use crate::afterimage::{glass, score};

pub(super) const MAGIC: &[u8] = b"T4SNES-MIX-1\n";
pub(crate) type Mix = [u8; 65];

fn page(p: &[u8]) -> Option<(u16, Mix)> {
    if p[..2] != [0xd6, 1]
        || p[4..8] != [2, 2, 0, 65]
        || !(1..=3).contains(&p[8])
        || p[73..75] != crc16_ccitt(&p[1..73], 0xffff).to_le_bytes()
    {
        return None;
    }
    Some((u16::from_le_bytes([p[2], p[3]]), p[8..73].try_into().ok()?))
}

pub(crate) fn read(bytes: &[u8]) -> Option<(u16, Mix)> {
    if bytes.len() != 2 * PAGE {
        return None;
    }
    match (page(bytes), page(&bytes[PAGE..])) {
        (Some(a), Some(b)) if a.0.wrapping_add(1) == b.0 => Some(b),
        (Some(a), _) => Some(a),
        (None, b) => b,
    }
}

fn single(mix: &Mix) -> Vec<u8> {
    let mut bytes = vec![0; 2 * PAGE];
    bytes[..8].copy_from_slice(&[0xd6, 1, 1, 0, 2, 2, 0, 65]);
    bytes[8..73].copy_from_slice(mix);
    let crc = crc16_ccitt(&bytes[1..73], 0xffff);
    bytes[73..75].copy_from_slice(&crc.to_le_bytes());
    bytes
}

pub(crate) fn attacks(mix: &Mix, i: usize) -> u8 {
    let mask = if mix[0] == 3 {
        glass(i)
    } else {
        score(i, mix[0] == 2).0
    };
    let solo = (mix[1 + i / 4] >> (2 * (i % 4))) & 3;
    mask & [31, 7, 24, 2][usize::from(solo)]
}

// The piano loop is half as long as the bass period. Retain separate
// channels for the two pianos, including their opposing stereo pans.
fn note(pitch: u16) -> Result<u8, String> {
    match pitch {
        901 => Ok(33),
        954 => Ok(34),
        1072 => Ok(36),
        1203 => Ok(38),
        1351 => Ok(40),
        1431 => Ok(41),
        1608 => Ok(43),
        1804 => Ok(45),
        1802 => Ok(57),
        2143 => Ok(60),
        2406 => Ok(62),
        2859 => Ok(65),
        3211 => Ok(67),
        3604 => Ok(69),
        4286 => Ok(72),
        4812 => Ok(74),
        _ => Err(format!("unmapped River Room pitch {pitch}")),
    }
}

fn event(track: &mut Vec<u8>, wait: &mut u16, data: &[u8]) {
    // A whole set at 32 PPQN takes 2048 ticks, at most two VLQ bytes.
    if *wait >= 128 {
        track.push(128 | (*wait >> 7) as u8);
    }
    track.push((*wait & 127) as u8);
    track.extend(data);
    *wait = 0;
}

fn midi(mix: &Mix) -> Result<Vec<u8>, String> {
    let mut track = vec![
        0, 0xff, 0x51, 3, 0x09, 0x27, 0xc0, 0, 0xc0, 33, 0, 0xc1, 4, 0, 0xc2, 4, 0, 0xb1, 10, 88,
        0, 0xb2, 10, 22,
    ];
    let mut wait = 0;
    for i in 0..256 {
        let mask = attacks(mix, i);
        let (_, bass, keys) = score(i, false);
        let notes = [
            (9, 36, 100),
            (0, note(bass)?, 86),
            (9, 42, 60),
            (1, note(keys)?, 82),
            (2, note(score(i.saturating_sub(3), false).2)?, 48),
        ];
        for on in [true, false] {
            for (v, (ch, key, velocity)) in notes.iter().copied().enumerate() {
                if mask & (1 << v) != 0 {
                    event(
                        &mut track,
                        &mut wait,
                        &[0x90 | ch, key, if on { velocity } else { 0 }],
                    );
                }
            }
            wait += if on {
                6
            } else if i % 2 == 0 {
                3
            } else {
                1
            };
        }
    }
    event(&mut track, &mut wait, &[0xff, 0x2f, 0]);
    let mut out = b"MThd\0\0\0\x06\0\0\0\x01\0\x20MTrk".to_vec();
    out.extend((track.len() as u32).to_be_bytes());
    out.extend(track);
    Ok(out)
}

pub(super) fn export(
    bytes: &[u8],
    dir: &Path,
    generation: u16,
    mix: &Mix,
) -> Result<String, String> {
    let song = midi(mix)?;
    fs::create_dir(dir).map_err(|e| format!("create new directory {}: {e}", dir.display()))?;
    let write = |name: &str, data: &[u8]| rombuild::publish_file(&dir.join(name), data, false);
    write("mix.mid", &song)?;
    write("mix.srm", &single(mix))?;
    write(
        "mix.t4s",
        &[MAGIC, &sfc::sha256_bytes(bytes), bytes].concat(),
    )?;
    Ok(format!(
        "River Room mix {generation}. Share mix.mid or mix.srm. Keep the full journal mix.t4s private."
    ))
}

pub(super) fn import(archive: &[u8], out: &Path) -> Result<String, String> {
    if archive.len() != MAGIC.len() + 32 + 2 * PAGE {
        return Err("invalid mix archive length".into());
    }
    let (digest, bytes) = archive[MAGIC.len()..].split_at(32);
    if digest != sfc::sha256_bytes(bytes)
        || read(bytes).is_none()
        || super::gallery(bytes).is_ok()
        || super::reply::read(bytes).is_some()
    {
        return Err("invalid mix archive".into());
    }
    rombuild::publish_file(out, bytes, false)?;
    Ok(format!(
        "restored River Room battery SHA-256 {}",
        sfc::sha256_hex(bytes)
    ))
}

pub(crate) fn round_trip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let work = crate::scratch::Scratch::new("river-mix")?;
    let dir = work.path().join("mix");
    super::export(bytes, &dir)?;
    let out = work.path().join("restored.srm");
    super::import(
        &sfc::read_capped(&dir.join("mix.t4s"), super::BACKUP)?,
        &out,
    )?;
    if sfc::read_capped(&out, 2 * PAGE)? != bytes {
        return Err("mix archive lost battery bytes".into());
    }
    sfc::read_capped(&dir.join("mix.srm"), 2 * PAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(page: &mut [u8], generation: u16) {
        page[2..4].copy_from_slice(&generation.to_le_bytes());
        let crc = crc16_ccitt(&page[1..73], 0xffff);
        page[73..75].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn prefer_the_next_generation_and_reject_damaged_or_foreign_records() {
        let mut mix = [0; 65];
        mix[0] = 3;
        let mut save = single(&mix);
        save.copy_within(0..PAGE, PAGE);
        seal(&mut save, u16::MAX);
        let mut next = mix;
        next[1] = 0xe4;
        save[PAGE + 9] = next[1];
        seal(&mut save[PAGE..], 0);
        assert_eq!(read(&save), Some((0, next)));
        for i in 0..75 {
            let mut torn = save.clone();
            torn[PAGE + i] ^= 1;
            assert_eq!(read(&torn), Some((u16::MAX, mix)));
        }
        for (at, value) in [(1, 2), (4, 1), (5, 1), (6, 1), (7, 64), (8, 4), (8, 0)] {
            let mut wrong = single(&mix);
            wrong[at] = value;
            seal(&mut wrong, 1);
            assert!(read(&wrong).is_none());
        }
        let mut stale = save;
        seal(&mut stale[PAGE..], 2);
        assert_eq!(read(&stale), Some((u16::MAX, mix)));
        assert!(read(&stale[1..]).is_none());
    }

    #[test]
    fn a_mix_backup_checks_integrity_and_does_not_replace_a_file() {
        let mut mix = [0x55; 65];
        mix[0] = 1;
        let bytes = single(&mix);
        let mut archive = [MAGIC, &sfc::sha256_bytes(&bytes), &bytes].concat();
        let dir = crate::scratch::Scratch::new("mix-test").unwrap();
        let path = dir.path().join("take.srm");
        archive[MAGIC.len()] ^= 1;
        assert!(super::super::import(&archive, &path).is_err());
        assert!(!path.exists());
        archive[MAGIC.len()] ^= 1;
        fs::write(&path, b"keep").unwrap();
        assert!(super::super::import(&archive, &path).is_err());
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }

    #[test]
    fn midi_preserves_the_swing_grid_and_every_channel_attack() {
        for take in 1..=3 {
            let mut mix = [0; 65];
            mix[0] = take;
            mix[9..15].fill(0xff);
            mix[40..44].fill(0xe4);
            let file = midi(&mix).unwrap();
            assert_eq!(&file[..4], b"MThd");
            assert_eq!(&file[12..14], &[0, 32]);
            assert_eq!(
                u32::from_be_bytes(file[18..22].try_into().unwrap()) as usize,
                file.len() - 22
            );
            let mut events = file[22..].iter().copied();
            let mut tick = 0usize;
            let mut notes = [0; 256];
            loop {
                let mut delta = 0;
                loop {
                    let b = events.next().unwrap();
                    delta = delta * 128 + usize::from(b & 127);
                    if b < 128 {
                        break;
                    }
                }
                tick += delta;
                let kind = events.next().unwrap();
                let a = events.next().unwrap();
                match kind {
                    0xff if a == 0x2f => {
                        assert_eq!(events.next(), Some(0));
                        break;
                    }
                    0xff => {
                        assert_eq!(a, 0x51);
                        assert_eq!(events.by_ref().take(4).collect::<Vec<_>>(), [3, 9, 39, 192]);
                    }
                    0xc0..=0xc2 => (),
                    0xb1 | 0xb2 => {
                        events.next().unwrap();
                    }
                    0x90..=0x99 => {
                        let velocity = events.next().unwrap();
                        if velocity == 0 {
                            continue;
                        }
                        assert!(matches!(tick % 16, 0 | 9));
                        let i = tick / 16 * 2 + usize::from(tick % 16 == 9);
                        let bit = match (kind, a) {
                            (0x99, 36) => 1,
                            (0x90, 33..=45) => 2,
                            (0x99, 42) => 4,
                            (0x91, 57..=74) => 8,
                            (0x92, 57..=74) => 16,
                            _ => panic!("bad MIDI note"),
                        };
                        assert_eq!(notes[i] & bit, 0);
                        notes[i] |= bit;
                    }
                    _ => panic!("bad MIDI status"),
                }
            }
            assert!(events.next().is_none());
            assert_eq!(tick, 2048);
            for (i, mask) in notes.into_iter().enumerate() {
                assert_eq!(mask, attacks(&mix, i));
            }
        }
    }
}
