//! Offline check of the fixed 200-lesson bench, including its battery metadata.
use super::{SRAM_8K, TsetlinMachine, build_check_rom, canonical_200_lesson_log};
use crate::sfc::sha256_hex;
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

// W_EVENTS_RUN includes neutral lessons. The Rust learner counts only updates.
const LESSON_COUNT: u16 = 200;

pub(super) fn verify(sram: &[u8], tm: &TsetlinMachine) -> Result<(), String> {
    if sram.len() != SRAM_8K {
        return Err("expected exactly 8192 SRAM bytes".into());
    }
    if &sram[262..264] != b"TM" {
        return Err("missing TM completion marker".into());
    }
    for (offset, field, expected) in [
        (256, "LFSR", tm.lfsr),
        (258, "events", LESSON_COUNT),
        (260, "CRC", tm.ta_crc16()),
    ] {
        if sram[offset..offset + 2] != expected.to_le_bytes() {
            return Err(format!("learner {field} mismatch at SRAM offset {offset}"));
        }
    }
    if let Some(i) = tm.ta.iter().zip(sram).position(|(a, b)| a != b) {
        return Err(format!("learner state mismatch at SRAM offset {i}"));
    }
    Ok(())
}

fn read(path: &str, len: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(len as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() != len {
        return Err(format!("{path}: expected exactly {len} bytes"));
    }
    Ok(bytes)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let (rom, ..) = build_check_rom(repo, &canonical_200_lesson_log())?;
    process(&rom, &args[1..])
}

fn process(rom: &[u8], args: &[String]) -> Result<String, String> {
    let digest = sha256_hex(rom);
    match args {
        [flag, path] if flag == "--build" => {
            File::create_new(path)
                .and_then(|mut f| f.write_all(rom))
                .map_err(|e| format!("{path}: {e}"))?;
            Ok(format!("learner bench ROM SHA-256 {digest}"))
        }
        [flag, path, save, battery] if flag == "--rom" && save == "--sram" => {
            if read(path, rom.len())? != rom {
                return Err(format!("wrong learner ROM, expected SHA-256 {digest}"));
            }
            let sram = read(battery, SRAM_8K)?;
            let mut tm = TsetlinMachine::new();
            for event in canonical_200_lesson_log() {
                tm.update(event.percepts, event.action, event.reward);
            }
            verify(&sram, &tm)?;
            Ok(format!(
                "Learner receipt matches reference. ROM SHA-256 {digest}, SRAM SHA-256 {}, events {}, LFSR {:04x}, CRC {:04x}. Origin unverified.",
                sha256_hex(&sram),
                LESSON_COUNT,
                tm.lfsr,
                tm.ta_crc16()
            ))
        }
        _ => Err(
            "expected learner-receipt --build <new.sfc> or --rom <bench.sfc> --sram <copy.srm>"
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_the_matching_rom_before_reading_a_bounded_save() {
        let tmp = crate::scratch::Scratch::new("receipt").unwrap();
        let rom = tmp.path().join("learner.sfc").display().to_string();
        let save = tmp.path().join("learner.srm").display().to_string();
        let build = ["--build".into(), rom.clone()];
        let check = ["--rom".into(), rom, "--sram".into(), save.clone()];
        let bytes = b"fixture";
        assert_eq!(canonical_200_lesson_log().len(), usize::from(LESSON_COUNT));
        assert!(process(bytes, &[]).is_err());
        process(bytes, &build).unwrap();
        assert!(process(b"changed", &build).is_err());
        assert!(
            process(b"changed", &check)
                .unwrap_err()
                .contains("wrong learner ROM")
        );
        for len in [SRAM_8K - 1, SRAM_8K + 1] {
            std::fs::write(&save, vec![0; len]).unwrap();
            assert!(process(bytes, &check).unwrap_err().contains("8192"));
        }
        let mut tm = TsetlinMachine::new();
        for ev in canonical_200_lesson_log() {
            tm.update(ev.percepts, ev.action, ev.reward);
        }
        let mut image = [0; SRAM_8K];
        image[..256].copy_from_slice(&tm.ta);
        image[256..264].copy_from_slice(&[0x5c, 0x14, 200, 0, 0x8c, 0xab, b'T', b'M']);
        std::fs::write(&save, image).unwrap();
        assert!(process(bytes, &check).unwrap().contains(&sha256_hex(bytes)));
    }

    #[test]
    fn every_receipt_byte_matters_but_unused_battery_space_does_not() {
        let mut tm = TsetlinMachine::new();
        for ev in canonical_200_lesson_log() {
            tm.update(ev.percepts, ev.action, ev.reward);
        }
        assert_eq!(tm.events, 191); // 200 observations minus nine neutral probes.
        let mut image = [0xff; SRAM_8K];
        image[..256].copy_from_slice(&tm.ta);
        image[256..264].copy_from_slice(&[0x5c, 0x14, 200, 0, 0x8c, 0xab, b'T', b'M']);
        verify(&image, &tm).unwrap();
        image[264] = 0;
        verify(&image, &tm).unwrap();
        assert!(verify(&image[..264], &tm).is_err());
        for i in 0..264 {
            image[i] ^= 1;
            assert!(verify(&image, &tm).is_err(), "accepted corruption at {i}");
            image[i] ^= 1;
        }
    }
}
