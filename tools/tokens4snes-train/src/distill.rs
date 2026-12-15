//! Logit distillation: online forward-KL with optional entropy gating and a
//! verified memory-mapped top-k logit cache (`T4SKD1`, #135).
//!
//! Online KD loads a same-vocabulary teacher checkpoint beside the student on
//! `without_autodiff()` tensors so gradients flow only into the student.
//! Offline KD reads a SHA-256-verified `MmapLogitCache` indexed by global
//! corpus token offset so any batch size, sequence length, or sampler order
//! reproduces identical teacher targets with zero resident cache copies.

use crate::ckpt::{Checkpoint, VOCAB, sha256_hex};
use crate::corpus::Split;
use crate::corpus_mmap::{CorpusData, MmapSplit};
use crate::model::{self, Flat, Params, Rope};
use crate::tok::EXPECTED_SHA256;
use crate::{batch, device, flag};
use burn::tensor::activation::log_softmax;
use burn::tensor::{Device, Int, Tensor, TensorData};
use memmap2::Mmap;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

const MAGIC: &[u8; 8] = b"T4SKD1\0\0";
const HEADER_LEN: usize = 96;

/// Forward KL divergence `sum_i w_i * T^2 * KL(p_T(i) || p_S(i))` where
/// `teacher_logits` are detached `[N, V]` logits from the online teacher.
/// When `entropy_gate` is `Some(max_h)`, positions with teacher Shannon
/// entropy `H(p_T) > max_h` (in nats) receive zero KD weight.
pub fn online_forward_kl(
    student_logits: Tensor<2>,
    teacher_logits_detached: Tensor<2>,
    weights: Tensor<1>,
    temp: f64,
    entropy_gate: Option<f64>,
) -> Tensor<1> {
    let [n, _v] = student_logits.dims();
    let inv_t = 1.0 / temp;
    let log_pt = log_softmax(teacher_logits_detached * inv_t, 1);
    let pt = log_pt.clone().exp();
    let log_ps = log_softmax(student_logits * inv_t, 1);
    let kl_pos = (pt.clone() * (log_pt.clone() - log_ps))
        .sum_dim(1)
        .reshape([n])
        * (temp * temp);
    let eff_w = if let Some(max_h) = entropy_gate {
        let entropy = (pt * log_pt).sum_dim(1).reshape([n]).neg();
        let mask = entropy.lower_equal_elem(max_h as f32).float();
        weights * mask
    } else {
        weights
    };
    (kl_pos * eff_w).sum()
}

/// Forward KL divergence against precomputed teacher probabilities `pt` and
/// `log_pt` (both `[N, V]`, detached), used by the offline top-k cache path.
pub fn cached_forward_kl(
    student_logits: Tensor<2>,
    teacher_probs: Tensor<2>,
    teacher_log_probs: Tensor<2>,
    weights: Tensor<1>,
    temp: f64,
    entropy_gate: Option<f64>,
) -> Tensor<1> {
    let [n, _v] = student_logits.dims();
    let log_ps = log_softmax(student_logits * (1.0 / temp), 1);
    let kl_pos = (teacher_probs.clone() * (teacher_log_probs.clone() - log_ps))
        .sum_dim(1)
        .reshape([n])
        * (temp * temp);
    let eff_w = if let Some(max_h) = entropy_gate {
        let entropy = (teacher_probs * teacher_log_probs)
            .sum_dim(1)
            .reshape([n])
            .neg();
        let mask = entropy.lower_equal_elem(max_h as f32).float();
        weights * mask
    } else {
        weights
    };
    (kl_pos * eff_w).sum()
}

/// Holds a detached same-vocabulary online teacher on the base (non-autodiff) device.
pub struct OnlineTeacher {
    pub shape: crate::ckpt::Shape,
    flat: Vec<Flat>,
    rope: Rope,
    infer_dev: Device,
}

