//! Canonical stories260K tables.
//!
//! Signed int8, one scale per row, row-major. This is not a cartridge bank
//! map: issues #28 and #29 still choose where these bytes sit in the ROM.
//! There is no MMC5 row-sum table and no quarter-square table.

use std::fs;
use std::path::Path;

use crate::sfc::{EXPECTED_MODEL_SHA256, EXPECTED_TOK_SHA256, sha256_hex};

pub const DIM: usize = 64;
pub const HIDDEN: usize = 172;
pub const N_LAYERS: usize = 5;
pub const N_HEADS: usize = 8;
pub const N_KV_HEADS: usize = 4;
pub const VOCAB: usize = 512;
pub const SEQ_LEN: usize = 512;
pub const ROPE_POSITIONS: usize = 512;
pub const ROPE_PAIRS: usize = 4;

pub const WEIGHT_BYTES: usize = 259_328;
pub const SCALE_BYTES: usize = 7_024;
pub const NORM_BYTES: usize = 1_408;
/// sq256 + rsqrt + exp + sigmoid + RoPE cos + RoPE sin + recip/scale pairs.
pub const LUT_BYTES: usize = 14_080;
/// stories260K.bin is 1,056,540 bytes. Anything larger is not that checkpoint.
pub const MODEL_READ_CAP: usize = 2 * 1024 * 1024;
pub const TOK_READ_CAP: usize = 1024 * 1024;

/// Read the checkpoint and tokenizer once, check both pinned SHA-256 digests
/// and copy the checked bytes into `dir`. Callers load only the copies, so a
/// file replaced after the check cannot reach the model.
pub(crate) fn snapshot_pinned(model: &Path, tok: &Path, dir: &Path) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let mut out = Vec::new();
    for (path, cap, expected, name) in [
        (model, MODEL_READ_CAP, EXPECTED_MODEL_SHA256, "model.bin"),
        (tok, TOK_READ_CAP, EXPECTED_TOK_SHA256, "tok.bin"),
    ] {
        let bytes = crate::sfc::read_capped(path, cap)?;
        let found = sha256_hex(&bytes);
        if found != expected {
            return Err(format!("{} SHA-256 {found} is not the pinned {expected}", path.display()));
        }
        let copy = dir.join(name);
        fs::write(&copy, &bytes).map_err(|e| format!("{}: {e}", copy.display()))?;
        out.push(copy);
    }
    let tok = out.pop().unwrap();
    Ok((out.pop().unwrap(), tok))
}

pub struct MatrixShape {
    pub name: &'static str,
    pub n_out: usize,
    pub n_in: usize,
}

pub fn matrix_shapes() -> Vec<MatrixShape> {
    let mut out = vec![MatrixShape {
        name: "emb",
        n_out: VOCAB,
        n_in: DIM,
    }];
    for layer in 0..N_LAYERS {
        let names: [(&str, usize, usize); 7] = [
            ("wq", DIM, DIM),
            ("wk", DIM / N_HEADS * N_KV_HEADS, DIM),
            ("wv", DIM / N_HEADS * N_KV_HEADS, DIM),
            ("wo", DIM, DIM),
            ("w1", HIDDEN, DIM),
            ("w3", HIDDEN, DIM),
            ("w2", DIM, HIDDEN),
        ];
        for (suffix, n_out, n_in) in names {
            let name: &'static str = match (layer, suffix) {
                (0, "wq") => "l0_wq",
                (0, "wk") => "l0_wk",
                (0, "wv") => "l0_wv",
                (0, "wo") => "l0_wo",
                (0, "w1") => "l0_w1",
                (0, "w3") => "l0_w3",
                (0, "w2") => "l0_w2",
                (1, "wq") => "l1_wq",
                (1, "wk") => "l1_wk",
                (1, "wv") => "l1_wv",
                (1, "wo") => "l1_wo",
                (1, "w1") => "l1_w1",
                (1, "w3") => "l1_w3",
                (1, "w2") => "l1_w2",
                (2, "wq") => "l2_wq",
                (2, "wk") => "l2_wk",
                (2, "wv") => "l2_wv",
                (2, "wo") => "l2_wo",
                (2, "w1") => "l2_w1",
                (2, "w3") => "l2_w3",
                (2, "w2") => "l2_w2",
                (3, "wq") => "l3_wq",
                (3, "wk") => "l3_wk",
                (3, "wv") => "l3_wv",
                (3, "wo") => "l3_wo",
                (3, "w1") => "l3_w1",
                (3, "w3") => "l3_w3",
                (3, "w2") => "l3_w2",
                (4, "wq") => "l4_wq",
                (4, "wk") => "l4_wk",
                (4, "wv") => "l4_wv",
                (4, "wo") => "l4_wo",
                (4, "w1") => "l4_w1",
                (4, "w3") => "l4_w3",
                (4, "w2") => "l4_w2",
                _ => unreachable!("layer and matrix names are a fixed list"),
            };
            out.push(MatrixShape { name, n_out, n_in });
        }
    }
    out
}

