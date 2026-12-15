//! Cold-boot first-visible-picture audit and 416 KiB model-bank CRC bench (#103).
//!
//! Measures fields from reset to the first visible picture across editions on
//! any libretro core, and benchmarks four 65816 model-bank CRC-16/CCITT modes
//! over all 13 stock model banks (416 KiB = 425,984 bytes):
//!   1. Bitwise SlowROM (blocking before title)
//!   2. Table-driven SlowROM (blocking before title)
//!   3. Table-driven FastROM (blocking before title)
//!   4. Title-first background table CRC (SlowROM and FastROM) with live NMI/pad
//!      and planted 1-byte corruption detection across banks 1, 7, and 13.

use super::*;
use crate::ref_model::crc16_ccitt;

const META_MARKER: &[u8] = b"BOOT-CRC-META\0";
const START_BTN: u16 = 1 << 3;

#[derive(Clone, Copy)]
struct CrcVariant {
    name: &'static str,
    defines: &'static [&'static str],
    fast: bool,
    title_first: bool,
}

const VARIANTS: [CrcVariant; 5] = [
    CrcVariant {
        name: "bitwise-slow",
        defines: &["BOOT_BITWISE"],
        fast: false,
        title_first: false,
    },
    CrcVariant {
        name: "table-slow",
        defines: &["BOOT_TABLE"],
        fast: false,
        title_first: false,
    },
    CrcVariant {
        name: "table-fast",
        defines: &["BOOT_TABLE", "FASTROM"],
        fast: true,
        title_first: false,
    },
    CrcVariant {
        name: "title-first-slow",
        defines: &["BOOT_TITLE_FIRST"],
        fast: false,
        title_first: true,
    },
    CrcVariant {
        name: "title-first-fast",
        defines: &["BOOT_TITLE_FIRST", "FASTROM"],
        fast: true,
        title_first: true,
    },
];

fn word(w: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([w[off], w[off + 1]])
}

fn build_boot_crc_rom(
    repo: &Path,
    pack: &layout::Packed,
    variant: CrcVariant,
    bank_count: u8,
) -> Result<(Vec<u8>, u16), String> {
    if !(1..=13).contains(&bank_count) {
        return Err("boot CRC bank_count must be 1..=13".into());
    }
    let mut bank0 = crate::rombuild::diagnostic(repo, "bench_boot_crc.s", variant.defines, META_MARKER)?;
    let meta_off = bank0
        .windows(META_MARKER.len())
        .position(|w| w == META_MARKER)
        .ok_or("missing BOOT-CRC-META marker")?
        + META_MARKER.len();
    let payload_end = (1 + usize::from(bank_count)) * 32768;
    let payload = pack
        .image
        .get(32768..payload_end)
        .ok_or("packed image shorter than configured model banks")?;
    let expected_crc = crc16_ccitt(payload, 0xffff);
    bank0[meta_off..meta_off + 2].copy_from_slice(&expected_crc.to_le_bytes());
    bank0[meta_off + 2] = 1;
    bank0[meta_off + 3] = bank_count;

    let mut rom = pack.image.clone();
    rom[..32768].copy_from_slice(&bank0);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    if sfc::inspect(&rom)?.fastrom != variant.fast {
        return Err(format!("boot CRC {} header speed mismatch", variant.name));
    }
    Ok((rom, expected_crc))
}

fn measure_first_visible(core: &Path, label: &str, rom: &[u8]) -> Result<u32, String> {
    let (first, _) = emu::probe_cold_boot(core, rom, None, 240, |_| 0)?;
    first.ok_or_else(|| format!("{label}: no visible picture within 240 fields"))
}

