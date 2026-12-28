//! Long-position fidelity and the three resume paths on the host reference.
//!
//! One teacher-forced run compares the float and integer references through
//! position 255. Cold fill, a resident prefix blob, and a token-id replay
//! then produce the same 16 greedy tokens. The replay runs every token
//! again. It is not a warm hit. The token-id save holds no KV. It stores the
//! model SHA-256 and the tokenizer SHA-256, and a mismatch is rejected before
//! any forward. On-cart DRY is not in this check.

use std::path::Path;
use std::time::Instant;

use crate::context::{self, SessionSave};
use crate::convert::convert_stock;
use crate::prefix::{self, PrefixBlob};
use crate::ref_model::{
    FloatTransformer, IntTransformer, Q_QK, Tokenizer, crc16_ccitt, softmax_f64,
};
use crate::sfc::{
    read_capped, sha256_bytes, sha256_hex, EXPECTED_MODEL_SHA256, EXPECTED_TOK_SHA256,
};

const STEPS: usize = 256;
const WINDOW: usize = 48;
const GEN_STEPS: usize = 16;
const PROMPT: &str = "Once upon a time";

pub struct StressReceipt {
    pub steps: usize,
    pub early_top1: usize,
    pub late_top1: usize,
    pub early_kl: f64,
    pub late_kl: f64,
    pub max_kl: f64,
    pub residual_sat: usize,
    pub cold_forwards: usize,
    pub resident_forwards: usize,
    pub replay_forwards: usize,
    pub cold_ns: u128,
    pub resident_ns: u128,
    pub replay_ns: u128,
    pub generated: usize,
}

pub fn check() -> Result<String, String> {
    let label = path_label("replay")?;
    if label == path_label("resident")? || !label.contains("not a warm hit") {
        return Err("token-id replay was labeled as a warm hit".to_string());
    }
    if path_label("cold")? == label {
        return Err("cold fill and replay share a label".to_string());
    }
    bound_hash(&[0x11; 32], &[0x11; 32])?;
    if bound_hash(&[0x11; 32], &[0x22; 32]).is_ok() {
        return Err("a different model hash was accepted as an exact prefix hit".to_string());
    }
    let model_hash = [0x11_u8; 32];
    let tok_hash = [0x22_u8; 32];
    let save = SessionSave {
        model_sha256: model_hash,
        tok_sha256: tok_hash,
        scene_id: 1,
        card: (0..16).collect(),
        turns: vec![(0..4).collect()],
        lfsr: 0xACE1,
        top_k: 1,
        generation: 0,
    };
    let bytes = context::encode_save(&save)?;
    if bytes.len() >= prefix::BYTES_PER_POS {
        return Err("token-id save is large enough to hold one KV position".to_string());
    }
    let loaded = context::decode_save(&bytes)?;
    if loaded.card.len() != 16 || loaded.turns.len() != 1 {
        return Err("token-id save did not round-trip".to_string());
    }
    if loaded.model_sha256 != model_hash || loaded.tok_sha256 != tok_hash {
        return Err("token-id save dropped a hash".to_string());
    }
    context::accept_save(&loaded, &model_hash, &tok_hash)?;
    let mut bad_model = loaded.clone();
    bad_model.model_sha256[0] ^= 0x01;
    if context::accept_save(&bad_model, &model_hash, &tok_hash).is_ok() {
        return Err("token-id replay accepted a different model hash".to_string());
    }
    let mut bad_tok = loaded.clone();
    bad_tok.tok_sha256[0] ^= 0x01;
    if context::accept_save(&bad_tok, &model_hash, &tok_hash).is_ok() {
        return Err("token-id replay accepted a different tokenizer hash".to_string());
    }
    let mut old = Vec::from(&b"A22S"[..]);
    old.push(1);
    old.resize(83, 0xA5);
    let old_crc = crc16_ccitt(&old, 0xFFFF);
    old.extend_from_slice(&old_crc.to_le_bytes());
    match context::decode_save(&old) {
        Err(e) if e.contains("save version 1 is not 2") => {}
        Ok(_) => return Err("save version 1 was accepted".to_string()),
        Err(e) => {
            return Err(format!(
                "save version 1 failed closed for the wrong reason: {e}"
            ));
        }
    }
    let mut wrong_magic = b"RKV1".to_vec();
    wrong_magic.resize(83, 0);
    let crc = crc16_ccitt(&wrong_magic, 0xFFFF);
    wrong_magic.extend_from_slice(&crc.to_le_bytes());
    match context::decode_save(&wrong_magic) {
        Err(e) if e.contains("not A22S") => {}
        Ok(_) => return Err("a prefix blob was accepted as a token-id save".to_string()),
        Err(e) => {
            return Err(format!(
                "a prefix blob failed closed for the wrong reason: {e}"
            ));
        }
    }
    let mut slots = [Vec::new(), Vec::new()];
    context::commit_save(&mut slots, save)?;
    context::commit_save(
        &mut slots,
        SessionSave {
            model_sha256: model_hash,
            tok_sha256: tok_hash,
            scene_id: 2,
            card: (1..17).collect(),
            turns: vec![],
            lfsr: 1,
            top_k: 1,
            generation: 0,
        },
    )?;
    let newer = context::load_save(&slots)?.generation;
    let newer_index = if context::decode_save(&slots[0]).map(|s| s.generation) == Ok(newer) {
        0
    } else {
        1
    };
    slots[newer_index].truncate(4);
    let restored = context::load_save(&slots)?;
    if restored.scene_id != 1 || restored.generation != 1 {
        return Err("a torn save did not leave the previous record".to_string());
    }
    Ok(
        "stress-check: 256 teacher-forced positions, windows of 48. Cold fill, a resident prefix blob, and a token-id replay are different paths. Replay is not a warm hit. A prefix blob is not a save. A torn save leaves the previous record. The token-id save holds no KV. It stores the model SHA-256 and the tokenizer SHA-256, and a mismatch is rejected. On-cart DRY is not in this check. This is not a console resume. #18 stays open."
            .to_string(),
    )
}

