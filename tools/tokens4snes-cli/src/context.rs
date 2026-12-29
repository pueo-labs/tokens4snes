//! Lineage context policy on the host reference.
//!
//! The budget is 256 positions. A full story keeps the first sinks and the
//! most recent window at their original indexes, which are the RoPE positions.
//! A session is the ROM prefix, then the state card, then the turns that fit.
//! The save is token ids, a scene id, sampler state, the model SHA-256, and
//! the tokenizer SHA-256. It has a version and a checksum, and it holds no KV.
//! A load rejects a hash that does not match the files just read. Two slots
//! mean a torn write leaves the previous record. This is not a console power
//! cycle, and it is not the flagship budget.

use crate::ref_model::crc16_ccitt;

pub const LINEAGE_BUDGET: usize = 256;
pub const SINK_COUNT: usize = 4;
pub const SAVE_VERSION: u8 = 2;
/// Magic, version, two SHA-256s, scene, LFSR, top-k, generation, an empty
/// card, zero turns, and the CRC-16.
const MIN_SAVE_BYTES: usize = 85;
const MAGIC: &[u8; 4] = b"A22S";
const MAX_CARD: usize = 32;
const MAX_TURNS: usize = 32;
const MAX_TURN_LEN: usize = 256;
const CHECK_MODEL: [u8; 32] = [0x11; 32];
const CHECK_TOK: [u8; 32] = [0x22; 32];

#[derive(Clone)]
pub struct SessionSave {
    pub model_sha256: [u8; 32],
    pub tok_sha256: [u8; 32],
    pub scene_id: u16,
    pub card: Vec<usize>,
    pub turns: Vec<Vec<usize>>,
    pub lfsr: u16,
    pub top_k: u16,
    pub generation: u32,
}

/// Indexes kept from a story of `len` tokens. The values are the original
/// positions. A story that fits in `sinks + window` is kept whole.
pub fn keep_indexes(len: usize, sinks: usize, window: usize) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    let sinks = sinks.min(len);
    if sinks.saturating_add(window) >= len {
        return (0..len).collect();
    }
    let mut out: Vec<usize> = (0..sinks).collect();
    let start = len - window;
    out.extend(start..len);
    out
}

pub fn card_len_in_template(len: usize) -> bool {
    (16..=24).contains(&len)
}

/// Prefix and the state card stay. Older turns drop until the rest fit.
/// The boundary may fall in the middle of a turn, and that turn keeps its tail.
pub fn assemble(
    prefix: &[usize],
    card: &[usize],
    turns: &[&[usize]],
    budget: usize,
) -> Result<Vec<usize>, String> {
    if prefix.len().saturating_add(card.len()) > budget {
        return Err(format!(
            "prefix {} plus card {} exceeds budget {budget}",
            prefix.len(),
            card.len()
        ));
    }
    let room = budget - prefix.len() - card.len();
    let mut kept: Vec<usize> = Vec::new();
    for turn in turns.iter().rev() {
        if kept.len() == room {
            break;
        }
        let need = room - kept.len();
        if turn.len() <= need {
            let mut next = turn.to_vec();
            next.extend(kept);
            kept = next;
        } else {
            let mut next = turn[turn.len() - need..].to_vec();
            next.extend(kept);
            kept = next;
            break;
        }
    }
    let mut out = Vec::with_capacity(prefix.len() + card.len() + kept.len());
    out.extend_from_slice(prefix);
    out.extend_from_slice(card);
    out.extend(kept);
    if out.len() > budget {
        return Err(format!(
            "assembled {} tokens above budget {budget}",
            out.len()
        ));
    }
    Ok(out)
}