pub struct Quantized {
    pub w: Vec<i8>,
    pub sm: Vec<u8>,
    pub se: Vec<u8>,
    pub rel_frob: f64,
}

fn read_i32_le(buf: &[u8], off: usize) -> Result<i32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| format!("unexpected EOF reading i32 at offset {off}"))?;
    Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_f32_le(buf: &[u8], off: usize) -> Result<f32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| format!("unexpected EOF reading f32 at offset {off}"))?;
    let v = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
    if !v.is_finite() {
        return Err(format!("non-finite float32 at byte offset {off}"));
    }
    Ok(v)
}

fn round_ties_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn encode_scale(scale: f64) -> Result<(u8, u8), String> {
    if scale <= 0.0 {
        return Ok((0, 0));
    }
    let mut e = (8.0 - scale.log2()).floor() as i32;
    e = e.clamp(0, 31);
    let mut m = round_ties_even(scale * 2.0_f64.powi(e));
    if m >= 256 {
        m = 128;
        e -= 1;
    } else if m < 128 && e < 31 {
        e += 1;
        m = round_ties_even(scale * 2.0_f64.powi(e));
    }
    let m = m.clamp(128, 255);
    if !(0..=31).contains(&e) {
        return Err(format!("scale exponent {e} out of range for scale {scale}"));
    }
    Ok((m as u8, e as u8))
}

pub fn quantize_matrix(w: &[f32], n_out: usize, n_in: usize) -> Result<Quantized, String> {
    if w.len() != n_out * n_in {
        return Err(format!(
            "matrix shape mismatch: got {} floats, expected {n_out}x{n_in}",
            w.len()
        ));
    }
    let mut qw = vec![0i8; n_out * n_in];
    let mut sm = vec![0u8; n_out];
    let mut se = vec![0u8; n_out];
    let mut num = 0.0_f64;
    let mut den = 0.0_f64;
    for i in 0..n_out {
        let row = &w[i * n_in..(i + 1) * n_in];
        let mut max_abs = 0.0_f64;
        for &val in row {
            let av = (val as f64).abs();
            if av > max_abs {
                max_abs = av;
            }
            den += (val as f64) * (val as f64);
        }
        if max_abs == 0.0 {
            continue;
        }
        let (m, e) = encode_scale(max_abs / 127.0)?;
        sm[i] = m;
        se[i] = e;
        let s_eff = (m as f64) * 2.0_f64.powi(-(e as i32));
        for (j, &val) in row.iter().enumerate() {
            let vf = val as f64;
            let qi = round_ties_even(vf / s_eff).clamp(-127, 127);
            qw[i * n_in + j] = qi as i8;
            let diff = vf - (qi as f64) * s_eff;
            num += diff * diff;
        }
    }
    let rel_frob = if den > 0.0 {
        num.sqrt() / den.sqrt()
    } else {
        0.0
    };
    Ok(Quantized {
        w: qw,
        sm,
        se,
        rel_frob,
    })
}