pub fn measure(model_path: &Path, tok_path: &Path) -> Result<StressReceipt, String> {
    let temp = crate::scratch::Scratch::new("stress")?;
    let model_bytes = read_capped(model_path, crate::convert::MODEL_READ_CAP)?;
    let tok_bytes = read_capped(tok_path, crate::convert::TOK_READ_CAP)?;
    if sha256_hex(&model_bytes) != EXPECTED_MODEL_SHA256 {
        return Err("stress receipt requires the pinned stories260K hash".to_string());
    }
    if sha256_hex(&tok_bytes) != EXPECTED_TOK_SHA256 {
        return Err("stress receipt requires the pinned tok512 hash".to_string());
    }
    let model_hash = sha256_bytes(&model_bytes);
    let tok_hash = sha256_bytes(&tok_bytes);
    convert_stock(model_path, tok_path, temp.path(), false, false)?;
    score(temp.path(), model_path, tok_path, model_hash, tok_hash)
}

pub fn format_receipt(r: &StressReceipt) -> String {
    let cold_ms = (r.cold_ns as f64) / 1_000_000.0;
    let resident_ms = (r.resident_ns as f64) / 1_000_000.0;
    let replay_ms = (r.replay_ns as f64) / 1_000_000.0;
    format!(
        "stress: teacher-forced float versus int8 for {} positions on one prompt. First {WINDOW} positions, top-1 {}/{WINDOW}, mean KL {:.6}. Last {WINDOW} positions, top-1 {}/{WINDOW}, mean KL {:.6}. Max KL {:.6}. Residual saturation {}. Cold fill ran {} forwards in {cold_ms:.3} ms. Resident prefix blob ran {} forward in {resident_ms:.3} ms. Token-id replay ran {} forwards in {replay_ms:.3} ms and rebuilt KV from token ids. Replay is not a warm hit. {} greedy tokens matched on all three paths. The token-id save holds no KV. It stores the model SHA-256 and the tokenizer SHA-256, and a mismatch is rejected. Host integer reference, not a console time. On-cart DRY is not in this receipt. #18 stays open.",
        r.steps,
        r.early_top1,
        r.early_kl,
        r.late_top1,
        r.late_kl,
        r.max_kl,
        r.residual_sat,
        r.cold_forwards,
        r.resident_forwards,
        r.replay_forwards,
        r.generated
    )
}

