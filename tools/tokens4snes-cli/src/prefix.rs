//! Lineage KV prefix blob on the host integer reference.
//!
//! A fixed scene prefix is prefilled once. The blob stores the int8 K and V
//! for those positions, 340 bytes each, plus the model hash, a version, the
//! length, and the CRC of the prefix token ids. Resume copies the blob into
//! a cleared cache and runs the last prefix token once to recover the logits.
//! That token rewrites its own slot with the same bytes. The next 32 greedy
//! tokens match a cold prefill. The fixed-scene diagnostic reads
//! this format from a ROM bank. The host receipt here times only Rust.

use std::path::Path;
use std::time::Instant;

use crate::convert::convert_stock;
use crate::ref_model::{
    crc16_ccitt, crc16_update_token, IntTransformer, Tokenizer, MAX_POS,
};
use crate::sfc::{read_capped, sha256_hex, EXPECTED_MODEL_SHA256};

pub const BYTES_PER_POS: usize = 340;
pub const BLOB_VERSION: u8 = 1;
pub const GEN_STEPS: usize = 32;
const LAYERS: u8 = 5;
const HEADER: usize = 44;
const MAGIC: &[u8; 4] = b"RKV1";

const PREFIXES: [(&str, &str); 3] = [
    ("once_upon", "Once upon a time"),
    ("one_day", "One day, a little"),
    ("lily_had", "Lily had a"),
];

pub struct PrefixBlob {
    pub prefix_len: usize,
    pub token_crc: u16,
    pub model_sha256: [u8; 32],
    pub packed: Vec<u8>,
}

pub struct PrefixReceipt {
    pub prefixes: usize,
    pub generated: usize,
    pub blob_bytes: usize,
    pub cold_ns_per: u128,
    pub warm_ns_per: u128,
}

pub fn check() -> Result<String, String> {
    if BYTES_PER_POS != 5 * 68 {
        return Err(format!(
            "lineage prefix is {BYTES_PER_POS} bytes, expected 340"
        ));
    }
    let hash = [0x11_u8; 32];
    let packed = vec![0_u8; BYTES_PER_POS];
    let blob = encode_blob(&PrefixBlob {
        prefix_len: 1,
        token_crc: 0x1234,
        model_sha256: hash,
        packed: packed.clone(),
    })?;
    let decoded = decode_blob(&blob)?;
    if decoded.prefix_len != 1 || decoded.token_crc != 0x1234 || decoded.packed != packed {
        return Err("prefix blob did not round-trip".to_string());
    }
    if decoded.model_sha256 != hash {
        return Err("prefix blob dropped the model hash".to_string());
    }
    let mut torn = blob.clone();
    let last = torn.len() - 3;
    torn[last] ^= 0x01;
    if decode_blob(&torn).is_ok() {
        return Err("a flipped prefix byte was accepted".to_string());
    }
    let mut extra = blob.clone();
    extra.push(0);
    if decode_blob(&extra).is_ok() {
        return Err("trailing prefix bytes were accepted".to_string());
    }
    if decode_blob(&blob[..blob.len() - 1]).is_ok() {
        return Err("a short prefix blob was accepted".to_string());
    }
    let mut bad_magic = blob.clone();
    bad_magic[0] = b'X';
    if decode_blob(&bad_magic).is_ok() {
        return Err("a bad prefix magic was accepted".to_string());
    }
    let mut bad_version = blob.clone();
    bad_version[4] = 2;
    if decode_blob(&bad_version).is_ok() {
        return Err("prefix version 2 was accepted".to_string());
    }
    if encode_blob(&PrefixBlob {
        prefix_len: 0,
        token_crc: 0,
        model_sha256: hash,
        packed: Vec::new(),
    })
    .is_ok()
    {
        return Err("an empty prefix was encoded".to_string());
    }
    if encode_blob(&PrefixBlob {
        prefix_len: 2,
        token_crc: 0,
        model_sha256: hash,
        packed,
    })
    .is_ok()
    {
        return Err("a prefix length that disagrees with the payload was encoded".to_string());
    }
    Ok(
        "prefix-check: lineage blob is 340 bytes per position, version 1, with the model hash and the prefix-id CRC. A bad CRC is rejected. This is not a ROM bank and not a DMA time. The flagship size and the hardware match are not in this check."
            .to_string(),
    )
}