impl OnlineTeacher {
    pub fn load(path: &Path, seq: usize, dev: &Device) -> Result<Self, String> {
        let raw = fs::read(path).map_err(|e| format!("read teacher {}: {e}", path.display()))?;
        let ckpt = Checkpoint::parse(raw)?;
        if seq > ckpt.shape.context {
            return Err(format!(
                "teacher {} context {} is smaller than --seq {seq}",
                path.display(),
                ckpt.shape.context
            ));
        }
        let infer_dev = dev.clone().without_autodiff();
        let flat = model::upload(&ckpt.families(), &infer_dev);
        let rope = Rope::new(seq, &ckpt.shape, &infer_dev);
        Ok(Self {
            shape: ckpt.shape,
            flat,
            rope,
            infer_dev,
        })
    }

    /// Runs the teacher forward pass with no gradient tracking and returns a
    /// detached `[B*T, V]` logit tensor on `target_dev`.
    pub fn detached_logits(&self, tokens: &Tensor<2, Int>, target_dev: &Device) -> Tensor<2> {
        let [b, t] = tokens.dims();
        let tok_data = tokens.clone().into_data();
        let tok_infer = Tensor::<2, Int>::from_data(tok_data, &self.infer_dev);
        let logits_infer = model::forward(&Params::view(&self.flat, self.shape), tok_infer, &self.rope);
        // Transfer through plain data to guarantee detachment on the autodiff device.
        let data = logits_infer.into_data();
        Tensor::<2>::from_data(data, target_dev).reshape([b * t, self.shape.vocab])
    }
}

fn record_bytes(top_k: usize) -> usize {
    // k * u16 ids (padded to 4B) + k * f32 logits + 1 * f32 tail_logsumexp.
    let id_bytes = (top_k * 2).div_ceil(4) * 4;
    id_bytes + top_k * 4 + 4
}

fn log_sum_exp(vals: &[f32]) -> f32 {
    if vals.is_empty() {
        return f32::NEG_INFINITY;
    }
    let m = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if !m.is_finite() {
        return m;
    }
    let sum: f64 = vals.iter().map(|&v| f64::from(v - m).exp()).sum();
    m + sum.ln() as f32
}

fn pack_top_k_record(logits: &[f32], top_k: usize, out: &mut Vec<u8>) {
    debug_assert_eq!(logits.len(), VOCAB);
    let mut order: Vec<usize> = (0..VOCAB).collect();
    order.sort_by(|&a, &b| logits[b].total_cmp(&logits[a]).then_with(|| a.cmp(&b)));
    let id_bytes = (top_k * 2).div_ceil(4) * 4;
    let start = out.len();
    for &id in &order[..top_k] {
        out.extend_from_slice(&(id as u16).to_le_bytes());
    }
    out.resize(start + id_bytes, 0);
    for &id in &order[..top_k] {
        out.extend_from_slice(&logits[id].to_le_bytes());
    }
    let tail: Vec<f32> = order[top_k..].iter().map(|&id| logits[id]).collect();
    let tail_lse = log_sum_exp(&tail);
    out.extend_from_slice(&tail_lse.to_le_bytes());
}

/// Verified read-only memory-mapped top-k teacher logit cache (`T4SKD1`).
pub struct MmapLogitCache {
    mmap: Mmap,
    pub top_k: usize,
    pub num_positions: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub teacher_sha256: String,
    pub file_sha256: String,
    rec_bytes: usize,
}