pub fn quantize_norm_gain(g: &[f32]) -> Result<Vec<i16>, String> {
    let mut out = Vec::with_capacity(g.len());
    for &v in g {
        let sc = round_ties_even((v as f64) * 2048.0);
        if !(-32768..=32767).contains(&sc) {
            return Err(format!("RMSNorm gain {v} overflowed Q4.11"));
        }
        out.push(sc as i16);
    }
    Ok(out)
}

pub struct BuiltTables {
    pub weights: Vec<u8>,
    pub scales: Vec<u8>,
    pub norms: Vec<u8>,
    pub luts: Vec<u8>,
    pub frob_mean: f64,
    pub frob_max: f64,
}

struct Checkpoint {
    floats: Vec<f32>,
}

fn parse_checkpoint(raw: &[u8]) -> Result<Checkpoint, String> {
    if raw.len() < 28 {
        return Err("model file truncated before the 28-byte header".to_string());
    }
    let dim = read_i32_le(raw, 0)?;
    let hidden = read_i32_le(raw, 4)?;
    let layers = read_i32_le(raw, 8)?;
    let heads = read_i32_le(raw, 12)?;
    let kv = read_i32_le(raw, 16)?;
    let vocab = read_i32_le(raw, 20)?;
    let seq = read_i32_le(raw, 24)?;
    if vocab <= 0 {
        return Err(format!(
            "untied classifier (vocab {vocab}) is not the stock checkpoint"
        ));
    }
    if (dim, hidden, layers, heads, kv, vocab, seq)
        != (
            DIM as i32,
            HIDDEN as i32,
            N_LAYERS as i32,
            N_HEADS as i32,
            N_KV_HEADS as i32,
            VOCAB as i32,
            SEQ_LEN as i32,
        )
    {
        return Err(format!(
            "unsupported geometry ({dim},{hidden},{layers},{heads},{kv},{vocab},{seq}); stock requires (64,172,5,8,4,512,512)"
        ));
    }
    let rem = raw.len() - 28;
    if !rem.is_multiple_of(4) {
        return Err(format!("model payload length {rem} is not a multiple of 4"));
    }
    let n = rem / 4;
    let mut floats = Vec::with_capacity(n);
    for i in 0..n {
        floats.push(read_f32_le(raw, 28 + i * 4)?);
    }
    Ok(Checkpoint { floats })
}

fn take<'a>(floats: &'a [f32], pos: &mut usize, n: usize) -> Result<&'a [f32], String> {
    let end = pos
        .checked_add(n)
        .ok_or_else(|| "float index overflow".to_string())?;
    if end > floats.len() {
        return Err(format!(
            "model truncated: needed {end} floats, have {}",
            floats.len()
        ));
    }
    let s = &floats[*pos..end];
    *pos = end;
    Ok(s)
}