pub fn measure(model_path: &Path, tok_path: &Path) -> Result<PrefixReceipt, String> {
    let temp = crate::scratch::Scratch::new("prefix")?;
    let model_bytes = read_capped(model_path, crate::convert::MODEL_READ_CAP)?;
    let hash = hash_bytes(&sha256_hex(&model_bytes))?;
    if sha256_hex(&model_bytes) != EXPECTED_MODEL_SHA256 {
        return Err("prefix receipt requires the pinned stories260K hash".to_string());
    }
    convert_stock(model_path, tok_path, temp.path(), false, false)?;
    score_prefixes(temp.path(), tok_path, hash)
}

pub fn format_receipt(r: &PrefixReceipt) -> String {
    let cold_ms = (r.cold_ns_per as f64) / 1_000_000.0;
    let warm_ms = (r.warm_ns_per as f64) / 1_000_000.0;
    let cold_s = (r.cold_ns_per as f64) / 1_000_000_000.0;
    let warm_s = (r.warm_ns_per as f64) / 1_000_000_000.0;
    format!(
        "prefix: lineage, {} prefixes, {} greedy tokens. Blob bytes {}. Cold prefill is {cold_ms:.3} ms per prefix ({cold_s:.6} s). Resume, copy plus the last token, is {warm_ms:.3} ms per prefix ({warm_s:.6} s). Token ids and the KV CRC matched on each prefix. Host integer reference, not a console time. This blob is not placed in a ROM bank. DMA time and the hardware match are not in this receipt. The flagship size is not in this receipt.",
        r.prefixes, r.generated, r.blob_bytes
    )
}

fn score_prefixes(tables: &Path, tok_path: &Path, hash: [u8; 32]) -> Result<PrefixReceipt, String> {
    let tok = Tokenizer::load(tok_path)?;
    let mut model = IntTransformer::load(tables)?;
    let mut cold_ns = 0_u128;
    let mut warm_ns = 0_u128;
    let mut blob_bytes = 0_usize;
    for (name, text) in PREFIXES {
        let ids = tok.encode(text, true, false);
        if ids.len() < 2 || ids.len() > MAX_POS - GEN_STEPS {
            return Err(format!(
                "{name} is {} tokens; need 2 to {}",
                ids.len(),
                MAX_POS - GEN_STEPS
            ));
        }
        let cold = cold_path(&mut model, &ids)?;
        let packed = model.pack_prefix_kv(ids.len())?;
        let blob = encode_blob(&PrefixBlob {
            prefix_len: ids.len(),
            token_crc: token_crc(&ids)?,
            model_sha256: hash,
            packed,
        })?;
        blob_bytes += blob.len();
        let warm = warm_path(&mut model, &ids, &blob, hash)?;
        if warm.tokens != cold.tokens || warm.kv_pre != cold.kv_pre || warm.kv_post != cold.kv_post
        {
            return Err(format!(
                "{name} resume diverged: tokens {} vs {}, kv {:04X}/{:04X} vs {:04X}/{:04X}",
                warm.tokens.len(),
                cold.tokens.len(),
                warm.kv_pre,
                warm.kv_post,
                cold.kv_pre,
                cold.kv_post
            ));
        }
        cold_ns += cold.prefill_ns;
        warm_ns += warm.prefill_ns;
    }
    let n = PREFIXES.len() as u128;
    Ok(PrefixReceipt {
        prefixes: PREFIXES.len(),
        generated: GEN_STEPS,
        blob_bytes,
        cold_ns_per: cold_ns / n,
        warm_ns_per: warm_ns / n,
    })
}