impl MmapLogitCache {
    pub fn open_verified(
        path: &Path,
        expected_corpus_sha: Option<&str>,
        expected_positions: Option<usize>,
    ) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let len = file
            .metadata()
            .map_err(|e| format!("stat {}: {e}", path.display()))?
            .len() as usize;
        if len < HEADER_LEN + 64 {
            return Err(format!("{}: truncated logit cache", path.display()));
        }
        // SAFETY: read-only mapping; integrity verified by SHA-256 below before use.
        let mmap = unsafe { Mmap::map(&file) }
            .map_err(|e| format!("mmap {}: {e}", path.display()))?;
        let body = &mmap[..len - 64];
        let footer = &mmap[len - 64..];
        let actual = sha256_hex(body);
        if actual.as_bytes() != footer {
            return Err(format!("{}: logit cache checksum mismatch", path.display()));
        }
        if &body[..8] != MAGIC {
            return Err(format!("{}: invalid logit cache magic", path.display()));
        }
        let version = u32::from_le_bytes(body[8..12].try_into().unwrap());
        if version != 1 {
            return Err(format!("{}: unsupported logit cache version {version}", path.display()));
        }
        let top_k = u32::from_le_bytes(body[12..16].try_into().unwrap()) as usize;
        let vocab = u32::from_le_bytes(body[16..20].try_into().unwrap()) as usize;
        if vocab != VOCAB || top_k == 0 || top_k > VOCAB {
            return Err(format!("{}: invalid vocab={vocab} top_k={top_k}", path.display()));
        }
        let num_positions = u64::from_le_bytes(body[20..28].try_into().unwrap()) as usize;
        // Bytes 28..32 reserved zeros.
        let corpus_sha256: String = body[32..64].iter().map(|b| format!("{b:02x}")).collect();
        let teacher_sha256: String = body[64..96].iter().map(|b| format!("{b:02x}")).collect();
        let rec_bytes = record_bytes(top_k);
        let expected_body = HEADER_LEN
            .checked_add(
                num_positions
                    .checked_mul(rec_bytes)
                    .ok_or("logit cache size overflow")?,
            )
            .ok_or("logit cache size overflow")?;
        if body.len() != expected_body {
            return Err(format!(
                "{}: body length {} disagrees with header ({num_positions} x {rec_bytes}B)",
                path.display(),
                body.len()
            ));
        }
        if let Some(exp_c) = expected_corpus_sha
            && corpus_sha256 != exp_c
        {
            return Err(format!(
                "{}: cache corpus digest {corpus_sha256} differs from training corpus {exp_c}",
                path.display()
            ));
        }
        if let Some(exp_p) = expected_positions
            && num_positions != exp_p
        {
            return Err(format!(
                "{}: cache positions {num_positions} differs from training split {exp_p}",
                path.display()
            ));
        }
        Ok(Self {
            mmap,
            top_k,
            num_positions,
            teacher_sha256,
            file_sha256: actual,
            rec_bytes,
        })
    }

    /// Reconstructs the dense normalized teacher distribution `(probs, log_probs)`
    /// at global token position `pos` at temperature `temp`.
    pub fn decode_distribution(
        &self,
        pos: usize,
        temp: f64,
        probs_out: &mut [f32; VOCAB],
        log_probs_out: &mut [f32; VOCAB],
    ) {
        assert!(pos < self.num_positions);
        let offset = HEADER_LEN + pos * self.rec_bytes;
        let rec = &self.mmap[offset..offset + self.rec_bytes];
        let id_bytes = (self.top_k * 2).div_ceil(4) * 4;
        let mut ids = Vec::with_capacity(self.top_k);
        for i in 0..self.top_k {
            ids.push(u16::from_le_bytes([rec[2 * i], rec[2 * i + 1]]) as usize);
        }
        let mut scaled = Vec::with_capacity(self.top_k);
        for i in 0..self.top_k {
            let at = id_bytes + i * 4;
            let z = f32::from_le_bytes(rec[at..at + 4].try_into().unwrap());
            scaled.push((f64::from(z) / temp) as f32);
        }
        let tail_at = id_bytes + self.top_k * 4;
        let raw_tail_lse = f32::from_le_bytes(rec[tail_at..tail_at + 4].try_into().unwrap());
        let rem = VOCAB - self.top_k;
        // Estimate average tail logit when temperature != 1 so tail probability scales coherently.
        let tail_lse = if rem == 0 || !raw_tail_lse.is_finite() {
            f32::NEG_INFINITY
        } else {
            let mean_tail = f64::from(raw_tail_lse) - (rem as f64).ln();
            (mean_tail / temp + (rem as f64).ln()) as f32
        };

        let top_lse = log_sum_exp(&scaled);
        let total_lse = if tail_lse.is_finite() {
            log_sum_exp(&[top_lse, tail_lse])
        } else {
            top_lse
        };

        let (tail_lp, tail_p) = if rem > 0 && tail_lse.is_finite() {
            let lp = f64::from(tail_lse - total_lse) - (rem as f64).ln();
            (lp as f32, lp.exp() as f32)
        } else {
            (-40.0f32, 0.0f32)
        };
        probs_out.fill(tail_p);
        log_probs_out.fill(tail_lp);

        for (&id, &sz) in ids.iter().zip(&scaled) {
            if id < VOCAB {
                let lp = f64::from(sz - total_lse);
                log_probs_out[id] = lp as f32;
                probs_out[id] = lp.exp() as f32;
            }
        }
    }

    /// Builds `[B * T, V]` `(teacher_probs, teacher_log_probs)` tensors for a
    /// minibatch of `(doc_start, window_start, window_len)` windows padded to `t`.
    pub fn batch_tensors(
        &self,
        window_spans: &[(usize, usize, usize)],
        t: usize,
        temp: f64,
        dev: &Device,
    ) -> (Tensor<2>, Tensor<2>) {
        let rows = window_spans.len();
        let n = rows * t;
        let mut probs = vec![0.0f32; n * VOCAB];
        let mut log_probs = vec![0.0f32; n * VOCAB];
        let mut p_row = [0.0f32; VOCAB];
        let mut lp_row = [0.0f32; VOCAB];
        for (r, &(doc_start, s, len)) in window_spans.iter().enumerate() {
            for p in 0..t {
                if p + 1 < len {
                    let gpos = doc_start + s + p;
                    self.decode_distribution(gpos, temp, &mut p_row, &mut lp_row);
                    let dst = (r * t + p) * VOCAB;
                    probs[dst..dst + VOCAB].copy_from_slice(&p_row);
                    log_probs[dst..dst + VOCAB].copy_from_slice(&lp_row);
                }
            }
        }
        let pt = Tensor::<2>::from_data(TensorData::new(probs, [n, VOCAB]), dev);
        let lpt = Tensor::<2>::from_data(TensorData::new(log_probs, [n, VOCAB]), dev);
        (pt, lpt)
    }
}

