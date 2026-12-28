//! Inspect only the newest committed filing. Staged or stale ring entries do not count.
use super::Language;
use crate::{
    convert, emu,
    projection::{NIGHT_PROMPT, NIGHT_TOKENS, night_image},
    receipt::read,
    ref_model::{IntTransformer, Tokenizer, crc16_ccitt},
    scratch::Scratch,
    sfc,
};
use std::path::Path;

const SAVE_BYTES: usize = 32768;

struct Broadcast {
    generation: u16,
    filing: u16,
    seed: u16,
    ids: Vec<usize>,
}

impl Broadcast {
    fn compare(&self, expected: &[usize]) -> Result<(), String> {
        if self.ids != expected {
            return Err(format!(
                "saved IDs {:?} differ from reference {expected:?}",
                self.ids
            ));
        }
        Ok(())
    }
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

struct Filing {
    generation: u16,
    count: u16,
    entries: u16,
}

fn journal(slot: &[u8]) -> Result<Filing, String> {
    if word(slot, 0) != 0x4c4e
        || !(1..=4).contains(&word(slot, 4))
        || word(slot, 6) > 255
        || [2, 4, 6]
            .iter()
            .any(|&i| word(slot, i) != !word(slot, i + 6))
    {
        return Err("invalid or torn Midnight filing".into());
    }
    Ok(Filing {
        generation: word(slot, 2),
        count: word(slot, 4),
        entries: word(slot, 6),
    })
}

pub(crate) fn check_replay(save: &[u8], expected: &[usize]) -> Result<(), String> {
    parse(save, expected.len())?.compare(expected)
}

fn latest(save: &[u8]) -> Result<Broadcast, String> {
    parse(save, NIGHT_TOKENS)
}

// The synthetic cartridge has a shorter, fixed script. The expected length
// comes from the replay, never from the untrusted battery file.
fn parse(save: &[u8], expected_len: usize) -> Result<Broadcast, String> {
    if save.len() != SAVE_BYTES {
        return Err("expected 32768 SRAM bytes".into());
    }
    // The game may recover an older filing after a torn write. A receipt instead
    // requires an unambiguous pair, or the first filing and a blank second slot.
    let a = journal(&save[..16])?;
    let slot = &save[16..32];
    let newest = if a.generation == 1 && a.count == 1 && (slot == [0xff; 16] || slot == [0; 16]) {
        a
    } else {
        let b = journal(slot)?;
        let (older, newer) = if b.generation == a.generation.wrapping_add(1) {
            (a, b)
        } else if a.generation == b.generation.wrapping_add(1) {
            (b, a)
        } else {
            return Err("ambiguous Midnight filing generations".into());
        };
        if newer.count != (older.count + 1).min(4) || newer.entries >> 2 != older.entries & 63 {
            return Err("inconsistent Midnight filing history".into());
        }
        newer
    };
    let generation = newest.generation;
    let filing = newest.entries & 3;
    let offset = 32 + 32 * usize::from(generation & 7);
    let record = &save[offset..offset + 32];
    if word(record, 0) != 0x5242 || word(record, 4) != generation || word(record, 6) != filing {
        return Err("no committed broadcast matching the newest filing".into());
    }
    if word(record, 28) != crc16_ccitt(&record[2..28], 0xffff) {
        return Err("broadcast CRC mismatch".into());
    }
    let seed = word(record, 8);
    let phase = seed ^ 0xace1;
    match (word(record, 2), filing & 1) {
        (1, 0) if seed == 0 => (),
        (2, 1) if phase >> 8 == phase & 255 && phase & 255 < 128 => (),
        _ => return Err("invalid broadcast format, clue or tuning seed".into()),
    }
    if !(1..=NIGHT_TOKENS).contains(&expected_len) || usize::from(word(record, 10)) != expected_len
    {
        return Err(format!("expected {expected_len} broadcast IDs"));
    }
    let ids: Vec<_> = (0..expected_len)
        .map(|i| usize::from(word(record, 12 + i * 2)))
        .collect();
    if ids.iter().any(|&id| id >= 512) || record[12 + 2 * expected_len..28].iter().any(|&b| b != 0)
    {
        return Err("invalid tok512 ID or broadcast padding".into());
    }
    Ok(Broadcast {
        generation,
        filing,
        seed,
        ids,
    })
}

fn replay(repo: &Path, mut seed: u16) -> Result<Vec<usize>, String> {
    let scratch = Scratch::new("midnight-receipt")?;
    convert::convert_stock(
        &repo.join("models/stories260K.bin"),
        &repo.join("models/tok512.bin"),
        scratch.path(),
        false,
        false,
    )?;
    let tok = Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let prompt = tok.encode(NIGHT_PROMPT, true, false);
    let mut model = IntTransformer::load(scratch.path())?;
    let (mut logits, _) = crate::tools::prefill(&mut model, &prompt)?;
    let top_k = if seed == 0 { 1 } else { 2 };
    let mut ids = Vec::new();
    for i in 0..NIGHT_TOKENS {
        let (id, next) = model.sample_next(&logits, top_k, 16, seed, &[], false);
        ids.push(id);
        seed = next;
        if i + 1 < NIGHT_TOKENS {
            logits = model.forward(id, prompt.len() + i);
        }
    }
    Ok(ids)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let usage = "expected midnight-receipt --rom <live.sfc> --sram <copy.srm> [--language en|ja] [--fastrom]";
    let [r, rom, s, battery, options @ ..] = args else {
        return Err(usage.into());
    };
    let mut rest = options;
    if let [flag, _, tail @ ..] = rest
        && flag == "--language"
    {
        Language::parse(rest)?;
        rest = tail;
    }
    if r != "--rom"
        || s != "--sram"
        || !(rest.is_empty() || matches!(rest,[flag] if flag=="--fastrom"))
    {
        return Err(usage.into());
    }
    let expected = night_image(repo, options)?;
    let digest = sfc::sha256_hex(&expected);
    if read(rom, expected.len())? != expected {
        return Err(format!("wrong Midnight ROM, expected SHA-256 {digest}"));
    }
    let save = read(battery, SAVE_BYTES)?;
    let record = latest(&save)?;
    let ids = replay(repo, record.seed)?;
    record.compare(&ids)?;
    Ok(format!(
        "Midnight receipt matches reference. ROM SHA-256 {digest}, SRAM SHA-256 {}, generation {}, filing {}, seed {:04x}, IDs {ids:?}. Origin unverified.",
        sfc::sha256_hex(&save),
        record.generation,
        record.filing,
        record.seed
    ))
}

// Exercise the native writer on both cores without requiring model files.
// This fixture supplies the IDs. It does not run inference.
pub(super) fn check_writer(repo: &Path, core: &Path, language: Language) -> Result<(), String> {
    let mut rom = super::scene_image(repo, None, language, &["CUT_LOG", "CUT_AIR"])?;
    let marker = b"MIDNIGHT-CUT-AIR\0";
    let start = rom
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or("missing broadcast fixture")?
        + marker.len();
    let ids = [278, 277, 418, 297, 414, 293, 411, 426];
    for (i, value) in std::iter::once(ids.len()).chain(ids).enumerate() {
        rom[start + 2 * i..start + 2 * i + 2].copy_from_slice(&(value as u16).to_le_bytes());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    let mut save = vec![0xff; SAVE_BYTES];
    emu::drive_battery(
        core,
        &rom,
        125,
        super::filing_buttons::<false, false, false>,
        &mut save,
    )?;
    latest(&save)?.compare(&ids)
}
#[cfg(test)]
mod tests {
    use super::*;

    const GREEDY: [usize; 8] = [278, 277, 418, 297, 414, 293, 411, 426];

    fn put(data: &mut [u8], offset: usize, value: u16) {
        data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn slot(data: &mut [u8], generation: u16, filing: u16) {
        for (i, value) in [0x4c4e, generation, 1, filing, !generation, !1, !filing]
            .into_iter()
            .enumerate()
        {
            put(data, i * 2, value);
        }
    }
    fn sign(record: &mut [u8]) {
        let crc = crc16_ccitt(&record[2..28], 0xffff);
        put(record, 28, crc);
    }
    fn first(filing: u16, seed: u16) -> Vec<u8> {
        let mut save = vec![255; SAVE_BYTES];
        slot(&mut save, 1, filing);
        let record = &mut save[64..96];
        for (i, value) in [0x5242, if seed == 0 { 1 } else { 2 }, 1, filing, seed, 8]
            .into_iter()
            .enumerate()
        {
            put(record, i * 2, value);
        }
        for (i, id) in GREEDY.into_iter().enumerate() {
            put(record, 12 + i * 2, id as u16)
        }
        sign(record);
        save
    }

    #[test]
    fn rejects_corrupt_journals_and_resigned_invalid_records() {
        let good = first(0, 0);
        latest(&good).unwrap().compare(&GREEDY).unwrap();
        assert!(latest(&good[..96]).is_err());
        for i in (0..14).chain(64..94) {
            let mut save = good.clone();
            save[i] ^= 1;
            assert!(latest(&save).is_err(), "accepted damage at {i}");
        }
        for (offset, value) in [
            (2, 3),
            (4, 9),
            (6, 2),
            (8, 1),
            (10, 0),
            (10, 7),
            (10, 9),
            (12, 512),
        ] {
            let mut save = good.clone();
            put(&mut save, 64 + offset, value);
            sign(&mut save[64..]);
            assert!(latest(&save).is_err(), "accepted word at {offset}");
        }
        let mut wrong_id = good.clone();
        put(&mut wrong_id, 76, 300);
        sign(&mut wrong_id[64..]);
        assert!(latest(&wrong_id).unwrap().compare(&GREEDY).is_err());
        assert!(latest(&first(0, 0xace1)).is_err());
        assert!(latest(&first(1, 0)).is_err());
        assert!(latest(&first(1, 0xace0)).is_err());
        assert!(latest(&first(1, 0xace1 ^ 0x8080)).is_err());
        for phase in 0..128 {
            let seed = 0xace1 ^ (phase * 257);
            assert_eq!(latest(&first(3, seed)).unwrap().seed, seed);
        }
    }

    #[test]
    fn synthetic_budget_never_relaxes_the_stock_check() {
        let mut save = first(0, 0);
        put(&mut save, 74, 4);
        sign(&mut save[64..]);
        assert!(parse(&save, 4).is_err());
        save[84..92].fill(0);
        sign(&mut save[64..]);
        check_replay(&save, &GREEDY[..4]).unwrap();
        assert!(latest(&save).is_err());
        assert!(parse(&save, 9).is_err());
    }

    #[test]
    fn newest_filing_wins_even_at_wrap_and_never_searches_older_broadcasts() {
        let mut save = first(2, 0);
        slot(&mut save[16..], 2, 10);
        put(&mut save, 20, 2);
        put(&mut save, 26, !2);
        assert!(
            latest(&save)
                .err()
                .unwrap()
                .contains("no committed broadcast")
        );
        slot(&mut save[16..], 0, 2);
        assert!(latest(&save).is_err());
        slot(&mut save, 1, 10);
        put(&mut save, 4, 2);
        put(&mut save, 10, !2);
        assert_eq!(latest(&save).unwrap().generation, 1);
        slot(&mut save[16..], 7, 2);
        assert!(latest(&save).is_err());
        slot(&mut save, 65535, 2);
        slot(&mut save[16..], 0, 10);
        put(&mut save, 20, 2);
        put(&mut save, 26, !2);
        save.copy_within(64..96, 32);
        put(&mut save, 36, 0);
        sign(&mut save[32..]);
        assert_eq!(latest(&save).unwrap().generation, 0);
    }

    #[test]
    fn check_offline_files_against_the_pinned_reference_when_present() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(run(&repo, &[]).is_err());
        let tmp = Scratch::new("test-receipt").unwrap();
        let rom = tmp.path().join("live.sfc");
        let save = tmp.path().join("copy.srm");
        let args = [
            "--rom".to_owned(),
            rom.display().to_string(),
            "--sram".into(),
            save.display().to_string(),
        ];
        let mut extra = args.to_vec();
        extra.push("--model".into());
        assert!(run(&repo, &extra).is_err());
        let model = repo.join("models/stories260K.bin");
        let tok = repo.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        assert_eq!(replay(&repo, 0).unwrap(), GREEDY);
        assert_eq!(replay(&repo, 0xc984).unwrap(), GREEDY);
        let mut image = night_image(&repo, &[]).unwrap();
        std::fs::write(&rom, &image).unwrap();
        for (filing, seed) in [(0, 0), (3, 0xc984)] {
            std::fs::write(&save, first(filing, seed)).unwrap();
            assert!(run(&repo, &args).unwrap().contains("matches reference"));
        }
        // Phase zero produces a different line. A verifier which always
        // chooses greedy would incorrectly accept this CRC-valid record.
        std::fs::write(&save, first(1, 0xace1)).unwrap();
        assert!(
            run(&repo, &args)
                .unwrap_err()
                .contains("differ from reference")
        );
        let mut alt = args.to_vec();
        alt.extend(["--language".into(), "ja".into(), "--fastrom".into()]);
        let fast = night_image(&repo, &alt[4..]).unwrap();
        std::fs::write(&rom, fast).unwrap();
        // Recorded by Snes9x and Mesen-S at tuning frame 55.
        let mut pulse = first(1, 0x9ed3);
        for (i, id) in [410, 435, 414, 417, 331, 426, 338, 397]
            .into_iter()
            .enumerate()
        {
            put(&mut pulse, 76 + 2 * i, id);
        }
        sign(&mut pulse[64..]);
        std::fs::write(&save, pulse).unwrap();
        assert!(run(&repo, &alt).unwrap().contains("seed 9ed3"));
        image[0] ^= 1;
        std::fs::write(&rom, &image).unwrap();
        assert!(
            run(&repo, &args)
                .unwrap_err()
                .contains("wrong Midnight ROM")
        );
    }
}
