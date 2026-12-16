//! Full stock layers at three context depths. History supplied by the host
//! is never counted as cartridge work or as traffic observed on a console.
use super::*;
use crate::cpu::{CacheReplay, CacheTraffic};

pub(super) fn expected_traffic(cache: &[u8]) -> Result<([u32; 2], String), String> {
    let (records, tail) = cache.as_chunks::<340>();
    if !tail.is_empty() || !(2..=256).contains(&records.len()) {
        return Err("expected 2..256 complete five-layer KV records".into());
    }
    let mut traffic = CacheTraffic::default();
    for layer in 0..5 {
        let (bank, base) = if layer < 2 {
            (0x7e, 0x4000 + layer * 256 * 68)
        } else {
            (0x7f, (layer - 2) * 256 * 68)
        };
        for head in 0..8 {
            let first = (head / 2) * 8;
            for (pos, record) in records.iter().enumerate() {
                let fields = (first..first + 8)
                    .flat_map(|lane| [lane, 34 + lane])
                    .chain([32, 33, 66, 67]);
                for field in fields {
                    let addr = (base + pos * 68 + field) as u16;
                    traffic.record(bank, addr, record[layer * 68 + field]);
                }
            }
        }
    }
    Ok(traffic.finish())
}

// Reverse two independent fetch-and-store pairs in layer zero. Both
// scratch destinations retain their correct bytes, so final logits and the
// number of cache reads cannot distinguish this control from the clean ROM.
fn reverse_first_pair(rom: &[u8]) -> Result<Vec<u8>, String> {
    let pair = [
        0xbf, 0x00, 0x40, 0x7e, 0x8d, 0xb0, 0x00, 0xbf, 0x22, 0x40, 0x7e, 0x99, 0x00, 0x07,
    ];
    let mut matches = rom[..32768]
        .windows(pair.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == pair);
    let (at, _) = matches.next().ok_or("missing layer-zero K/V fetch pair")?;
    if matches.next().is_some() {
        return Err("ambiguous layer-zero K/V fetch pair".into());
    }
    let mut changed = rom.to_vec();
    changed[at..at + pair.len()].rotate_left(7);
    sfc::fix_lorom_checksum(&mut changed)?;
    Ok(changed)
}