struct Pass {
    prefill_ns: u128,
    kv_pre: u16,
    kv_post: u16,
    tokens: Vec<usize>,
}

fn cold_path(model: &mut IntTransformer, ids: &[usize]) -> Result<Pass, String> {
    model.reset_cache();
    let started = Instant::now();
    let logits = prefill(model, ids)?;
    let prefill_ns = started.elapsed().as_nanos();
    let kv_pre = model.kv_crc16();
    let tokens = greedy(model, logits, ids.len());
    Ok(Pass {
        prefill_ns,
        kv_pre,
        kv_post: model.kv_crc16(),
        tokens,
    })
}

fn warm_path(
    model: &mut IntTransformer,
    ids: &[usize],
    blob: &[u8],
    hash: [u8; 32],
) -> Result<Pass, String> {
    let decoded = decode_blob(blob)?;
    if decoded.model_sha256 != hash {
        return Err("prefix blob model hash does not match the weight file".to_string());
    }
    if decoded.token_crc != token_crc(ids)? || decoded.prefix_len != ids.len() {
        return Err("prefix blob does not match these token ids".to_string());
    }
    let started = Instant::now();
    let got = model.unpack_prefix_kv(&decoded.packed)?;
    if got != ids.len() {
        return Err("unpacked prefix length disagrees with the header".to_string());
    }
    let last = ids.len() - 1;
    let logits = model.forward(ids[last], last);
    let prefill_ns = started.elapsed().as_nanos();
    let kv_pre = model.kv_crc16();
    let tokens = greedy(model, logits, ids.len());
    Ok(Pass {
        prefill_ns,
        kv_pre,
        kv_post: model.kv_crc16(),
        tokens,
    })
}

fn prefill(model: &mut IntTransformer, ids: &[usize]) -> Result<Vec<i16>, String> {
    let last = ids.len() - 1;
    let mut logits = Vec::new();
    for (pos, &id) in ids.iter().enumerate() {
        if pos == last {
            logits = model.forward(id, pos);
        } else {
            let _ = model.forward_skip_logits(id, pos);
        }
    }
    Ok(logits)
}

pub(crate) fn greedy(model: &mut IntTransformer, mut logits: Vec<i16>, start: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(GEN_STEPS);
    for pos in (start..).take(GEN_STEPS) {
        let (next, _) = model.sample_next(&logits, 1, 16, 0xACE1, &[], false);
        out.push(next);
        logits = model.forward(next, pos);
    }
    out
}

pub(crate) fn scene_blob(ids: &[usize], packed: Vec<u8>, model_sha: &str) -> Result<Vec<u8>, String> {
    encode_blob(&PrefixBlob {
        prefix_len: ids.len(),
        token_crc: token_crc(ids)?,
        model_sha256: hash_bytes(model_sha)?,
        packed,
    })
}

pub fn encode_blob(blob: &PrefixBlob) -> Result<Vec<u8>, String> {
    if blob.prefix_len == 0 || blob.prefix_len > MAX_POS {
        return Err(format!(
            "prefix length {} is outside 1 to {MAX_POS}",
            blob.prefix_len
        ));
    }
    if blob.packed.len() != blob.prefix_len * BYTES_PER_POS {
        return Err(format!(
            "prefix payload is {} bytes for length {}",
            blob.packed.len(),
            blob.prefix_len
        ));
    }
    let mut out = Vec::with_capacity(HEADER + blob.packed.len() + 2);
    out.extend_from_slice(MAGIC);
    out.push(BLOB_VERSION);
    out.push(LAYERS);
    out.extend_from_slice(&(BYTES_PER_POS as u16).to_le_bytes());
    out.extend_from_slice(&(blob.prefix_len as u16).to_le_bytes());
    out.extend_from_slice(&blob.token_crc.to_le_bytes());
    out.extend_from_slice(&blob.model_sha256);
    out.extend_from_slice(&blob.packed);
    let crc = crc16_ccitt(&out, 0xFFFF);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(out)
}

