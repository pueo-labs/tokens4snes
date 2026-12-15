//! Postcard Harbor battery journal. Mirror gallery_read and gallery_init in
//! src/picture_gallery.inc, including the asymmetric sequence tie break.
use crate::{emu, picture::INKS, ref_model::crc16_ccitt, rombuild, sfc};
use std::{fs, path::Path};

#[path = "save_mix.rs"]
pub(crate) mod mix;
#[path = "save_reply.rs"]
pub(crate) mod reply;
const PAGE: usize = 1024;
const CARD: usize = 258;
const CRC: usize = 5 + 3 * CARD;
const MAGIC: &[u8] = b"T4SNES-PICTURE-1\n";
const BACKUP: usize = MAGIC.len() + 32 + 2 * PAGE;

fn page(bytes: &[u8]) -> Option<(u16, &[[u8; CARD]])> {
    let count = usize::from(bytes[4]);
    if bytes[..2] != [0xa7, 1]
        || !(1..=3).contains(&count)
        || bytes[CRC..CRC + 2] != crc16_ccitt(&bytes[1..CRC], 0xffff).to_le_bytes()
    {
        return None;
    }
    let cards = bytes[5..5 + count * CARD].as_chunks::<CARD>().0;
    if cards
        .iter()
        .any(|c| !(1..=64).contains(&c[0]) || c[1] > 1 || c[66..].iter().any(|&v| v > 3))
    {
        return None;
    }
    Some((u16::from_le_bytes([bytes[2], bytes[3]]), cards))
}

fn gallery(bytes: &[u8]) -> Result<(u16, &[[u8; CARD]]), String> {
    if bytes.len() != 2 * PAGE {
        return Err("expected a 2048-byte Postcard Harbor battery".into());
    }
    match (page(&bytes[..PAGE]), page(&bytes[PAGE..])) {
        (Some(a), Some(b)) if a.0.wrapping_add(1) == b.0 => Ok(b),
        (Some(a), _) => Ok(a),
        (None, Some(b)) => Ok(b),
        _ => Err("neither page has a complete Postcard Harbor gallery".into()),
    }
}

// A shareable battery must contain no other cards, caption padding or journal history.
fn single(card: &[u8; CARD]) -> Vec<u8> {
    let mut bytes = vec![0; 2 * PAGE];
    bytes[..5].copy_from_slice(&[0xa7, 1, 1, 0, 1]);
    let end = 2 + usize::from(card[0]);
    bytes[5..5 + end].copy_from_slice(&card[..end]);
    bytes[71..5 + CARD].copy_from_slice(&card[66..]);
    let crc = crc16_ccitt(&bytes[1..CRC], 0xffff);
    bytes[CRC..CRC + 2].copy_from_slice(&crc.to_le_bytes());
    bytes
}

fn print(card: &[u8; CARD]) -> emu::RgbImage {
    let palette = INKS[usize::from(card[1])]
        .map(|color| [0, 5, 10].map(|shift| (((color >> shift) & 31) * 255 / 31) as u8));
    let mut rgb = Vec::with_capacity(256 * 192);
    for row in card[66..].as_chunks::<16>().0 {
        for _ in 0..16 {
            for &ink in row {
                rgb.extend([palette[usize::from(ink)]; 16]);
            }
        }
    }
    emu::RgbImage {
        width: 256,
        height: 192,
        rgb,
    }
}