pub(super) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    // This receipt has a pinned checkpoint, prompt, three depths and one
    // stock mapping. Reject options for unrelated sequence workloads.
    let mut options = args.iter().skip(1);
    while let Some(option) = options.next() {
        match option.as_str() {
            "--cache-traffic" | "--paired-placement" | "--emu" | "--json" => (),
            "--cutoffs" | "--repo-root" | "--model" | "--tokenizer" => {
                options
                    .next()
                    .filter(|v| !v.starts_with("--"))
                    .ok_or("missing cache replay option value")?;
            }
            _ => return Err(format!("unsupported cache traffic option {option}")),
        }
    }
    let (label, flags) = crate::attnbench::cutoffs(args)?;
    let placement = args.iter().any(|s| s == "--paired-placement");
    let emulator = args.iter().any(|s| s == "--emu");
    if emulator && !placement { return Err("this emulator receipt requires --paired-placement".into()); }
    let flags: &'static [&str] = if placement {
        match label {
            "both" => &["PAIR_PLACEMENT"],
            "probability" => &["PAIR_PLACEMENT", "STUDY_GAP_SIXTEEN"],
            "gap" => &["PAIR_PLACEMENT", "STUDY_ALWAYS_DIVIDE"],
            _ => &["PAIR_PLACEMENT", "STUDY_ALWAYS_DIVIDE", "STUDY_GAP_SIXTEEN"],
        }
    } else { flags };
    let dir = Scratch::new("packed-attention")?;
    let model =
        crate::flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    convert::convert_stock(&model, &tok, dir.path(), false, false)?;
    let pack = layout::from_tables(dir.path())?;
    let tokenizer = crate::ref_model::Tokenizer::load(&dir.path().join("tokenizer.bin"))?;
    let dispatch = crate::tools::dispatch_rows(&tokenizer)?;
    let prompt = tokenizer.encode("Once upon a time", true, false);
    let mut reference = IntTransformer::load(dir.path())?;
    let mut residuals = Vec::new();
    let mut ids = Vec::new();
    let mut lines = Vec::new();
    let mut next = 1;
    for pos in 0..256 {
        let input = prompt.get(pos).copied().unwrap_or(next);
        let (logits, scores) = if placement && matches!(pos, 1 | 50 | 255) {
            reference.forward_pair_placement(input, pos, &mut residuals)
        } else { (reference.forward_layers(input, pos, &mut residuals), Vec::new()) };
        next = reference.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
        if !matches!(pos, 1 | 50 | 255) {
            continue;
        }

        // The first run includes a cold BOS. At each longer depth, resume
        // just before the target input using only earlier canonical KV.
        let restored = if pos == 1 { 0 } else { pos };
        let prefix = &prompt[..prompt.len().min(pos + 1)];
        let cache = reference.pack_prefix_kv(pos + 1)?;
        let crc = ids[..restored]
            .iter()
            .skip(prefix.len() - 1)
            .fold(0xffff, |crc, &id| {
                crate::ref_model::crc16_update_token(crc, id as u16)
            });
        let rom = forward_image(
            repo,
            dir.path(),
            &pack,
            true,
            &dispatch,
            ForwardMode::CacheReplay {
                positions: (pos + 1) as u16,
                prompt: prefix,
                flags,
            },
        )?;
        let seed = CacheReplay {
            position: restored as u16,
            token: if restored == 0 { 1 } else { input as u16 },
            crc,
            prior: &cache[..restored * 340],
        };
        let cpu = Cpu::cache_replay(&rom, &seed)?;
        verify_sequence(&cpu.wram, &ids, &cache, &logits, 0, restored)?;
        let crc = verify_layer_trace(&cpu.wram, &residuals, &ids, prefix.len(), restored)?;
        if placement {
            let expected = pair_placement::expected(&scores, &cache, &reference.exp_lut)?;
            pair_placement::verify(&cpu.wram, &expected)?;
            if pos == 1 {
                if emulator {
                    let mut ncores = 0;
                    for (name, path) in emu::installed_cores() {
                        let state = emu::drive_sequence(&path, &rom, 2, name == "snes9x", None)?;
                        if state.wram.is_empty() { continue; }
                        verify_sequence(&state.wram, &ids, &cache, &logits, 0, 0)?;
                        verify_layer_trace(&state.wram, &residuals, &ids, prefix.len(), 0)?;
                        pair_placement::verify(&state.wram, &expected)?;
                        lines.push(format!("{name}: all twenty cold position-1 workspace CRCs and full layer parity."));
                        ncores += 1;
                    }
                    if ncores < 2 { return Err("need two independent cold placement receipts".into()); }
                }
                let alias = pair_placement::alias_right(&rom)?;
                let wrong = Cpu::cache_replay(&alias, &seed)?;
                verify_sequence(&wrong.wram, &ids, &cache, &logits, 0, restored)?;
                verify_layer_trace(&wrong.wram, &residuals, &ids, prefix.len(), restored)?;
                if pair_placement::verify(&wrong.wram, &expected).is_ok() {
                    return Err("paired workspace accepted aliased score rows".into());
                }
            }
            lines.push(format!("Position {pos}: all twenty native paired workspace CRCs matched in stock bank 7F (1600 bytes); serial inference."));
        }
        let trace = cpu.cache_traffic.ok_or("no packed-cache traffic trace")?;
        let first = trace
            .stage_ends
            .len()
            .checked_sub(6)
            .ok_or("missing packed layer clocks")?;
        let setup = trace.entry_clocks;
        let mut previous = trace.stage_ends[..first].last().copied().unwrap_or(setup);
        let spans: Vec<u64> = trace.stage_ends[first..]
            .iter()
            .map(|&end| {
                let span = end - previous;
                previous = end;
                span
            })
            .collect();
        let observed = trace.finish();
        let expected = expected_traffic(&cache)?;
        if observed != expected {
            return Err(format!(
                "cutoffs {label}, position {pos}: packed-cache reads {observed:?}, expected {expected:?}"
            ));
        }
        if pos == 1 {
            let altered = Cpu::cache_replay(&reverse_first_pair(&rom)?, &seed)?;
            verify_sequence(&altered.wram, &ids, &cache, &logits, 0, restored)?;
            verify_layer_trace(&altered.wram, &residuals, &ids, prefix.len(), restored)?;
            let changed = altered
                .cache_traffic
                .ok_or("missing negative control reads")?
                .finish();
            if changed.0 != expected.0 || changed.1 == expected.1 {
                return Err("ordered read check missed the reversed K/V fetch pair".into());
            }
            lines.push(
                "Reversed K/V reads retained parity and totals but failed the ordered digest."
                    .into(),
            );
        }
        lines.push(format!("cutoffs {label}, position {pos}, {restored} prior positions restored: all five residuals, {} KV bytes, 512 logits, ID {next}, token CRC {crc:04X}; WRAM reads $7E={} $7F={}, ordered address/value SHA256 {}; host bus-model clocks, reset to FastROM entry {setup}, selected position (five layers then classifier): {spans:?}; stock FastROM diagnostic {}",
            cache.len(), observed.0[0], observed.0[1], observed.1, sfc::sha256_hex(&rom)));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_trace_covers_the_last_record_in_both_wram_banks() {
        let mut cache = vec![0; 256 * 340];
        let expected = expected_traffic(&cache).unwrap();
        assert_eq!(expected.0, [81920, 122880]);
        for index in [255 * 340 + 2 * 68 - 1, 2 * 68, 256 * 340 - 1] {
            cache[index] = 1;
            let changed = expected_traffic(&cache).unwrap();
            assert_eq!(changed.0, expected.0);
            assert_ne!(changed.1, expected.1);
            cache[index] = 0;
        }
    }
}

#[path = "pair_placement.rs"]
mod pair_placement;