fn score(
    tables: &Path,
    model_path: &Path,
    tok_path: &Path,
    hash: [u8; 32],
    tok_hash: [u8; 32],
) -> Result<StressReceipt, String> {
    let tok = Tokenizer::load(tok_path)?;
    let mut float_model = FloatTransformer::load(model_path)?;
    let mut model = IntTransformer::load(tables)?;
    let fidelity = long_fidelity(&mut float_model, &mut model, &tok)?;
    let ids = tok.encode(PROMPT, true, false);
    if ids.len() < 2 || ids.len() + GEN_STEPS > crate::ref_model::MAX_POS {
        return Err(format!("stress prompt is {} tokens", ids.len()));
    }
    let cold = cold_path(&mut model, &ids)?;
    let packed = model.pack_prefix_kv(ids.len())?;
    let blob = prefix::encode_blob(&PrefixBlob {
        prefix_len: ids.len(),
        token_crc: token_crc(&ids)?,
        model_sha256: hash,
        packed,
    })?;
    let mut bad_hash = hash;
    bad_hash[0] ^= 0x01;
    if resident_path(&mut model, &ids, &blob, bad_hash).is_ok() {
        return Err("resident path accepted a different model hash".to_string());
    }
    let resident = resident_path(&mut model, &ids, &blob, hash)?;
    let mut bad_tok = tok_hash;
    bad_tok[0] ^= 0x01;
    if replay_path(&mut model, &ids, &hash, &tok_hash, &hash, &bad_tok).is_ok() {
        return Err("token-id replay accepted a different tokenizer hash".to_string());
    }
    if replay_path(&mut model, &ids, &hash, &tok_hash, &bad_hash, &tok_hash).is_ok() {
        return Err("token-id replay accepted a different model hash".to_string());
    }
    let replay = replay_path(&mut model, &ids, &hash, &tok_hash, &hash, &tok_hash)?;
    if resident.tokens != cold.tokens
        || replay.tokens != cold.tokens
        || resident.kv_pre != cold.kv_pre
        || replay.kv_pre != cold.kv_pre
        || resident.kv_post != cold.kv_post
        || replay.kv_post != cold.kv_post
    {
        return Err(
            "cold fill, resident prefix, and token-id replay disagreed on tokens or KV".to_string(),
        );
    }
    if resident.forwards != 1 || replay.forwards != cold.forwards {
        return Err(format!(
            "path forwards were cold {} resident {} replay {}",
            cold.forwards, resident.forwards, replay.forwards
        ));
    }
    Ok(StressReceipt {
        steps: fidelity.steps,
        early_top1: fidelity.early_top1,
        late_top1: fidelity.late_top1,
        early_kl: fidelity.early_kl,
        late_kl: fidelity.late_kl,
        max_kl: fidelity.max_kl,
        residual_sat: fidelity.residual_sat,
        cold_forwards: cold.forwards,
        resident_forwards: resident.forwards,
        replay_forwards: replay.forwards,
        cold_ns: cold.prefill_ns,
        resident_ns: resident.prefill_ns,
        replay_ns: replay.prefill_ns,
        generated: GEN_STEPS,
    })
}

struct Fidelity {
    steps: usize,
    early_top1: usize,
    late_top1: usize,
    early_kl: f64,
    late_kl: f64,
    max_kl: f64,
    residual_sat: usize,
}

fn long_fidelity(
    float_model: &mut FloatTransformer,
    int_model: &mut IntTransformer,
    tok: &Tokenizer,
) -> Result<Fidelity, String> {
    float_model.reset_cache();
    int_model.reset_cache();
    let mut seq = tok.encode(PROMPT, true, false);
    if seq.is_empty() {
        return Err("stress prompt encoded empty".to_string());
    }
    let mut pending = 0_usize;
    let mut early_top1 = 0_usize;
    let mut late_top1 = 0_usize;
    let mut early_kl = 0.0_f64;
    let mut late_kl = 0.0_f64;
    let mut early_n = 0_usize;
    let mut late_n = 0_usize;
    let mut max_kl = 0.0_f64;
    for pos in 0..STEPS {
        if pos == seq.len() {
            seq.push(pending);
        }
        let tid = seq[pos];
        let f_logits = float_model.forward(tid, pos);
        let i_logits_q9 = int_model.forward(tid, pos);
        let i_logits_f: Vec<f64> = i_logits_q9
            .iter()
            .map(|&v| (v as f64) / f64::from(1_i32 << Q_QK))
            .collect();
        let f_top1 = f_logits
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .ok_or("float logits were empty")?;
        let i_top1 = i_logits_q9
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
            .map(|(i, _)| i)
            .ok_or("int logits were empty")?;
        let p_f = softmax_f64(&f_logits.iter().map(|&v| v as f64).collect::<Vec<_>>());
        let p_i = softmax_f64(&i_logits_f);
        let kl: f64 = p_f
            .iter()
            .zip(p_i.iter())
            .map(|(&pf, &pi)| pf * ((pf + 1e-12) / (pi + 1e-12)).ln())
            .sum();
        let kl = kl.max(0.0);
        if kl > max_kl {
            max_kl = kl;
        }
        if pos < WINDOW {
            early_n += 1;
            if f_top1 == i_top1 {
                early_top1 += 1;
            }
            early_kl += kl;
        }
        if pos >= STEPS - WINDOW {
            late_n += 1;
            if f_top1 == i_top1 {
                late_top1 += 1;
            }
            late_kl += kl;
        }
        pending = f_top1;
    }
    if early_n != WINDOW || late_n != WINDOW {
        return Err(format!("fidelity windows were {early_n} and {late_n}"));
    }
    Ok(Fidelity {
        steps: STEPS,
        early_top1,
        late_top1,
        early_kl: early_kl / (WINDOW as f64),
        late_kl: late_kl / (WINDOW as f64),
        max_kl,
        residual_sat: int_model.residual_sat,
    })
}