pub fn encode_save(save: &SessionSave) -> Result<Vec<u8>, String> {
    if save.card.len() > MAX_CARD {
        return Err(format!(
            "card length {} is above {MAX_CARD}",
            save.card.len()
        ));
    }
    if save.turns.len() > MAX_TURNS {
        return Err(format!(
            "turn count {} is above {MAX_TURNS}",
            save.turns.len()
        ));
    }
    let mut body = Vec::new();
    body.extend_from_slice(MAGIC);
    body.push(SAVE_VERSION);
    body.extend_from_slice(&save.model_sha256);
    body.extend_from_slice(&save.tok_sha256);
    body.extend_from_slice(&save.scene_id.to_le_bytes());
    body.extend_from_slice(&save.lfsr.to_le_bytes());
    body.extend_from_slice(&save.top_k.to_le_bytes());
    body.extend_from_slice(&save.generation.to_le_bytes());
    push_ids(&mut body, &save.card)?;
    body.extend_from_slice(&(save.turns.len() as u16).to_le_bytes());
    for turn in &save.turns {
        if turn.len() > MAX_TURN_LEN {
            return Err(format!(
                "turn length {} is above {MAX_TURN_LEN}",
                turn.len()
            ));
        }
        push_ids(&mut body, turn)?;
    }
    let crc = crc16_ccitt(&body, 0xFFFF);
    body.extend_from_slice(&crc.to_le_bytes());
    Ok(body)
}

pub fn decode_save(bytes: &[u8]) -> Result<SessionSave, String> {
    if bytes.len() < MIN_SAVE_BYTES {
        return Err("save is shorter than the header and checksum".to_string());
    }
    let (body, crc_bytes) = bytes.split_at(bytes.len() - 2);
    let stored = u16::from_le_bytes([crc_bytes[0], crc_bytes[1]]);
    let got = crc16_ccitt(body, 0xFFFF);
    if stored != got {
        return Err(format!("save checksum {stored:04X} != {got:04X}"));
    }
    if body.len() < 4 || &body[0..4] != MAGIC {
        return Err("save magic is not A22S".to_string());
    }
    if body[4] != SAVE_VERSION {
        return Err(format!("save version {} is not {SAVE_VERSION}", body[4]));
    }
    let mut i = 5;
    let model_sha256 = read_hash(body, &mut i)?;
    let tok_sha256 = read_hash(body, &mut i)?;
    let scene_id = read_u16(body, &mut i)?;
    let lfsr = read_u16(body, &mut i)?;
    let top_k = read_u16(body, &mut i)?;
    let generation = read_u32(body, &mut i)?;
    let card = read_ids(body, &mut i, MAX_CARD)?;
    let n_turns = read_u16(body, &mut i)? as usize;
    if n_turns > MAX_TURNS {
        return Err(format!("turn count {n_turns} is above {MAX_TURNS}"));
    }
    let mut turns = Vec::with_capacity(n_turns);
    for _ in 0..n_turns {
        turns.push(read_ids(body, &mut i, MAX_TURN_LEN)?);
    }
    if i != body.len() {
        return Err("save has trailing bytes".to_string());
    }
    Ok(SessionSave {
        model_sha256,
        tok_sha256,
        scene_id,
        card,
        turns,
        lfsr,
        top_k,
        generation,
    })
}

/// The caller supplies the hashes of the files it just read. `decode_save`
/// does not know them, so a valid checksum with the wrong checkpoint still
/// decodes, and this rejects it.
pub fn accept_save(
    save: &SessionSave,
    model_sha256: &[u8; 32],
    tok_sha256: &[u8; 32],
) -> Result<(), String> {
    if &save.model_sha256 != model_sha256 {
        return Err("save model hash does not match the weight file".to_string());
    }
    if &save.tok_sha256 != tok_sha256 {
        return Err("save tokenizer hash does not match the tokenizer file".to_string());
    }
    Ok(())
}

pub fn commit_save(slots: &mut [Vec<u8>; 2], mut save: SessionSave) -> Result<(), String> {
    let current = winning_slot(slots);
    let generation = match &current {
        Some((_, prior)) => prior
            .generation
            .checked_add(1)
            .ok_or("save generation wrapped")?,
        None => 1,
    };
    save.generation = generation;
    let bytes = encode_save(&save)?;
    let dest = match current {
        Some((index, _)) => 1 - index,
        None => 0,
    };
    slots[dest] = bytes;
    Ok(())
}