fn export(bytes: &[u8], dir: &Path) -> Result<String, String> {
    if crate::save_slots::is_valid_sram_len(bytes.len())
        && crate::save_slots::read_journal(bytes).is_some()
    {
        return crate::save_slots::export(bytes, dir);
    }
    if let Some((generation, take)) = mix::read(bytes) {
        if gallery(bytes).is_ok() || reply::read(bytes).is_some() {
            return Err("ambiguous mixed battery formats".into());
        }
        return mix::export(bytes, dir, generation, &take);
    }
    if let Some((generation, notes)) = reply::read(bytes) {
        if gallery(bytes).is_ok() {
            return Err("ambiguous mixed battery formats".into());
        }
        return reply::export(bytes, dir, generation, notes);
    }
    let (generation, cards) = gallery(bytes)?;
    fs::create_dir(dir).map_err(|e| format!("create new directory {}: {e}", dir.display()))?;
    let write = |name: &str, data: &[u8]| rombuild::publish_file(&dir.join(name), data, false);
    for (i, card) in cards.iter().enumerate() {
        let stem = format!("card-{}", i + 1);
        let text = &card[2..2 + usize::from(card[0])];
        write(&format!("{stem}.txt"), text)?;
        write(&format!("{stem}.png"), &emu::encode_png(&print(card))?)?;
        write(&format!("{stem}.srm"), &single(card))?;
    }
    let archive = [MAGIC, &sfc::sha256_bytes(bytes), bytes].concat();
    write("gallery.t4s", &archive)?;
    Ok(format!(
        "generation {generation}, {} postcards newest first. Keep gallery.t4s private. It includes both journal pages.",
        cards.len()
    ))
}

fn import(archive: &[u8], out: &Path) -> Result<String, String> {
    if archive.starts_with(crate::save_slots::ARCHIVE_MAGIC)
        || (crate::save_slots::is_valid_sram_len(archive.len())
            && crate::save_slots::read_journal(archive).is_some())
    {
        return crate::save_slots::import(archive, out);
    }
    if archive.starts_with(mix::MAGIC) {
        return mix::import(archive, out);
    }
    if archive.starts_with(reply::MAGIC) {
        return reply::import(archive, out);
    }
    if archive.len() != BACKUP || !archive.starts_with(MAGIC) {
        return Err("invalid Postcard Harbor archive header or length".into());
    }
    let (digest, bytes) = archive[MAGIC.len()..].split_at(32);
    if digest != sfc::sha256_bytes(bytes) {
        return Err("archive SHA-256 mismatch".into());
    }
    let (generation, _) = gallery(bytes)?;
    if reply::read(bytes).is_some() || mix::read(bytes).is_some() {
        return Err("ambiguous mixed battery formats".into());
    }
    rombuild::publish_file(out, bytes, false)?;
    Ok(format!(
        "restored generation {generation}, battery SHA-256 {}",
        sfc::sha256_hex(bytes)
    ))
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let usage = "saves export <battery.srm> <new-directory> or saves import <backup.t4s|share.srm> <new.srm>";
    let args: Vec<_> = args
        .iter()
        .filter(|s| s.as_str() != "--json")
        .map(String::as_str)
        .collect();
    match args.as_slice() {
        ["save" | "saves", "export", input, dir] => export(
            &sfc::read_capped(Path::new(input), crate::save_slots::SRAM_32K)?,
            Path::new(dir),
        ),
        ["save" | "saves", "import", input, out] => import(
            &sfc::read_capped(
                Path::new(input),
                crate::save_slots::ARCHIVE_MAGIC.len() + 32 + 4 + crate::save_slots::SRAM_32K,
            )?,
            Path::new(out),
        ),
        _ => Err(usage.into()),
    }
}

// The cartridge check independently validates the captions, status and cells.
// Compare the exported artwork to the actual viewport, without the two text bands.
pub(crate) fn compare(bytes: &[u8], index: usize, frame: &emu::RgbImage) -> Result<(), String> {
    let (_, cards) = gallery(bytes)?;
    let card = cards.get(index).ok_or("missing exported postcard")?;
    if (frame.width, frame.height) != (256, 224) {
        return Err("unexpected gallery frame size".into());
    }
    let view = frame
        .rgb
        .get(16 * 256..208 * 256)
        .ok_or("incomplete gallery frame")?;
    for (at, (rgb, actual)) in print(card).rgb.iter().zip(view).enumerate() {
        if rgb.iter().zip(actual).any(|(a, b)| a.abs_diff(*b) > 8) {
            return Err(format!(
                "postcard {} differs at {},{}",
                index + 1,
                at % 256,
                at / 256
            ));
        }
    }
    Ok(())
}

