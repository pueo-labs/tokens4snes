//! Decode one Jam reply, without copying other SRAM into the share files.
use super::{PAGE, Path, crc16_ccitt, fs, rombuild, sfc};

pub(super) const MAGIC: &[u8] = b"T4SNES-REPLY-1\n";

fn page(p: &[u8]) -> Option<(u16, [u8; 16])> {
    if p[..2] != [0xd5, 1]
        || p[4..8] != [2, 1, 0, 16]
        || p[24..26] != crc16_ccitt(&p[1..24], 0xffff).to_le_bytes()
    {
        return None;
    }
    let notes: [u8; 16] = p[8..24].try_into().ok()?;
    if notes.iter().any(|&v| v > 3) || notes == [0; 16] {
        return None;
    }
    Some((u16::from_le_bytes([p[2], p[3]]), notes))
}
pub(crate) fn read(bytes: &[u8]) -> Option<(u16, [u8; 16])> {
    if bytes.len() != 2 * PAGE {
        return None;
    }
    match (page(bytes), page(&bytes[PAGE..])) {
        (Some(a), Some(b)) if a.0.wrapping_add(1) == b.0 => Some(b),
        (Some(a), _) => Some(a),
        (None, b) => b,
    }
}
fn single(generation: u16, notes: [u8; 16]) -> Vec<u8> {
    let mut out = vec![0; 2 * PAGE];
    out[..8].copy_from_slice(&[
        0xd5,
        1,
        generation as u8,
        (generation >> 8) as u8,
        2,
        1,
        0,
        16,
    ]);
    out[8..24].copy_from_slice(&notes);
    let crc = crc16_ccitt(&out[1..24], 0xffff);
    out[24..26].copy_from_slice(&crc.to_le_bytes());
    out
}

fn delta(track: &mut Vec<u8>, ticks: u16) {
    // One bar at 96 PPQN is at most 384 ticks.
    if ticks >= 128 {
        track.push(0x80 | (ticks >> 7) as u8);
    }
    track.push(ticks as u8 & 127);
}
fn midi(notes: [u8; 16]) -> Vec<u8> {
    let mut track = vec![0, 0xff, 0x51, 3, 7, 0xa1, 0x20, 0, 0xc0, 71];
    let mut wait = 0;
    for n in notes {
        if n == 0 {
            wait += 24;
            continue;
        }
        // Nearest equal-tempered notes for the three reply pitches.
        let key = [0, 71, 66, 62][usize::from(n)];
        delta(&mut track, wait);
        track.extend([0x90, key, 96, 12, 0x80, key, 0]);
        wait = 12;
    }
    delta(&mut track, wait);
    track.extend([0xff, 0x2f, 0]);
    let mut file = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
    file.extend((track.len() as u32).to_be_bytes());
    file.extend(track);
    file
}

pub(super) fn export(
    bytes: &[u8],
    dir: &Path,
    generation: u16,
    notes: [u8; 16],
) -> Result<String, String> {
    fs::create_dir(dir).map_err(|e| format!("create new directory {}: {e}", dir.display()))?;
    let write = |name: &str, data: &[u8]| rombuild::publish_file(&dir.join(name), data, false);
    write("reply.mid", &midi(notes))?;
    write("reply.srm", &single(1, notes))?;
    write(
        "reply.t4s",
        &[MAGIC, &sfc::sha256_bytes(bytes), bytes].concat(),
    )?;
    Ok(format!(
        "Pilot reply {generation}. Share reply.mid or reply.srm. The private reply.t4s includes both pages."
    ))
}
pub(super) fn import(archive: &[u8], out: &Path) -> Result<String, String> {
    if archive.len() != MAGIC.len() + 32 + 2 * PAGE {
        return Err("invalid reply archive length".into());
    }
    let (digest, bytes) = archive[MAGIC.len()..].split_at(32);
    if digest != sfc::sha256_bytes(bytes)
        || read(bytes).is_none()
        || super::gallery(bytes).is_ok()
        || super::mix::read(bytes).is_some()
    {
        return Err("invalid reply archive".into());
    }
    rombuild::publish_file(out, bytes, false)?;
    Ok(format!(
        "restored Jam battery SHA-256 {}",
        sfc::sha256_hex(bytes)
    ))
}

pub(crate) fn round_trip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let work = crate::scratch::Scratch::new("jam-reply")?;
    let dir = work.path().join("jam");
    super::export(bytes, &dir)?;
    let out = work.path().join("restored.srm");
    super::import(
        &sfc::read_capped(&dir.join("reply.t4s"), super::BACKUP)?,
        &out,
    )?;
    if sfc::read_capped(&out, 2 * PAGE)? != bytes {
        return Err("Jam backup differs from SRAM".into());
    }
    sfc::read_capped(&dir.join("reply.srm"), 2 * PAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_rests_and_note_order() {
        let mut notes = [0; 16];
        notes[8..11].copy_from_slice(&[1, 2, 3]);
        let file = midi(notes);
        assert_eq!(
            &file[22 + 10..],
            &[
                0x81, 64, 0x90, 71, 96, 12, 0x80, 71, 0, 12, 0x90, 66, 96, 12, 0x80, 66, 0, 12,
                0x90, 62, 96, 12, 0x80, 62, 0, 0x81, 4, 0xff, 0x2f, 0
            ]
        );
        assert_eq!(
            u32::from_be_bytes(file[18..22].try_into().unwrap()) as usize,
            file.len() - 22
        );
    }
    #[test]
    fn journal_wrap_bounds_and_privacy() {
        let mut battery = single(65535, [1; 16]);
        battery[PAGE..].copy_from_slice(&single(0, [2; 16])[..PAGE]);
        assert_eq!(read(&battery), Some((0, [2; 16])));
        battery[511] = 99;
        assert_eq!(round_trip(&battery).unwrap(), single(1, [2; 16]));
        for bad in [[0; 16], [4; 16]] {
            assert_eq!(read(&single(1, bad)), None);
        }
        for at in 0..26 {
            let mut corrupt = battery.clone();
            corrupt[PAGE + at] ^= 1;
            assert_eq!(read(&corrupt), Some((65535, [1; 16])));
        }
    }
}