pub fn build_luts() -> Vec<u8> {
    let mut out = Vec::new();
    for k in 0..256usize {
        let v = (k * k) as u16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    for i in 0..768usize {
        let m = (256 + i) as f64;
        let val = round_ties_even(32768.0 / m.sqrt()) as u16;
        out.extend_from_slice(&val.to_le_bytes());
    }
    for k in 0..768usize {
        let val = round_ties_even(65535.0 * (-(k as f64) / 64.0).exp()).clamp(0, 65535) as u16;
        out.extend_from_slice(&val.to_le_bytes());
    }
    for e in 0..8i32 {
        let scale = 2.0_f64.powi(e - 7);
        for b in 0..256usize {
            let sb = if b < 128 { b as i32 } else { (b as i32) - 256 };
            let z = (sb as f64) * scale;
            let s = if z >= 20.0 {
                255
            } else if z <= -20.0 {
                0
            } else {
                round_ties_even(255.0 / (1.0 + (-z).exp()))
            };
            out.push(s as u8);
        }
    }
    let mut cos = Vec::with_capacity(ROPE_POSITIONS * ROPE_PAIRS * 2);
    let mut sin = Vec::with_capacity(ROPE_POSITIONS * ROPE_PAIRS * 2);
    for pos in 0..ROPE_POSITIONS {
        for p in 0..ROPE_PAIRS {
            let freq = 1.0_f64 / 10000.0_f64.powf((2.0 * (p as f64)) / 8.0);
            let angle = (pos as f64) * freq;
            let c = round_ties_even(angle.cos() * 16384.0).clamp(-32768, 32767) as i16;
            let s = round_ties_even(angle.sin() * 16384.0).clamp(-32768, 32767) as i16;
            cos.extend_from_slice(&c.to_le_bytes());
            sin.extend_from_slice(&s.to_le_bytes());
        }
    }
    out.extend_from_slice(&cos);
    out.extend_from_slice(&sin);
    for i in 0..128usize {
        let nm = (128 + i) as f64;
        let r = (127.0 * 256.0 / nm).round() as i32;
        let sm = (128.0 * 256.0 / (r as f64)).round().clamp(128.0, 255.0) as u8;
        out.push(r as u8);
        out.push(sm);
    }
    assert_eq!(out.len(), LUT_BYTES, "luts.bin layout changed");
    out
}

/// Check the numeric inputs shared by external table loaders before any
/// exponent reaches a shift or any lookup value reaches a fixed-point kernel.
pub(crate) fn validate_arithmetic_tables(scales: &[u8], luts: &[u8]) -> Result<(), String> {
    if scales.len() != SCALE_BYTES {
        return Err(format!(
            "scales.u8 is {} bytes, expected {SCALE_BYTES}",
            scales.len()
        ));
    }
    let mut offset = 0;
    for shape in matrix_shapes() {
        let start = offset + shape.n_out;
        let end = start + shape.n_out;
        if let Some(row) = scales[start..end].iter().position(|&e| e > 31) {
            let exponent = scales[start + row];
            return Err(format!(
                "{} row {row} scale exponent {exponent} is outside 0..=31",
                shape.name
            ));
        }
        offset = end;
    }
    if luts != build_luts() {
        return Err("luts.bin differs from the canonical-v1 lookup tables".into());
    }
    Ok(())
}

pub fn build_tables(model_raw: &[u8]) -> Result<BuiltTables, String> {
    let ckpt = parse_checkpoint(model_raw)?;
    let mut pos = 0usize;
    let emb = take(&ckpt.floats, &mut pos, VOCAB * DIM)?.to_vec();
    let rms_att = take(&ckpt.floats, &mut pos, N_LAYERS * DIM)?.to_vec();
    let wq = take(&ckpt.floats, &mut pos, N_LAYERS * DIM * DIM)?.to_vec();
    let wk = take(&ckpt.floats, &mut pos, N_LAYERS * 32 * DIM)?.to_vec();
    let wv = take(&ckpt.floats, &mut pos, N_LAYERS * 32 * DIM)?.to_vec();
    let wo = take(&ckpt.floats, &mut pos, N_LAYERS * DIM * DIM)?.to_vec();
    let rms_ffn = take(&ckpt.floats, &mut pos, N_LAYERS * DIM)?.to_vec();
    let w1 = take(&ckpt.floats, &mut pos, N_LAYERS * HIDDEN * DIM)?.to_vec();
    let w2 = take(&ckpt.floats, &mut pos, N_LAYERS * DIM * HIDDEN)?.to_vec();
    let w3 = take(&ckpt.floats, &mut pos, N_LAYERS * HIDDEN * DIM)?.to_vec();
    let rms_final = take(&ckpt.floats, &mut pos, DIM)?.to_vec();
    let freq = SEQ_LEN * ROPE_PAIRS * 2;
    if pos + freq == ckpt.floats.len() {
        pos += freq;
    }
    if pos != ckpt.floats.len() {
        return Err(format!(
            "unconsumed floats in checkpoint: {}",
            ckpt.floats.len() - pos
        ));
    }

    let mut weights = Vec::with_capacity(WEIGHT_BYTES);
    let mut scales = Vec::with_capacity(SCALE_BYTES);
    let mut frobs = Vec::new();
    let mut push_matrix = |src: &[f32], n_out: usize, n_in: usize| -> Result<(), String> {
        let q = quantize_matrix(src, n_out, n_in)?;
        for b in &q.w {
            weights.push(*b as u8);
        }
        scales.extend_from_slice(&q.sm);
        scales.extend_from_slice(&q.se);
        frobs.push(q.rel_frob);
        Ok(())
    };
    push_matrix(&emb, VOCAB, DIM)?;
    for l in 0..N_LAYERS {
        push_matrix(&wq[l * DIM * DIM..(l + 1) * DIM * DIM], DIM, DIM)?;
        push_matrix(&wk[l * 32 * DIM..(l + 1) * 32 * DIM], 32, DIM)?;
        push_matrix(&wv[l * 32 * DIM..(l + 1) * 32 * DIM], 32, DIM)?;
        push_matrix(&wo[l * DIM * DIM..(l + 1) * DIM * DIM], DIM, DIM)?;
        push_matrix(&w1[l * HIDDEN * DIM..(l + 1) * HIDDEN * DIM], HIDDEN, DIM)?;
        push_matrix(&w3[l * HIDDEN * DIM..(l + 1) * HIDDEN * DIM], HIDDEN, DIM)?;
        push_matrix(&w2[l * DIM * HIDDEN..(l + 1) * DIM * HIDDEN], DIM, HIDDEN)?;
    }
    if weights.len() != WEIGHT_BYTES || scales.len() != SCALE_BYTES {
        return Err(format!(
            "table size mismatch: weights {} scales {}",
            weights.len(),
            scales.len()
        ));
    }

    let mut norms = Vec::with_capacity(NORM_BYTES);
    for l in 0..N_LAYERS {
        for g in quantize_norm_gain(&rms_att[l * DIM..(l + 1) * DIM])? {
            norms.extend_from_slice(&g.to_le_bytes());
        }
        for g in quantize_norm_gain(&rms_ffn[l * DIM..(l + 1) * DIM])? {
            norms.extend_from_slice(&g.to_le_bytes());
        }
    }
    for g in quantize_norm_gain(&rms_final)? {
        norms.extend_from_slice(&g.to_le_bytes());
    }
    if norms.len() != NORM_BYTES {
        return Err(format!("norm table is {} bytes", norms.len()));
    }
    let frob_mean = frobs.iter().sum::<f64>() / (frobs.len() as f64);
    let frob_max = frobs.iter().copied().fold(0.0_f64, f64::max);
    Ok(BuiltTables {
        weights,
        scales,
        norms,
        luts: build_luts(),
        frob_mean,
        frob_max,
    })
}

#[derive(Debug)]
pub struct ConvertSummary {
    pub model_sha256: String,
    pub tok_sha256: String,
    pub frob_mean: f64,
    pub frob_max: f64,
    pub manifest_sha256: String,
}

const PAYLOADS: [&str; 5] = [
    "weights.i8",
    "scales.u8",
    "norms.i16",
    "tokenizer.bin",
    "luts.bin",
];

/// An experiment must identify both the exact checkpoint and the stock vocabulary.
pub(crate) fn convert_candidate(model: &Path, tok: &Path, out: &Path, expected: &str) -> Result<ConvertSummary, String> {
    convert_checked(model, tok, out, Some(expected), false)
}

pub fn convert_stock(
    model_path: &Path,
    tok_path: &Path,
    out_dir: &Path,
    allow_custom_hashes: bool,
    dry_run: bool,
) -> Result<ConvertSummary, String> {
    convert_checked(model_path, tok_path, out_dir, (!allow_custom_hashes).then_some(EXPECTED_MODEL_SHA256), dry_run)
}

fn convert_checked(
    model_path: &Path,
    tok_path: &Path,
    out_dir: &Path,
    expected_model: Option<&str>,
    dry_run: bool,
) -> Result<ConvertSummary, String> {
    let model_raw = read_capped(model_path, MODEL_READ_CAP)?;
    let tok_raw = read_capped(tok_path, TOK_READ_CAP)?;
    let model_sha = sha256_hex(&model_raw);
    let tok_sha = sha256_hex(&tok_raw);
    if let Some(expected) = expected_model {
        if model_sha != expected {
            return Err(format!(
                "model SHA-256 mismatch for {}\n  expected: {expected}\n  actual:   {model_sha}",
                model_path.display()
            ));
        }
        if tok_sha != EXPECTED_TOK_SHA256 {
            return Err(format!(
                "tokenizer SHA-256 mismatch for {}\n  expected: {EXPECTED_TOK_SHA256}\n  actual:   {tok_sha}",
                tok_path.display()
            ));
        }
    }
    check_tokenizer(&tok_raw)?;
    let built = build_tables(&model_raw)?;
    let mut named: Vec<(&str, &[u8])> = Vec::with_capacity(payloads().len());
    for name in payloads() {
        named.push((*name, payload_bytes(name, &built, &tok_raw)?));
    }
    let mut manifest = String::new();
    manifest.push_str("canonical-v1\n");
    manifest.push_str(
        "note: signed int8 row-major tables. Not a cartridge bank map. No MMC5 row-sum table. No quarter-square table.\n",
    );
    manifest.push_str(&format!("model_sha256 {model_sha}\n"));
    manifest.push_str(&format!("tok_sha256 {tok_sha}\n"));
    manifest.push_str("dim 64\nhidden 172\nlayers 5\nheads 8\nkv_heads 4\nvocab 512\nseq 512\n");
    manifest.push_str(&format!("rope_positions {ROPE_POSITIONS}\n"));
    manifest.push_str(&format!("frob_mean {:.8}\n", built.frob_mean));
    manifest.push_str(&format!("frob_max {:.8}\n", built.frob_max));
    manifest.push_str(&format!("weight_bytes {}\n", built.weights.len()));
    manifest.push_str(&format!("scale_bytes {}\n", built.scales.len()));
    manifest.push_str(&format!("norm_bytes {}\n", built.norms.len()));
    for (name, bytes) in &named {
        manifest.push_str(&format!(
            "file {name} {} {}\n",
            bytes.len(),
            sha256_hex(bytes)
        ));
    }
    let manifest_sha256 = sha256_hex(manifest.as_bytes());
    if !dry_run {
        fs::create_dir_all(out_dir)
            .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;
        for (name, bytes) in &named {
            let path = out_dir.join(name);
            crate::rombuild::publish_file(&path, bytes, true)?;
        }
        let path = out_dir.join("manifest.txt");
        crate::rombuild::publish_file(&path, manifest.as_bytes(), true)?;
    }
    Ok(ConvertSummary {
        model_sha256: model_sha,
        tok_sha256: tok_sha,
        frob_mean: built.frob_mean,
        frob_max: built.frob_max,
        manifest_sha256,
    })
}

fn check_tokenizer(raw: &[u8]) -> Result<(), String> {
    if raw.len() < 4 {
        return Err("tokenizer file truncated".to_string());
    }
    let mut off = 4usize;
    for i in 0..VOCAB {
        if off + 8 > raw.len() {
            return Err(format!("tokenizer truncated at token {i}"));
        }
        let _score = read_f32_le(raw, off)?;
        let slen = read_i32_le(raw, off + 4)?;
        off += 8;
        if slen < 0 || off + (slen as usize) > raw.len() {
            return Err(format!("tokenizer token {i} has length {slen}"));
        }
        off += slen as usize;
    }
    if off != raw.len() {
        return Err(format!("unconsumed tokenizer bytes: {}", raw.len() - off));
    }
    Ok(())
}

pub fn payloads() -> &'static [&'static str] {
    &PAYLOADS
}