/// Writes a verified `T4SKD1` memory-mapped top-k teacher logit cache over the
/// entire `train` split of `corpus_dir`.
pub fn build_logit_cache(
    corpus_dir: &Path,
    teacher_path: &Path,
    out_path: &Path,
    top_k: usize,
    seq: usize,
    loader_memory: bool,
    backend: &str,
) -> Result<String, String> {
    if top_k == 0 || top_k > VOCAB {
        return Err(format!("--top-k must be in 1..={VOCAB}"));
    }
    let manifest =
        fs::read(corpus_dir.join("manifest.tsv")).map_err(|e| format!("corpus manifest: {e}"))?;
    let corpus_digest = Sha256::digest(&manifest);
    let teacher_raw =
        fs::read(teacher_path).map_err(|e| format!("read {}: {e}", teacher_path.display()))?;
    let teacher_digest = Sha256::digest(&teacher_raw);
    let teacher = Checkpoint::parse(teacher_raw)?;
    if seq < 2 || seq > teacher.shape.context {
        return Err(format!("--seq {seq} must be in 2..={}", teacher.shape.context));
    }

    let train_data = if loader_memory {
        CorpusData::Memory(Split::read_with_manifest(corpus_dir, "train", &manifest)?)
    } else {
        CorpusData::Mapped(MmapSplit::open_verified(
            corpus_dir,
            "train",
            &manifest,
            EXPECTED_SHA256,
        )?)
    };
    let num_positions = train_data.token_len();
    let rec_len = record_bytes(top_k);
    let mut records = vec![0u8; num_positions * rec_len];

    let dev = device(backend)?.without_autodiff();
    let flat = model::upload(&teacher.families(), &dev);
    let params = Params::view(&flat, teacher.shape);
    let rope = Rope::new(seq, &teacher.shape, &dev);

    let mut row_buf = Vec::new();
    let mut rec_buf = Vec::with_capacity(rec_len);
    for d in 0..train_data.doc_count() {
        let doc_start = train_data.doc_start(d) as usize;
        let len = train_data.doc_len(d);
        if len < 2 {
            continue;
        }
        for s in (0..len - 1).step_by(seq - 1) {
            let win_len = (len - s).min(seq);
            train_data.read_window_usize(d, s, win_len, &mut row_buf);
            let b = batch(&[(&row_buf, 1)], 1.0, &dev);
            let logits: Vec<f32> = model::forward(&params, b.tokens, &rope)
                .into_data()
                .iter::<f32>()
                .collect();
            let t = win_len - 1;
            for p in 0..t {
                let slice = &logits[p * VOCAB..(p + 1) * VOCAB];
                rec_buf.clear();
                pack_top_k_record(slice, top_k, &mut rec_buf);
                let gpos = doc_start + s + p;
                records[gpos * rec_len..(gpos + 1) * rec_len].copy_from_slice(&rec_buf);
            }
        }
    }

    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(&1u32.to_le_bytes());
    header.extend_from_slice(&(top_k as u32).to_le_bytes());
    header.extend_from_slice(&(VOCAB as u32).to_le_bytes());
    header.extend_from_slice(&(num_positions as u64).to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&corpus_digest);
    header.extend_from_slice(&teacher_digest);
    debug_assert_eq!(header.len(), HEADER_LEN);

    let mut hasher = Sha256::new();
    hasher.update(&header);
    hasher.update(&records);
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out_path)
        .map_err(|e| format!("create {}: {e} (outputs are never overwritten)", out_path.display()))?;
    file.write_all(&header)
        .and_then(|()| file.write_all(&records))
        .and_then(|()| file.write_all(digest.as_bytes()))
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;

    Ok(format!(
        "logit-cache: wrote {num_positions} positions (top_k={top_k}, {} bytes, sha256 {digest}) to {}",
        HEADER_LEN + records.len() + 64,
        out_path.display()
    ))
}