struct Pass {
    forwards: usize,
    prefill_ns: u128,
    kv_pre: u16,
    kv_post: u16,
    tokens: Vec<usize>,
}

fn cold_path(model: &mut IntTransformer, ids: &[usize]) -> Result<Pass, String> {
    model.reset_cache();
    let started = Instant::now();
    let logits = prefill_all(model, ids)?;
    let prefill_ns = started.elapsed().as_nanos();
    let kv_pre = model.kv_crc16();
    let tokens = greedy(model, logits, ids.len());
    Ok(Pass {
        forwards: ids.len(),
        prefill_ns,
        kv_pre,
        kv_post: model.kv_crc16(),
        tokens,
    })
}

fn resident_path(
    model: &mut IntTransformer,
    ids: &[usize],
    blob: &[u8],
    hash: [u8; 32],
) -> Result<Pass, String> {
    let decoded = prefix::decode_blob(blob)?;
    bound_hash(&decoded.model_sha256, &hash)?;
    if decoded.prefix_len != ids.len() || decoded.token_crc != token_crc(ids)? {
        return Err("resident blob does not match these token ids".to_string());
    }
    let started = Instant::now();
    let got = model.unpack_prefix_kv(&decoded.packed)?;
    if got != ids.len() {
        return Err("resident prefix length disagrees with the header".to_string());
    }
    let last = ids.len() - 1;
    let logits = model.forward(ids[last], last);
    let prefill_ns = started.elapsed().as_nanos();
    let kv_pre = model.kv_crc16();
    let tokens = greedy(model, logits, ids.len());
    Ok(Pass {
        forwards: 1,
        prefill_ns,
        kv_pre,
        kv_post: model.kv_crc16(),
        tokens,
    })
}

fn replay_path(
    model: &mut IntTransformer,
    ids: &[usize],
    stored_model: &[u8; 32],
    stored_tok: &[u8; 32],
    expect_model: &[u8; 32],
    expect_tok: &[u8; 32],
) -> Result<Pass, String> {
    let mut slots = [Vec::new(), Vec::new()];
    context::commit_save(
        &mut slots,
        SessionSave {
            model_sha256: *stored_model,
            tok_sha256: *stored_tok,
            scene_id: 1,
            card: Vec::new(),
            turns: vec![ids.to_vec()],
            lfsr: 0xACE1,
            top_k: 1,
            generation: 0,
        },
    )?;
    let saved_len = slots.iter().map(Vec::len).max().unwrap_or(0);
    if saved_len == 0 || saved_len >= prefix::BYTES_PER_POS {
        return Err("token-id replay save is large enough to hold one KV position".to_string());
    }
    let loaded = context::load_save(&slots)?;
    // A mismatched checkpoint is not a resume. Reject it before any forward.
    context::accept_save(&loaded, expect_model, expect_tok)?;
    let saved = loaded
        .turns
        .first()
        .ok_or("token-id replay lost the prompt")?
        .clone();
    if saved != ids {
        return Err("token-id replay restored different ids".to_string());
    }
    model.reset_cache();
    let started = Instant::now();
    let logits = prefill_all(model, &saved)?;
    let prefill_ns = started.elapsed().as_nanos();
    let kv_pre = model.kv_crc16();
    let tokens = greedy(model, logits, saved.len());
    Ok(Pass {
        forwards: saved.len(),
        prefill_ns,
        kv_pre,
        kv_post: model.kv_crc16(),
        tokens,
    })
}