fn payload_bytes<'a>(
    name: &str,
    built: &'a BuiltTables,
    tok: &'a [u8],
) -> Result<&'a [u8], String> {
    match name {
        "weights.i8" => Ok(built.weights.as_slice()),
        "scales.u8" => Ok(built.scales.as_slice()),
        "norms.i16" => Ok(built.norms.as_slice()),
        "tokenizer.bin" => Ok(tok),
        "luts.bin" => Ok(built.luts.as_slice()),
        other => Err(format!("unknown canonical payload {other}")),
    }
}

fn read_capped(path: &Path, cap: usize) -> Result<Vec<u8>, String> {
    crate::sfc::read_capped(path, cap)
}

/// Reproducible weights for host parity checks without a downloaded checkpoint.
pub(crate) fn synthetic_model() -> Vec<u8> {
    let mut raw = Vec::new();
    for v in [
        DIM as i32,
        HIDDEN as i32,
        N_LAYERS as i32,
        N_HEADS as i32,
        N_KV_HEADS as i32,
        VOCAB as i32,
        SEQ_LEN as i32,
    ] {
        raw.extend_from_slice(&v.to_le_bytes());
    }
    let n = 260_032 + SEQ_LEN * ROPE_PAIRS * 2;
    let mut state = 1_u32;
    for _ in 0..n {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let unit = ((state >> 8) as f32) / 16_777_216.0;
        let value = unit * 0.2 - 0.1;
        raw.extend_from_slice(&value.to_le_bytes());
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rombuild::repo_root_from_manifest;

    #[test]
    fn one_row_quantizes_to_the_signed_endpoints() {
        let q = quantize_matrix(&[127.0, -127.0, 0.0], 1, 3).unwrap();
        assert_eq!(q.w, vec![127, -127, 0]);
        assert_eq!(q.sm, vec![128]);
        assert_eq!(q.se, vec![7]);
        let zeros = quantize_matrix(&[0.0, 0.0, 0.0, 0.0], 1, 4).unwrap();
        assert_eq!(zeros.w, vec![0, 0, 0, 0]);
        assert_eq!(zeros.sm, vec![0]);
        assert_eq!(zeros.se, vec![0]);
    }

    #[test]
    fn signed_dot_matches_offset_binary_without_a_row_sum() {
        let w = [1.5_f32, -0.25, 0.5, -1.5];
        let q = quantize_matrix(&w, 1, 4).unwrap();
        let x = [3_i32, -2, 0, 5];
        let mut signed = 0_i32;
        let mut offset = 0_i32;
        for (&xv, &wv) in x.iter().zip(q.w.iter()) {
            signed += xv * (wv as i32);
            offset += xv * ((wv as i32) + 128);
        }
        let correction = 128 * x.iter().sum::<i32>();
        assert_eq!(signed, offset - correction);
        assert!(q.w.iter().all(|v| (-127..=127).contains(v)));
    }

    #[test]
    fn synthetic_checkpoint_is_reproducible_and_has_no_nes_tables() {
        let model = synthetic_model();
        let tok = synthetic_tok();
        let scratch_dir_a = crate::scratch::Scratch::new("conv-a").unwrap();
        let dir_a = scratch_dir_a.path().to_path_buf();
        let scratch_dir_b = crate::scratch::Scratch::new("conv-b").unwrap();
        let dir_b = scratch_dir_b.path().to_path_buf();
        let model_path = dir_a.join("model.bin");
        let tok_path = dir_a.join("tok.bin");
        fs::write(&model_path, &model).unwrap();
        fs::write(&tok_path, &tok).unwrap();
        let out_a = dir_a.join("out");
        let out_b = dir_b.join("out");
        for (digest, diagnostic) in [("wrong", "model SHA-256"), (sha256_hex(&model).as_str(), "tokenizer SHA-256")] {
            let error = convert_candidate(&model_path, &tok_path, &out_a, digest).err().unwrap();
            assert!(error.contains(diagnostic), "{error}");
            assert!(!out_a.exists());
        }
        let a = convert_stock(&model_path, &tok_path, &out_a, true, false).unwrap();
        let b = convert_stock(&model_path, &tok_path, &out_b, true, false).unwrap();
        assert_eq!(a.manifest_sha256, b.manifest_sha256);
        for name in payloads() {
            let ba = fs::read(out_a.join(name)).unwrap();
            let bb = fs::read(out_b.join(name)).unwrap();
            assert_eq!(ba, bb, "{name}");
        }
        let manifest = fs::read_to_string(out_a.join("manifest.txt")).unwrap();
        assert!(manifest.contains("canonical-v1"));
        assert!(manifest.contains("No MMC5 row-sum table"));
        assert!(manifest.contains("No quarter-square table"));
        for line in manifest.lines().filter(|line| line.starts_with("file ")) {
            assert!(!line.contains("row_sum"), "{line}");
            assert!(!line.contains("qsq"), "{line}");
        }
        let names: Vec<Vec<u8>> = fs::read_dir(&out_a)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_encoded_bytes())
            .collect();
        let flat: Vec<u8> = names.iter().flatten().copied().collect();
        let joined = String::from_utf8_lossy(&flat);
        assert!(!joined.contains("row_sum"));
        assert!(!joined.contains("qsq"));
        assert_eq!(
            fs::read(out_a.join("weights.i8")).unwrap().len(),
            WEIGHT_BYTES
        );
        assert_eq!(
            fs::read(out_a.join("scales.u8")).unwrap().len(),
            SCALE_BYTES
        );
        assert_eq!(fs::read(out_a.join("norms.i16")).unwrap().len(), NORM_BYTES);
        assert_eq!(fs::read(out_a.join("luts.bin")).unwrap().len(), LUT_BYTES);
    }

    #[test]
    fn damaged_checkpoint_is_rejected_and_writes_nothing() {
        let model = synthetic_model();
        let recorded = sha256_hex(&model);
        let scratch_dir = crate::scratch::Scratch::new("conv-damaged").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let model_path = dir.join("model.bin");
        let tok_path = dir.join("tok.bin");
        let out = dir.join("out");
        fs::write(&tok_path, synthetic_tok()).unwrap();

        let mut flipped = model.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0x01;
        let mut extended = model.clone();
        extended.push(0);
        let truncated = model[..model.len() - 1].to_vec();
        for (name, bytes) in [("one flipped bit", &flipped), ("one byte added", &extended), ("one byte removed", &truncated)] {
            fs::write(&model_path, bytes).unwrap();
            let error = convert_candidate(&model_path, &tok_path, &out, &recorded).err().unwrap();
            assert!(error.contains("model SHA-256 mismatch"), "{name}: {error}");
            assert!(error.contains(&recorded), "{name}: {error}");
            assert!(!out.exists(), "{name} wrote output");
        }

        // With the digest check waived, a short file must still fail to parse.
        fs::write(&model_path, &truncated).unwrap();
        let error = convert_stock(&model_path, &tok_path, &out, true, false).unwrap_err();
        assert!(!error.contains("SHA-256"), "{error}");
        assert!(!out.exists(), "truncated checkpoint wrote output: {error}");
    }

    #[test]
    fn oversized_model_is_rejected_before_it_is_parsed() {
        let scratch_dir = crate::scratch::Scratch::new("conv-cap").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let model = dir.join("big.bin");
        let tok = dir.join("tok.bin");
        let file = fs::File::create(&model).unwrap();
        file.set_len((MODEL_READ_CAP as u64) + 1).unwrap();
        fs::write(&tok, synthetic_tok()).unwrap();
        let err = convert_stock(&model, &tok, &dir.join("out"), true, true).unwrap_err();
        assert!(err.contains("byte cap"), "{err}");
    }

    #[test]
    fn pinned_checkpoint_frob_is_in_the_published_band() {
        let root = repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let scratch_dir = crate::scratch::Scratch::new("conv-real").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let summary = convert_stock(&model, &tok, &dir, false, false).unwrap();
        assert!(
            (0.005..0.008).contains(&summary.frob_mean),
            "frob mean {}",
            summary.frob_mean
        );
        assert!(summary.frob_max < 0.008, "frob max {}", summary.frob_max);
        let weights = fs::read(dir.join("weights.i8")).unwrap();
        assert!(weights.iter().all(|&b| b != 0x80));
    }

    fn synthetic_tok() -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&8_i32.to_le_bytes());
        for i in 0..VOCAB {
            let score = (i as f32) * 0.01;
            raw.extend_from_slice(&score.to_le_bytes());
            raw.extend_from_slice(&1_i32.to_le_bytes());
            raw.push(i as u8);
        }
        raw
    }
}