/// CLI verb:
/// `logit-cache --corpus DIR --teacher CKPT.bin --out CACHE.t4skd [--top-k 16]
/// [--seq 256] [--corpus-loader mmap|memory] [--backend cpu|cuda]`
pub fn logit_cache_cli(args: &[String]) -> Result<String, String> {
    let corpus = flag(args, "--corpus").ok_or("missing --corpus DIR")?;
    let teacher = flag(args, "--teacher").ok_or("missing --teacher CKPT.bin")?;
    let out = flag(args, "--out").ok_or("missing --out CACHE.t4skd")?;
    let top_k: usize = flag(args, "--top-k")
        .map_or(Ok(16), |v| v.parse())
        .map_err(|_| "invalid --top-k")?;
    let seq: usize = flag(args, "--seq")
        .map_or(Ok(256), |v| v.parse())
        .map_err(|_| "invalid --seq")?;
    let loader_memory = match flag(args, "--corpus-loader").as_deref() {
        None | Some("mmap") => false,
        Some("memory") => true,
        Some(o) => return Err(format!("--corpus-loader {o}: expected mmap or memory")),
    };
    let backend = flag(args, "--backend").unwrap_or_else(|| crate::default_backend().into());
    build_logit_cache(
        Path::new(&corpus),
        Path::new(&teacher),
        Path::new(&out),
        top_k,
        seq,
        loader_memory,
        &backend,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ckpt::Shape;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-kd-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn online_kl_is_zero_for_identical_logits_and_entropy_gate_filters_flat_rows() {
        let dev = device("cpu").unwrap();
        let n = 2;
        let mut t_data = vec![0.0f32; n * VOCAB];
        // Row 0: peaked distribution (low entropy < 0.5 nats).
        t_data[5] = 10.0;
        // Row 1: uniform distribution (high entropy = ln(512) ~ 6.24 nats).
        let t_logits = Tensor::<2>::from_data(TensorData::new(t_data.clone(), [n, VOCAB]), &dev);
        let s_same = Tensor::<2>::from_data(TensorData::new(t_data, [n, VOCAB]), &dev).require_grad();
        let w = Tensor::<1>::from_data(TensorData::new(vec![0.5f32, 0.5f32], [n]), &dev);
        let kl0 = online_forward_kl(s_same, t_logits.clone(), w.clone(), 1.0, None)
            .into_scalar::<f32>();
        assert!(kl0.abs() < 1e-5, "identical logits KL should be 0, got {kl0}");

        // Shifted student logits: uniform row 1 should be gated out when max_h = 2.0.
        let mut s_diff_data = vec![0.0f32; n * VOCAB];
        s_diff_data[VOCAB + 3] = 8.0;
        let s_ungated =
            Tensor::<2>::from_data(TensorData::new(s_diff_data.clone(), [n, VOCAB]), &dev);
        let s_gated = Tensor::<2>::from_data(TensorData::new(s_diff_data.clone(), [n, VOCAB]), &dev);
        let s_row0_only = Tensor::<2>::from_data(TensorData::new(s_diff_data, [n, VOCAB]), &dev);
        let w_row0 = Tensor::<1>::from_data(TensorData::new(vec![0.5f32, 0.0f32], [n]), &dev);
        let kl_all = online_forward_kl(s_ungated, t_logits.clone(), w.clone(), 1.0, None)
            .into_scalar::<f32>();
        let kl_gated =
            online_forward_kl(s_gated, t_logits.clone(), w, 1.0, Some(2.0)).into_scalar::<f32>();
        let kl_row0 = online_forward_kl(s_row0_only, t_logits, w_row0, 1.0, None)
            .into_scalar::<f32>();
        assert!(
            kl_all > kl_gated + 0.5 && (kl_gated - kl_row0).abs() < 1e-5,
            "entropy gate should drop row 1 exactly: all={kl_all} gated={kl_gated} row0={kl_row0}"
        );
    }

    #[test]
    fn logit_cache_round_trips_verifies_and_rejects_tamper() {
        let dir = temp_dir("cache");
        let corpus = dir.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        let tok = crate::assist::tests::synthetic();
        crate::train::tests::write_tiny_corpus(&corpus, &tok);

        let shape = Shape::parse("8,16,2,2,1", 32).unwrap();
        let ckpt = Checkpoint::blank(shape)
            .with_families(&crate::train::init_scratch(&shape, 17))
            .unwrap();
        let teacher_path = dir.join("teacher.bin");
        fs::write(&teacher_path, &ckpt).unwrap();

        let cache_path = dir.join("teacher.t4skd");
        let msg = build_logit_cache(&corpus, &teacher_path, &cache_path, 16, 16, false, "cpu").unwrap();
        assert!(msg.contains("top_k=16"), "{msg}");

        let manifest = fs::read(corpus.join("manifest.tsv")).unwrap();
        let corpus_sha = sha256_hex(&manifest);
        let cache = MmapLogitCache::open_verified(&cache_path, Some(&corpus_sha), None).unwrap();
        assert_eq!(cache.top_k, 16);
        assert_eq!(cache.teacher_sha256, sha256_hex(&ckpt));

        let mut probs = [0.0f32; VOCAB];
        let mut lprobs = [0.0f32; VOCAB];
        cache.decode_distribution(0, 1.0, &mut probs, &mut lprobs);
        let sum: f32 = probs.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4, "probs sum={sum}");

        // Drop mmap before modifying file (required on Windows).
        drop(cache);
        let mut raw = fs::read(&cache_path).unwrap();
        raw[HEADER_LEN + 5] ^= 0x55;
        fs::write(&cache_path, &raw).unwrap();
        assert!(MmapLogitCache::open_verified(&cache_path, Some(&corpus_sha), None).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
