//! A battery-only continuation through a separately loaded stock cartridge.
use super::*;
use sha2::{Digest, Sha256};

const COUNT: usize = 6;
const SPLIT: usize = 4;
const RECORD: usize = 48;
const IDENTITY: usize = 14 * 32768;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Diagnostic,
    Ferry,
    FerryLong,
}
impl Mode {
    fn configuration(self) -> (u16, &'static [&'static str]) {
        match self {
            Self::Diagnostic => (6, &["SAVED_REPLAY"]),
            Self::Ferry => (6, &["SAVED_REPLAY", "FERRY_CARD"]),
            Self::FerryLong => (20, &["SAVED_REPLAY", "FERRY_CARD", "FERRY_LONG"]),
        }
    }
}

pub(super) fn image(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    tok: &crate::ref_model::Tokenizer,
    prompt: &[usize],
    mode: Mode,
    identity: &[u8; 32],
) -> Result<Vec<u8>, String> {
    let dispatch = crate::tools::dispatch_rows(tok)?;
    image_with_dispatch(repo, tables, pack, &dispatch, prompt, mode, identity)
}

pub(super) fn image_with_dispatch(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    dispatch: &[usize; 5],
    prompt: &[usize],
    mode: Mode,
    identity: &[u8; 32],
) -> Result<Vec<u8>, String> {
    let (positions, flags) = mode.configuration();
    let mut rom = forward_image(
        repo,
        tables,
        pack,
        true,
        dispatch,
        ForwardMode::CacheReplay {
            positions,
            prompt,
            flags,
        },
    )?;
    let bank = &mut rom[IDENTITY..IDENTITY + 32768];
    if bank.iter().any(|&v| v != 0xff) {
        return Err("save identity overlaps ROM payload".into());
    }
    bank[..32].copy_from_slice(identity);
    crate::radio::install_thresholds(bank, 32, pack)?;
    rom[0x7fd6] = 2;
    rom[0x7fd8] = 1;
    sfc::fix_lorom_checksum(&mut rom)?;
    pack.verify_cartridge(&rom, true)?;
    Ok(rom)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("saved-replay-check needs --core")?;
    let scratch = Scratch::new("saved-replay")?;
    let receipt = convert::convert_stock(
        &repo.join("models/stories260K.bin"),
        &repo.join("models/tok512.bin"),
        scratch.path(),
        false,
        false,
    )?;
    let tok = crate::ref_model::Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let prompt = tok.encode("A", true, false);
    if !(2..SPLIT).contains(&prompt.len()) {
        return Err(
            "expected at least one prompt and one generated input before checkpoint".into(),
        );
    }
    let pack = layout::from_tables(scratch.path())?;
    let tag = |model: &str, tokenizer: &str, abi: u8| {
        let mut hash = Sha256::new();
        hash.update(b"saved-replay/top2/Q4-temp16");
        hash.update([abi, COUNT as u8, SPLIT as u8]);
        hash.update(model.as_bytes());
        hash.update(tokenizer.as_bytes());
        for id in &prompt {
            hash.update((*id as u16).to_le_bytes());
        }
        <[u8; 32]>::from(hash.finalize())
    };
    let rom = image(
        repo,
        scratch.path(),
        &pack,
        &tok,
        &prompt,
        Mode::Diagnostic,
        &tag(&receipt.model_sha256, &receipt.tok_sha256, 1),
    )?;
    let mut model = IntTransformer::load(scratch.path())?;
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut states = Vec::new();
    let mut state = 0xace1;
    let mut next = 1;
    let mut logits = Vec::new();
    for pos in 0..COUNT {
        let id = prompt.get(pos).copied().unwrap_or(next);
        inputs.push(id);
        logits = model.forward(id, pos);
        if pos + 1 >= prompt.len() {
            (next, state) = model.sample_next(&logits, 2, 16, state, &[], false);
        }
        outputs.push(next);
        states.push(state);
    }
    let cache = model.pack_prefix_kv(COUNT)?;
    let check = |run: &emu::EmuRun, route: u16| -> Result<(), String> {
        let w = run.wram_prefix(0x1d000)?;
        if word(w, 0x3700) != route || word(w, 0x1f46) != COUNT as u16 {
            return Err(format!(
                "wrong save route {} or position {}",
                word(w, 0x3700),
                word(w, 0x1f46)
            ));
        }
        verify_cached_positions(w, &cache, COUNT)?;
        for i in 0..COUNT {
            if word(w, 0x3702 + i * 2) as usize != inputs[i]
                || (i + 1 >= prompt.len() && word(w, 0x1f50 + i * 2) as usize != outputs[i])
                || ((route != 1 || i >= SPLIT) && word(w, 0x3710 + i * 2) != states[i])
            {
                return Err(format!("token or sampler differs at {i} on route {route}"));
            }
        }
        if logits
            .iter()
            .enumerate()
            .any(|(i, &v)| word(w, 0x1800 + 2 * i) as i16 != v)
        {
            return Err("final 512 logits differ".into());
        }
        Ok(())
    };
    let erased = vec![0xff; 2048];
    let mut saved = erased.clone();
    let stopped = emu::drive_battery_until(&core, &rom, (0x3722, 0xca), 4800, |_| 0, &mut saved)?;
    if saved[RECORD..] != erased[RECORD..]
        || word(&saved, 0) != 0xc156
        || word(&saved, 44) != states[SPLIT - 1]
        || saved[2..34] != rom[IDENTITY..IDENTITY + 32]
        || word(&saved, 46) != crate::ref_model::crc16_ccitt(&saved[2..46], 0xffff)
        || (0..=SPLIT).any(|i| word(&saved, 34 + 2 * i) as usize != inputs[i])
    {
        return Err(
            "power-cut record differs from expected IDs/state or wrote beyond 48 bytes".into(),
        );
    }
    let mut blank = erased;
    let baseline = emu::drive_battery_until(&core, &rom, (0x10, 1), 4800, |_| 0, &mut blank)?;
    check(&baseline, 0)?;
    if saved != blank {
        return Err("uninterrupted cartridge rewrote checkpoint".into());
    }
    let start = |f| if (6..16).contains(&f) { 1 << 3 } else { 0 };
    let mut restored = saved.clone();
    let resumed = emu::drive_battery_until(&core, &rom, (0x10, 1), 4800, start, &mut restored)?;
    check(&resumed, 1)?;
    if restored != saved {
        return Err("replay modified SRAM".into());
    }
    let mut cancel = saved.clone();
    let restarted = emu::drive_battery_until(
        &core,
        &rom,
        (0x10, 1),
        4800,
        |f| if (6..16).contains(&f) { 1 } else { 0 },
        &mut cancel,
    )?;
    check(&restarted, 2)?;
    if cancel != saved {
        return Err("B cancel modified saved checkpoint".into());
    }
    let reject = |cart: &[u8], mut bad: Vec<u8>| -> Result<(), String> {
        let boot = emu::drive_battery(&core, cart, 25, start, &mut bad)?;
        let w = boot.wram_prefix(0x3710)?;
        if word(w, 0x3700) != 0 || word(w, 0x1f48) != 1 || word(w, 0x3702) != 1 {
            return Err("invalid record did not take fresh BOS route".into());
        }
        Ok(())
    };
    let reseal = |record: &mut [u8]| {
        let crc = crate::ref_model::crc16_ccitt(&record[2..46], 0xffff);
        record[46..48].copy_from_slice(&crc.to_le_bytes());
    };
    // Force a divergent saved history and draw state with a valid envelope.
    // A fresh deterministic rerun could pass the ordinary equivalence check.
    let mut alternate = saved.clone();
    let alternative_id = (inputs[SPLIT - 1] + 1) % 512;
    alternate[40..42].copy_from_slice(&(alternative_id as u16).to_le_bytes());
    alternate[44..46].copy_from_slice(&0x1234u16.to_le_bytes());
    reseal(&mut alternate);
    let alternative_record = alternate.clone();
    let divergent = emu::drive_battery_until(&core, &rom, (0x10, 1), 4800, start, &mut alternate)?;
    let w = divergent.wram_prefix(0x1d000)?;
    model.reset_cache();
    let mut alt_next = 0;
    let mut alt_state = 0x1234;
    for pos in 0..COUNT {
        let id = if pos <= SPLIT {
            word(&alternate, 34 + pos * 2) as usize
        } else {
            alt_next
        };
        let scores = model.forward(id, pos);
        if pos >= SPLIT {
            (alt_next, alt_state) = model.sample_next(&scores, 2, 16, alt_state, &[], false);
            if word(w, 0x1f50 + pos * 2) as usize != alt_next
                || word(w, 0x3710 + pos * 2) != alt_state
            {
                return Err("alternate saved state did not determine subsequent draws".into());
            }
        }
    }
    let alt_cache = model.pack_prefix_kv(COUNT)?;
    if alt_cache == cache || word(w, 0x3700) != 1 || alternate != alternative_record {
        return Err("alternate saved history did not diverge cleanly".into());
    }
    verify_cached_positions(w, &alt_cache, COUNT)?;
    for (offset, value) in [(36, 0u16), (40, 512), (44, 0)] {
        let mut invalid = saved.clone();
        invalid[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        reseal(&mut invalid);
        reject(&rom, invalid)?;
    }
    let mut torn = saved.clone();
    torn[0] = 0;
    torn[25..RECORD].fill(0xff);
    reject(&rom, torn)?;
    let mut corrupt = saved.clone();
    corrupt[42] ^= 1;
    reject(&rom, corrupt)?;
    for changed in [
        tag("changed model", &receipt.tok_sha256, 1),
        tag(&receipt.model_sha256, "changed tokenizer", 1),
        tag(&receipt.model_sha256, &receipt.tok_sha256, 2),
    ] {
        let mut other = rom.clone();
        other[IDENTITY..IDENTITY + 32].copy_from_slice(&changed);
        sfc::fix_lorom_checksum(&mut other)?;
        reject(&other, saved.clone())?;
    }
    Ok(format!(
        "{} ROM {}; prompt {prompt:?}, saved IDs {:?}, state {:04X}, subsequent outputs {:?}, states {:?}; {} KV bytes, 512 logits; cut field {}, uninterrupted {}, Start replay {}, B restart {}; 48-byte record, corrupt/torn/model/tokenizer/ABI rejected",
        core.display(),
        sfc::sha256_hex(&rom),
        &inputs[..=SPLIT],
        states[SPLIT - 1],
        &outputs[SPLIT..],
        &states[SPLIT..],
        cache.len(),
        stopped.frames,
        baseline.frames,
        resumed.frames,
        restarted.frames
    ))
}