pub fn check() -> Result<String, String> {
    let idx = keep_indexes(300, SINK_COUNT, 112);
    if idx.len() != 116 || idx[..SINK_COUNT] != [0, 1, 2, 3] || *idx.last().unwrap() != 299 {
        return Err(format!("sink window indexes {idx:?}"));
    }
    if keep_indexes(256, SINK_COUNT, 256).len() != LINEAGE_BUDGET {
        return Err("a 256-token story was evicted inside the lineage budget".to_string());
    }
    if !card_len_in_template(16) || card_len_in_template(15) {
        return Err("state card template is 16 to 24 tokens".to_string());
    }
    let prefix = [1_usize, 2, 3, 4];
    let card: Vec<usize> = (0..16).collect();
    let oldest: Vec<usize> = (100..120).collect();
    let newest: Vec<usize> = (200..220).collect();
    let budget = prefix.len() + card.len() + newest.len();
    let kept = assemble(&prefix, &card, &[&oldest, &newest], budget)?;
    if kept.len() != budget || &kept[kept.len() - newest.len()..] != newest.as_slice() {
        return Err("oldest turn was not evicted".to_string());
    }
    let sample = check_save(1, (0..16).collect(), vec![(0..4).collect()], 0xACE1, 1);
    let bytes = encode_save(&sample)?;
    if bytes.len() >= crate::prefix::BYTES_PER_POS {
        return Err("token-id save is large enough to hold one KV position".to_string());
    }
    let loaded = decode_save(&bytes)?;
    if loaded.model_sha256 != CHECK_MODEL || loaded.tok_sha256 != CHECK_TOK {
        return Err("token-id save dropped a hash".to_string());
    }
    accept_save(&loaded, &CHECK_MODEL, &CHECK_TOK)?;
    let mut bad_model = loaded.clone();
    bad_model.model_sha256[0] ^= 0x01;
    if accept_save(&bad_model, &CHECK_MODEL, &CHECK_TOK).is_ok() {
        return Err("a different model hash was accepted".to_string());
    }
    let mut bad_tok = loaded.clone();
    bad_tok.tok_sha256[0] ^= 0x01;
    if accept_save(&bad_tok, &CHECK_MODEL, &CHECK_TOK).is_ok() {
        return Err("a different tokenizer hash was accepted".to_string());
    }
    reject_version_one()?;
    let mut slots = [Vec::new(), Vec::new()];
    commit_save(&mut slots, sample)?;
    commit_save(&mut slots, check_save(2, (0..16).collect(), vec![], 1, 1))?;
    let newer = winning_slot(&slots).ok_or("missing new save")?.0;
    slots[newer].truncate(4);
    let restored = load_save(&slots)?;
    if restored.scene_id != 1
        || restored.generation != 1
        || restored.model_sha256 != CHECK_MODEL
        || restored.tok_sha256 != CHECK_TOK
    {
        return Err(format!(
            "torn save restored scene {} generation {}",
            restored.scene_id, restored.generation
        ));
    }
    Ok(format!(
        "context-check: lineage budget {LINEAGE_BUDGET}, sinks {SINK_COUNT}. A 300-token story keeps {} indexes at window 112. The token-id save is version {SAVE_VERSION} and stores the model SHA-256 and the tokenizer SHA-256. A mismatch is rejected. The record has no KV snapshot. A torn save leaves the previous record. This is not a console resume and not the flagship budget.",
        idx.len()
    ))
}

pub fn load_save(slots: &[Vec<u8>; 2]) -> Result<SessionSave, String> {
    winning_slot(slots)
        .map(|(_, save)| save)
        .ok_or_else(|| "no valid save slot".to_string())
}