fn prefill_all(model: &mut IntTransformer, ids: &[usize]) -> Result<Vec<i16>, String> {
    let mut logits = Vec::new();
    for (pos, &id) in ids.iter().enumerate() {
        logits = model.forward(id, pos);
    }
    Ok(logits)
}

fn greedy(model: &mut IntTransformer, mut logits: Vec<i16>, start: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(GEN_STEPS);
    for pos in (start..).take(GEN_STEPS) {
        let (next, _) = model.sample_next(&logits, 1, 16, 0xACE1, &[], false);
        out.push(next);
        logits = model.forward(next, pos);
    }
    out
}

fn path_label(kind: &str) -> Result<&'static str, String> {
    match kind {
        "cold" => Ok("cold fill"),
        "resident" => Ok("resident prefix blob"),
        "replay" => Ok("token-id replay, not a warm hit"),
        _ => Err(format!("unknown resume path {kind}")),
    }
}

fn bound_hash(got: &[u8; 32], expected: &[u8; 32]) -> Result<(), String> {
    if got != expected {
        return Err("model hash does not match the weight file".to_string());
    }
    Ok(())
}

fn token_crc(ids: &[usize]) -> Result<u16, String> {
    let mut crc = 0xFFFF_u16;
    for &id in ids {
        let id = u16::try_from(id).map_err(|_| format!("token id {id} does not fit u16"))?;
        crc = crate::ref_model::crc16_update_token(crc, id);
    }
    Ok(crc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_blob_is_not_a_save_and_replay_is_not_a_warm_hit() {
        let detail = check().expect("stress rule");
        assert!(detail.contains("not a warm hit"));
        assert!(detail.contains("holds no KV"));
        assert!(detail.contains("mismatch is rejected"));
        assert!(detail.contains("On-cart DRY is not"));
        assert!(detail.contains("#18 stays open"));
    }

    #[test]
    fn long_positions_match_across_cold_resident_and_replay() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model_path = root.join("models/stories260K.bin");
        let tok_path = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model_path, &tok_path]) {
            return;
        }
        let receipt = measure(&model_path, &tok_path).expect("stress receipt");
        assert_eq!(receipt.steps, STEPS);
        assert_eq!(receipt.generated, GEN_STEPS);
        assert_eq!(receipt.cold_forwards, 5);
        assert_eq!(receipt.resident_forwards, 1);
        assert_eq!(receipt.replay_forwards, 5);
        assert_eq!(receipt.early_top1, 48);
        assert_eq!(receipt.late_top1, 46);
        assert_eq!(receipt.residual_sat, 0);
        assert_eq!(format!("{:.6}", receipt.early_kl), "0.003016");
        assert_eq!(format!("{:.6}", receipt.late_kl), "0.004523");
        assert_eq!(format!("{:.6}", receipt.max_kl), "0.050151");
        let text = format_receipt(&receipt);
        assert!(text.contains("not a warm hit"));
        assert!(text.contains("holds no KV"));
        assert!(text.contains("mismatch is rejected"));
        assert!(text.contains("not a console time"));
        assert!(text.contains("#18 stays open"));
    }

    #[test]
    fn measure_rejects_a_non_file_and_an_oversize_read() {
        let err = match measure(Path::new("."), Path::new(".")) {
            Err(err) => err,
            Ok(_) => panic!("measure accepted a directory"),
        };
        assert!(err.contains("not a regular file"), "{err}");
        let scratch_dir = crate::scratch::Scratch::new("stress-cap").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let model = dir.join("model.bin");
        let tok = dir.join("tok.bin");
        std::fs::write(&tok, [0_u8; 4]).unwrap();
        let file = std::fs::File::create(&model).unwrap();
        file.set_len((crate::convert::MODEL_READ_CAP as u64) + 1)
            .unwrap();
        drop(file);
        let err = match measure(&model, &tok) {
            Err(err) => err,
            Ok(_) => panic!("measure accepted an oversize model"),
        };
        assert!(err.contains("byte cap"), "{err}");
        std::fs::write(&model, [0_u8; 4]).unwrap();
        let tok_file = std::fs::File::create(&tok).unwrap();
        tok_file
            .set_len((crate::convert::TOK_READ_CAP as u64) + 1)
            .unwrap();
        drop(tok_file);
        let err = match measure(&model, &tok) {
            Err(err) => err,
            Ok(_) => panic!("measure accepted an oversize tokenizer"),
        };
        assert!(err.contains("byte cap"), "{err}");
    }
}