fn representative_editions(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<Vec<(String, u32)>, String> {
    let dir = Scratch::new("boot-rep")?;
    let mut out = Vec::new();

    // 1. Blank LoROM
    let blank_path = dir.path().join("blank.sfc");
    crate::rombuild::build_blank(repo, &blank_path, true, false)?;
    let blank = fs::read(&blank_path).map_err(|e| format!("read blank: {e}"))?;
    out.push(("blank-lorom".into(), measure_first_visible(core, "blank-lorom", &blank)?));

    // 2. Authored showcase editions
    let authored: &[(&str, &[&str])] = &[
        ("midnight-authored", &["build", "--target", "midnight"]),
        ("notice-authored", &["build", "--target", "notice-board"]),
        ("turtle-authored", &["build", "--target", "turtle"]),
        ("comet-authored", &["build", "--target", "comet-dispatch"]),
        ("vanishing-act", &["build", "--target", "vanishing-act"]),
        ("good-measure", &["build", "--target", "good-measure"]),
        ("scene-composer", &["build", "--target", "scene-composer"]),
    ];
    for &(label, base) in authored {
        let path = dir.path().join(format!("{label}.sfc"));
        let mut argv: Vec<String> = base.iter().map(|s| (*s).to_string()).collect();
        argv.extend(["--out".into(), path.display().to_string(), "--force".into()]);
        crate::build_target(repo, &argv)?;
        let rom = fs::read(&path).map_err(|e| format!("read {label}: {e}"))?;
        out.push((label.into(), measure_first_visible(core, label, &rom)?));
    }

    // 3. Synthetic live editions (SlowROM and FastROM)
    let (term_slow, tok) = synthetic_terminal_rom(repo, tables, pack)?;
    out.push(("terminal-live-slow".into(), measure_first_visible(core, "terminal-live-slow", &term_slow)?));
    let term_fast = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Keyboard { dry: false, positions: 17, tokenizer: &tok },
    )?;
    out.push(("terminal-live-fast".into(), measure_first_visible(core, "terminal-live-fast", &term_fast)?));

    let chat_tok = chat_check::fixture_tokenizer();
    let chat_rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Chat { positions: 64, tokenizer: &chat_tok, quick: true, cast: true },
    )?;
    out.push(("t4s-chat-live-fast".into(), measure_first_visible(core, "t4s-chat-live-fast", &chat_rom)?));

    let context = notice_live::notice_context::read(repo)?;
    let (notice_rom, _) = notice_live::cartridge(repo, repo, dir.path(), true, &context)?;
    out.push(("notice-live-fast".into(), measure_first_visible(core, "notice-live-fast", &notice_rom)?));

    let prompt = [1, 31, 257, 400];
    let model_sha = sfc::sha256_hex(&pack.image);
    let mut model = IntTransformer::load(tables)?;
    for (pos, &id) in prompt.iter().enumerate() {
        model.forward(id, pos);
    }
    let blob = crate::prefix::scene_blob(&prompt, model.pack_prefix_kv(prompt.len())?, &model_sha)?;
    let night_tok = crate::ref_model::Tokenizer {
        vocab: vec![b"the sea.".to_vec(); 512],
        scores: vec![1.0; 512],
    };
    for (label, fast) in [("midnight-live-slow", false), ("midnight-live-fast", true)] {
        let script = RadioScript {
            cold_prefix: false,
            repo,
            tokenizer: &night_tok,
            language: Language::English,
            cutoffs: &[],
        };
        let night = forward_image(
            repo,
            tables,
            pack,
            fast,
            &SYNTHETIC_DISPATCH,
            ForwardMode::Resident {
                positions: 7,
                prompt: &prompt,
                blob: &blob,
                model_sha: &model_sha,
                night: Some(script),
            },
        )?;
        out.push((label.into(), measure_first_visible(core, label, &night)?));
    }

    let mut ferry_vocab: Vec<_> = (0..512)
        .map(|i| [" sea", " bay", " map", " log"][i % 4].as_bytes().to_vec())
        .collect();
    ferry_vocab[400] = b" ".to_vec();
    ferry_vocab[401] = b"A".to_vec();
    let ferry_tok = crate::ref_model::Tokenizer { vocab: ferry_vocab, scores: vec![1.0; 512] };
    let ferry_prompt = ferry_tok.encode("A", true, false);
    let mut ferry = saved_replay::image_with_dispatch(
        repo,
        tables,
        pack,
        &SYNTHETIC_DISPATCH,
        &ferry_prompt,
        saved_replay::Mode::Ferry,
        &sfc::sha256_bytes(b"ferry-boot-probe/1"),
    )?;
    ferry_post::install(repo, &mut ferry, &ferry_tok, false)?;
    out.push(("ferry-post-live-fast".into(), measure_first_visible(core, "ferry-post-live-fast", &ferry)?));

    Ok(out)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("boot-check needs --core")?;
    let all_editions = args.iter().any(|a| a == "--all-editions");
    let scratch = Scratch::new("boot-check")?;
    let use_real_model = all_editions
        && repo.join("models/stories260K.bin").is_file()
        && repo.join("models/tok512.bin").is_file();
    let pack = if use_real_model {
        convert::convert_stock(
            &repo.join("models/stories260K.bin"),
            &repo.join("models/tok512.bin"),
            scratch.path(),
            false,
            false,
        )?;
        layout::from_tables(scratch.path())?
    } else {
        synthetic_pack(scratch.path())?
    };

    let mut lines = Vec::new();
    let payload_label = if use_real_model { "stories260K 416 KiB" } else { "synthetic 416 KiB" };

    // Part 1: Cold-boot 416 KiB (13-bank) model CRC comparison across all 5 variants.
    let mut stats = Vec::new();
    let mut title_fast_rom = Vec::new();
    let mut expected_crc = 0u16;
    for variant in VARIANTS {
        let (rom, want_crc) = build_boot_crc_rom(repo, &pack, variant, 13)?;
        expected_crc = want_crc;
        let pad = |f: u32| if (20..26).contains(&f) { START_BTN } else { 0 };
        let (first_vis, run) = emu::probe_cold_boot(&core, &rom, Some((0x10, 1)), 2500, pad)?;
        let first_vis = first_vis
            .ok_or_else(|| format!("boot CRC {} produced no visible picture", variant.name))?;
        let w = run.wram_prefix(0x20)?;
        let got_crc = word(w, 0x12);
        let stored_want = word(w, 0x14);
        let nmi_count = word(w, 0x16);
        let pad_seen = word(w, 0x18);
        if w[0x10] != 1
            || w[0x11] != 0
            || got_crc != want_crc
            || stored_want != want_crc
            || w[0x1a] != 13
            || w[0x1b] != u8::from(variant.fast)
        {
            return Err(format!(
                "boot CRC {} failed: done={} fault={} got={got_crc:04X} want={want_crc:04X} banks={} fast={}",
                variant.name, w[0x10], w[0x11], w[0x1a], w[0x1b]
            ));
        }
        if variant.title_first {
            if first_vis > 3 {
                return Err(format!(
                    "boot CRC {} delayed first visible picture to field {first_vis}",
                    variant.name
                ));
            }
            if nmi_count < 100 || pad_seen & START_BTN.reverse_bits() == 0 {
                return Err(format!(
                    "boot CRC {} lost live NMI or joypad during check: nmi={nmi_count} pad={pad_seen:04X}",
                    variant.name
                ));
            }
        }
        if variant.name == "title-first-fast" {
            title_fast_rom = rom.clone();
        }
        stats.push((variant.name, first_vis, run.frames, nmi_count, sfc::sha256_hex(&rom)));
    }

    let bitwise_done = stats[0].2;
    let table_slow_done = stats[1].2;
    let table_fast_done = stats[2].2;
    let title_slow_vis = stats[3].1;
    let title_fast_vis = stats[4].1;
    if table_slow_done * 3 >= bitwise_done {
        return Err(format!(
            "table-driven SlowROM CRC ({table_slow_done} fields) did not beat bitwise SlowROM ({bitwise_done} fields) by 3x"
        ));
    }
    if table_fast_done >= table_slow_done {
        return Err(format!(
            "FastROM table CRC ({table_fast_done} fields) was not faster than SlowROM ({table_slow_done} fields)"
        ));
    }
    if title_slow_vis >= table_slow_done || title_fast_vis >= table_fast_done {
        return Err("title-first mode did not shorten reset-to-visible-picture fields".into());
    }

    lines.push(format!(
        "Boot CRC ({payload_label}, 13 banks, CRC-16/CCITT {expected_crc:04X}):"
    ));
    for (name, vis, done, nmi, sha) in &stats {
        lines.push(format!(
            "  {name}: first_visible={vis} done={done} nmi={nmi} rom={}",
            &sha[..12]
        ));
    }
    lines.push(format!(
        "  speedup: bitwise-slow {bitwise_done} -> table-slow {table_slow_done} ({:.2}x) -> table-fast {table_fast_done} ({:.2}x); title-first visible at field {title_fast_vis} (saves {} fields vs bitwise-slow, {} vs table-fast)",
        f64::from(bitwise_done) / f64::from(table_slow_done),
        f64::from(bitwise_done) / f64::from(table_fast_done),
        bitwise_done.saturating_sub(title_fast_vis),
        table_fast_done.saturating_sub(title_fast_vis),
    ));

    // Planted 1-byte corruptions in first, middle, and final model banks (with valid LoROM checksum).
    for (bank, offset) in [(1usize, 123usize), (7, 16000), (13, 32767)] {
        let mut corrupt = title_fast_rom.clone();
        corrupt[bank * 32768 + offset] ^= 0x01;
        sfc::fix_lorom_checksum(&mut corrupt)?;
        sfc::preflight(&corrupt)?;
        let (_, run) = emu::probe_cold_boot(&core, &corrupt, Some((0x10, 1)), 1000, |_| 0)?;
        let w = run.wram_prefix(0x20)?;
        if w[0x10] != 1 || w[0x11] != 1 || word(w, 0x12) == expected_crc {
            return Err(format!(
                "boot CRC missed planted 1-byte flip in bank {bank} offset {offset}: fault={} got={:04X}",
                w[0x11], word(w, 0x12)
            ));
        }
    }
    lines.push("  planted 1-byte corruptions in banks 1, 7, and 13 all rejected with FAULT=1 before inference".into());

    // Part 2: Reset-to-first-visible-picture fields across editions.
    if all_editions {
        let rows = crate::playtest::cold_boot_editions(repo, &core, true)?;
        lines.push(format!("All editions cold boot ({} cartridges):", rows.len()));
        for (file, desc, field) in rows {
            lines.push(format!("  {file}: field {field} ({desc})"));
        }
    } else {
        let rows = representative_editions(repo, scratch.path(), &pack, &core)?;
        lines.push(format!("Representative editions cold boot ({} cartridges):", rows.len()));
        for (label, field) in &rows {
            lines.push(format!("  {label}: field {field}"));
        }
        // Live cartridges must show their first picture immediately (no blocking CRC delay).
        for (label, field) in &rows {
            if label.contains("-live-") && *field > 10 {
                return Err(format!(
                    "live edition {label} took {field} fields to show its first visible picture (limit 10)"
                ));
            }
        }
    }

    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_crc_tables_match_ccitt_reference() {
        let src = include_str!("../../../src/model_crc.inc");
        let parse_table = |label: &str| -> Vec<u8> {
            let after = src.split_once(label).expect(label).1;
            let mut bytes = Vec::new();
            for line in after.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    if !bytes.is_empty() {
                        break;
                    }
                    continue;
                }
                if let Some(rest) = trimmed.strip_prefix(".byte") {
                    for tok in rest.split(',') {
                        let hex = tok.trim().strip_prefix('$').expect("hex byte");
                        bytes.push(u8::from_str_radix(hex, 16).expect("valid hex"));
                    }
                } else if !bytes.is_empty() {
                    break;
                }
            }
            bytes
        };
        let hi = parse_table("crc16_hi:");
        let lo = parse_table("crc16_lo:");
        assert_eq!(hi.len(), 256);
        assert_eq!(lo.len(), 256);
        for i in 0..256usize {
            let want = crc16_ccitt(&[i as u8], 0x0000);
            let got = (u16::from(hi[i]) << 8) | u16::from(lo[i]);
            assert_eq!(got, want, "CRC table entry {i} differs");
        }
    }

    #[test]
    fn boot_crc_table_matches_bitwise_and_catches_one_byte_flip() {
        let dir = Scratch::new("boot-crc-unit").unwrap();
        let repo = crate::rombuild::repo_root_from_manifest();
        let pack = synthetic_pack(dir.path()).unwrap();
        for idx in [0usize, 1, 2] {
            let (rom, want_crc) = build_boot_crc_rom(&repo, &pack, VARIANTS[idx], 1).unwrap();
            let cpu = Cpu::run(
                &rom,
                &RunOptions { fast: false, nmi_at: None, bad_nmi: false },
            )
            .unwrap();
            assert_eq!(cpu.wram[0x10], 1, "{}", VARIANTS[idx].name);
            assert_eq!(cpu.wram[0x11], 0, "{}", VARIANTS[idx].name);
            assert_eq!(word(&cpu.wram, 0x12), want_crc, "{}", VARIANTS[idx].name);
            assert_eq!(cpu.wram[0x1a], 1, "{}", VARIANTS[idx].name);
            assert_eq!(cpu.wram[0x1b], u8::from(VARIANTS[idx].fast), "{}", VARIANTS[idx].name);

            if idx == 2 {
                let mut flipped = rom.clone();
                flipped[32768 + 777] ^= 0x80;
                sfc::fix_lorom_checksum(&mut flipped).unwrap();
                let bad = Cpu::run(
                    &flipped,
                    &RunOptions { fast: false, nmi_at: None, bad_nmi: false },
                )
                .unwrap();
                assert_eq!(bad.wram[0x10], 1);
                assert_eq!(bad.wram[0x11], 1);
                assert_ne!(word(&bad.wram, 0x12), want_crc);
            }
        }
    }
}