fn winning_slot(slots: &[Vec<u8>; 2]) -> Option<(usize, SessionSave)> {
    let mut best: Option<(usize, SessionSave)> = None;
    for (index, slot) in slots.iter().enumerate() {
        let Ok(save) = decode_save(slot) else {
            continue;
        };
        let replace = match &best {
            None => true,
            Some((_, prior)) => save.generation > prior.generation,
        };
        if replace {
            best = Some((index, save));
        }
    }
    best
}

fn check_save(
    scene_id: u16,
    card: Vec<usize>,
    turns: Vec<Vec<usize>>,
    lfsr: u16,
    top_k: u16,
) -> SessionSave {
    SessionSave {
        model_sha256: CHECK_MODEL,
        tok_sha256: CHECK_TOK,
        scene_id,
        card,
        turns,
        lfsr,
        top_k,
        generation: 0,
    }
}

fn reject_version_one() -> Result<(), String> {
    let mut body = Vec::new();
    body.extend_from_slice(MAGIC);
    body.push(1);
    body.resize(MIN_SAVE_BYTES - 2, 0xA5);
    let crc = crc16_ccitt(&body, 0xFFFF);
    body.extend_from_slice(&crc.to_le_bytes());
    match decode_save(&body) {
        Err(e) if e == format!("save version 1 is not {SAVE_VERSION}") => Ok(()),
        Ok(_) => Err("save version 1 was accepted".to_string()),
        Err(e) => Err(format!(
            "save version 1 failed closed for the wrong reason: {e}"
        )),
    }
}

fn push_ids(out: &mut Vec<u8>, ids: &[usize]) -> Result<(), String> {
    if ids.len() > u16::MAX as usize {
        return Err("id list does not fit in u16".to_string());
    }
    out.extend_from_slice(&(ids.len() as u16).to_le_bytes());
    for &id in ids {
        let id = u16::try_from(id).map_err(|_| format!("token id {id} does not fit in u16"))?;
        out.extend_from_slice(&id.to_le_bytes());
    }
    Ok(())
}

fn read_hash(bytes: &[u8], i: &mut usize) -> Result<[u8; 32], String> {
    if *i + 32 > bytes.len() {
        return Err("save ended inside a hash".to_string());
    }
    let mut hash = [0_u8; 32];
    hash.copy_from_slice(&bytes[*i..*i + 32]);
    *i += 32;
    Ok(hash)
}

fn read_u16(bytes: &[u8], i: &mut usize) -> Result<u16, String> {
    if *i + 2 > bytes.len() {
        return Err("save ended inside a u16".to_string());
    }
    let v = u16::from_le_bytes([bytes[*i], bytes[*i + 1]]);
    *i += 2;
    Ok(v)
}

fn read_u32(bytes: &[u8], i: &mut usize) -> Result<u32, String> {
    if *i + 4 > bytes.len() {
        return Err("save ended inside a u32".to_string());
    }
    let v = u32::from_le_bytes([bytes[*i], bytes[*i + 1], bytes[*i + 2], bytes[*i + 3]]);
    *i += 4;
    Ok(v)
}