pub(crate) fn round_trip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let work = crate::scratch::Scratch::new("postcards")?;
    let dir = work.path().join("cards");
    export(bytes, &dir)?;
    let out = work.path().join("restored.srm");
    import(&sfc::read_capped(&dir.join("gallery.t4s"), BACKUP)?, &out)?;
    if sfc::read_capped(&out, 2 * PAGE)? != bytes {
        return Err("restored gallery differs from native SRAM".into());
    }
    sfc::read_capped(&dir.join("card-2.srm"), 2 * PAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn seal(bytes: &mut [u8]) {
        let crc = crc16_ccitt(&bytes[1..CRC], 0xffff);
        bytes[CRC..CRC + 2].copy_from_slice(&crc.to_le_bytes());
    }
    fn fixture() -> Vec<u8> {
        let mut card = [0; CARD];
        card[0] = 1;
        card[2] = b'A';
        card[66] = 3;
        let mut bytes = single(&card);
        bytes[2..4].copy_from_slice(&u16::MAX.to_le_bytes());
        seal(&mut bytes);
        bytes.copy_within(0..PAGE, PAGE);
        bytes[PAGE + 2..PAGE + 4].fill(0);
        bytes[PAGE + 7] = b'B';
        seal(&mut bytes[PAGE..]);
        bytes
    }
    #[test]
    fn selection_matches_native_rollover_and_invalid_fields() {
        let bytes = fixture();
        assert_eq!(gallery(&bytes).unwrap().0, 0);
        for (offset, value) in [
            (0, 0),
            (1, 2),
            (4, 0),
            (4, 4),
            (5, 0),
            (5, 65),
            (6, 2),
            (71, 4),
            (2, 7),
        ] {
            let mut bad = bytes.clone();
            bad[PAGE + offset] = value;
            seal(&mut bad[PAGE..]);
            assert_eq!(gallery(&bad).unwrap().0, u16::MAX, "offset {offset}");
        }
        assert!(gallery(&bytes[..2047]).is_err());
        assert!(gallery(&[0; 2048]).is_err());
    }
    #[test]
    fn portable_card_removes_unused_bytes_and_archive_preserves_them() {
        let work = crate::scratch::Scratch::new("export-test").unwrap();
        let dir = work.path().join("gallery");
        let mut bytes = fixture();
        bytes[PAGE + 8..PAGE + 14].copy_from_slice(b"SECRET");
        bytes[PAGE + 5 + CARD..PAGE + CRC].fill(42);
        bytes[PAGE - 1] = 91;
        seal(&mut bytes[PAGE..]);
        export(&bytes, &dir).unwrap();
        assert!(export(&bytes, &dir).is_err());
        let shared = fs::read(dir.join("card-1.srm")).unwrap();
        assert_eq!(gallery(&shared).unwrap().1[0][2], b'B');
        assert!(shared[8..71].iter().all(|v| *v == 0));
        assert!(shared[5 + CARD..CRC].iter().all(|v| *v == 0));
        assert!(shared[CRC + 2..].iter().all(|v| *v == 0));
        assert_eq!(fs::read(dir.join("card-1.txt")).unwrap(), b"B");
        let image = fs::read(dir.join("card-1.png")).unwrap();
        assert_eq!(&image[16..24], &[0, 0, 1, 0, 0, 0, 0, 192]);
        let out = work.path().join("new.srm");
        let mut archive = fs::read(dir.join("gallery.t4s")).unwrap();
        archive[BACKUP - 1] ^= 1;
        assert!(import(&archive, &out).is_err());
        assert!(!out.exists());
        archive[BACKUP - 1] ^= 1;
        import(&archive, &out).unwrap();
        assert!(import(&archive, &out).is_err());
        assert_eq!(fs::read(out).unwrap(), bytes);
    }
}