pub fn decode_blob(raw: &[u8]) -> Result<PrefixBlob, String> {
    if raw.len() < HEADER + 2 || &raw[0..4] != MAGIC {
        return Err("prefix blob magic is not RKV1".to_string());
    }
    if raw[4] != BLOB_VERSION {
        return Err(format!("prefix blob version {} is not {BLOB_VERSION}", raw[4]));
    }
    if raw[5] != LAYERS {
        return Err(format!("prefix blob has {} layers", raw[5]));
    }
    let bytes_per = u16::from_le_bytes(raw[6..8].try_into().unwrap()) as usize;
    if bytes_per != BYTES_PER_POS {
        return Err(format!("prefix blob is {bytes_per} bytes per position"));
    }
    let prefix_len = u16::from_le_bytes(raw[8..10].try_into().unwrap()) as usize;
    if prefix_len == 0 || prefix_len > MAX_POS {
        return Err(format!("prefix length {prefix_len} is outside 1 to {MAX_POS}"));
    }
    let token_crc = u16::from_le_bytes(raw[10..12].try_into().unwrap());
    let mut model_sha256 = [0_u8; 32];
    model_sha256.copy_from_slice(&raw[12..44]);
    let payload = prefix_len * BYTES_PER_POS;
    let expect = HEADER + payload + 2;
    if raw.len() != expect {
        return Err(format!(
            "prefix blob is {} bytes, expected {expect}",
            raw.len()
        ));
    }
    let crc_got = u16::from_le_bytes(raw[expect - 2..expect].try_into().unwrap());
    let crc = crc16_ccitt(&raw[..expect - 2], 0xFFFF);
    if crc != crc_got {
        return Err(format!(
            "prefix blob CRC is {crc_got:04X}, computed {crc:04X}"
        ));
    }
    Ok(PrefixBlob {
        prefix_len,
        token_crc,
        model_sha256,
        packed: raw[HEADER..HEADER + payload].to_vec(),
    })
}

fn token_crc(ids: &[usize]) -> Result<u16, String> {
    let mut crc = 0xFFFF_u16;
    for &id in ids {
        let id = u16::try_from(id).map_err(|_| format!("token id {id} does not fit u16"))?;
        crc = crc16_update_token(crc, id);
    }
    Ok(crc)
}

fn hash_bytes(hex: &str) -> Result<[u8; 32], String> {
    if hex.len() != 64 {
        return Err("model hash is not 32 bytes".to_string());
    }
    let mut out = [0_u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| "model hash is not hex".to_string())?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_torn_prefix_blob_is_rejected() {
        let detail = check().expect("prefix rule");
        assert!(detail.contains("340"));
        assert!(detail.contains("not a ROM bank"));
    }

    #[test]
    fn a_restored_prefix_repeats_the_next_32_tokens() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model_path = root.join("models/stories260K.bin");
        let tok_path = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model_path, &tok_path]) {
            return;
        }
        let receipt = measure(&model_path, &tok_path).expect("prefix receipt");
        assert_eq!(receipt.prefixes, 3);
        assert_eq!(receipt.generated, GEN_STEPS);
        // Three blobs. Each header plus CRC is 46 bytes. The payloads are 15 positions.
        assert_eq!(receipt.blob_bytes, 3 * 46 + 15 * BYTES_PER_POS);
    }

    #[test]
    fn measure_rejects_a_non_file_and_an_oversize_model() {
        let err = match measure(Path::new("."), Path::new(".")) {
            Err(err) => err,
            Ok(_) => panic!("measure accepted a directory"),
        };
        assert!(err.contains("not a regular file"), "{err}");
        let scratch_dir = crate::scratch::Scratch::new("prefix-cap").unwrap();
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
    }
}