fn read_ids(bytes: &[u8], i: &mut usize, cap: usize) -> Result<Vec<usize>, String> {
    let n = read_u16(bytes, i)? as usize;
    if n > cap {
        return Err(format!("id list {n} is above {cap}"));
    }
    if *i + n * 2 > bytes.len() {
        return Err("save ended inside an id list".to_string());
    }
    let mut ids = Vec::with_capacity(n);
    for _ in 0..n {
        let id = u16::from_le_bytes([bytes[*i], bytes[*i + 1]]);
        *i += 2;
        ids.push(usize::from(id));
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_keep_sinks_and_the_original_tail() {
        let cases = [(64, 68), (112, 116), (144, 148), (206, 210), (256, 260)];
        for (window, kept) in cases {
            let idx = keep_indexes(300, SINK_COUNT, window);
            assert_eq!(idx.len(), kept);
            assert_eq!(&idx[..SINK_COUNT], &[0, 1, 2, 3]);
            assert_eq!(*idx.last().unwrap(), 299);
            assert!(idx.windows(2).all(|w| w[0] < w[1]));
        }
        assert_eq!(keep_indexes(300, 0, 112).len(), 112);
        assert_eq!(keep_indexes(300, 0, 112)[0], 188);
        assert_eq!(keep_indexes(256, SINK_COUNT, 256).len(), 256);
        assert_eq!(keep_indexes(80, SINK_COUNT, 112).len(), 80);
        assert!(card_len_in_template(16) && card_len_in_template(24));
        assert!(!card_len_in_template(15) && !card_len_in_template(25));
    }

    #[test]
    fn three_turns_drop_the_oldest_and_keep_the_card() {
        let prefix = [1_usize, 2, 3, 4];
        let card: Vec<usize> = (10..26).collect();
        assert!(card_len_in_template(card.len()));
        let turn1: Vec<usize> = (100..120).collect();
        let turn2: Vec<usize> = (200..220).collect();
        let turn3: Vec<usize> = (300..320).collect();
        let budget = prefix.len() + card.len() + turn3.len();
        let got = assemble(&prefix, &card, &[&turn1, &turn2, &turn3], budget).unwrap();
        let mut expect = prefix.to_vec();
        expect.extend(&card);
        expect.extend(&turn3);
        assert_eq!(got, expect);

        let partial = assemble(&prefix, &card, &[&turn1, &turn2, &turn3], budget - 5).unwrap();
        let mut tail = prefix.to_vec();
        tail.extend(&card);
        tail.extend(&turn3[5..]);
        assert_eq!(partial, tail);
        assert!(assemble(&prefix, &card, &[], prefix.len() + card.len() - 1).is_err());
    }

    #[test]
    fn a_version_one_body_and_a_mismatched_hash_are_rejected() {
        assert!(decode_save(&[0; 84]).is_err());
        reject_version_one().unwrap();
        let empty = check_save(1, Vec::new(), Vec::new(), 0xACE1, 1);
        let bytes = encode_save(&empty).unwrap();
        assert_eq!(bytes.len(), MIN_SAVE_BYTES);
        let loaded = decode_save(&bytes).unwrap();
        accept_save(&loaded, &CHECK_MODEL, &CHECK_TOK).unwrap();
        let mut bad = loaded.clone();
        bad.tok_sha256[31] ^= 0x01;
        let encoded = encode_save(&bad).unwrap();
        let decoded = decode_save(&encoded).unwrap();
        let err = accept_save(&decoded, &CHECK_MODEL, &CHECK_TOK).unwrap_err();
        assert!(err.contains("tokenizer hash"));
        let mut wrong_model = loaded;
        wrong_model.model_sha256[0] ^= 0x01;
        let err = accept_save(&wrong_model, &CHECK_MODEL, &CHECK_TOK).unwrap_err();
        assert!(err.contains("model hash"));
        let mut trailed = bytes[..bytes.len() - 2].to_vec();
        trailed.push(0x5A);
        let crc = crc16_ccitt(&trailed, 0xFFFF);
        trailed.extend_from_slice(&crc.to_le_bytes());
        match decode_save(&trailed) {
            Err(err) => assert!(err.contains("trailing"), "{err}"),
            Ok(_) => panic!("trailing bytes were accepted"),
        }
    }

    #[test]
    fn a_torn_new_slot_leaves_the_previous_save() {
        let mut slots = [Vec::new(), Vec::new()];
        let first = check_save(
            7,
            (0..16).collect(),
            vec![(0..8).collect(), (8..16).collect()],
            0xACE1,
            1,
        );
        commit_save(&mut slots, first).unwrap();
        let second = check_save(9, (1..17).collect(), vec![(20..28).collect()], 0x1234, 4);
        commit_save(&mut slots, second).unwrap();
        let loaded = load_save(&slots).unwrap();
        assert_eq!(loaded.scene_id, 9);
        assert_eq!(loaded.generation, 2);
        assert_eq!(loaded.lfsr, 0x1234);
        let newer = if decode_save(&slots[0]).map(|s| s.generation) == Ok(2) {
            0
        } else {
            1
        };
        slots[newer].pop();
        let restored = load_save(&slots).unwrap();
        assert_eq!(restored.scene_id, 7);
        assert_eq!(restored.generation, 1);
        assert_eq!(restored.turns.len(), 2);
        assert_eq!(restored.model_sha256, CHECK_MODEL);
        assert_eq!(restored.tok_sha256, CHECK_TOK);
        let detail = check().unwrap();
        assert!(detail.contains("version 2"));
        assert!(detail.contains("mismatch is rejected"));
        assert!(detail.contains("no KV"));
        let mut flipped = slots[1 - newer].clone();
        let last = flipped.len() - 3;
        flipped[last] ^= 0x01;
        assert!(decode_save(&flipped).is_err());
    }

    #[test]
    fn reloaded_lineage_context_repeats_the_next_16_tokens() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model_path = root.join("models/stories260K.bin");
        let tok_path = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model_path, &tok_path]) {
            return;
        }
        let scratch_dir = crate::scratch::Scratch::new("context").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        crate::convert::convert_stock(&model_path, &tok_path, &dir, false, false).unwrap();
        let model_sha = crate::sfc::sha256_bytes(
            &crate::sfc::read_capped(&model_path, crate::convert::MODEL_READ_CAP).unwrap(),
        );
        let tok_sha = crate::sfc::sha256_bytes(
            &crate::sfc::read_capped(&tok_path, crate::convert::TOK_READ_CAP).unwrap(),
        );
        let tok = crate::ref_model::Tokenizer::load(&tok_path).unwrap();
        let mut model = crate::ref_model::IntTransformer::load(&dir).unwrap();
        let prefix = tok.encode("Once upon a time", true, false);
        let card: Vec<usize> = vec![1; 16];
        let assembled = assemble(&prefix, &card, &[], LINEAGE_BUDGET).unwrap();
        let first = greedy_tokens(&mut model, &assembled, 16);
        let save = SessionSave {
            model_sha256: model_sha,
            tok_sha256: tok_sha,
            scene_id: 1,
            card: card.clone(),
            turns: vec![],
            lfsr: 0xACE1,
            top_k: 1,
            generation: 0,
        };
        let mut slots = [Vec::new(), Vec::new()];
        commit_save(&mut slots, save).unwrap();
        let loaded = load_save(&slots).unwrap();
        accept_save(&loaded, &model_sha, &tok_sha).unwrap();
        let mut bad = loaded.clone();
        bad.model_sha256[0] ^= 0x01;
        assert!(accept_save(&bad, &model_sha, &tok_sha).is_err());
        assert_eq!(loaded.card, card);
        assert_eq!(loaded.top_k, 1);
        let again = assemble(&prefix, &loaded.card, &[], LINEAGE_BUDGET).unwrap();
        assert_eq!(again, assembled);
        model.reset_cache();
        let second = greedy_tokens(&mut model, &again, 16);
        assert_eq!(second, first);
    }

    fn greedy_tokens(
        model: &mut crate::ref_model::IntTransformer,
        prompt: &[usize],
        steps: usize,
    ) -> Vec<usize> {
        let mut logits = Vec::new();
        for (pos, &id) in prompt.iter().enumerate() {
            logits = model.forward(id, pos);
        }
        let mut out = Vec::with_capacity(steps);
        for pos in (prompt.len()..).take(steps) {
            let (next, _) = model.sample_next(&logits, 1, 16, 0xACE1, &[], false);
            out.push(next);
            logits = model.forward(next, pos);
        }
        out
    }
}
