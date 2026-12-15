//! Packed multi-model training along a leading model axis `M` (#129).
//!
//! Runs `M` independent models of the same shape in one batched forward pass,
//! one backward pass, and one batched AdamW optimizer step. Each member keeps
//! its own seed, learning rate, weight decay, sampler, optional reply mask,
//! and standard per-member checkpoint and resumable `state.t4s` outputs.
//!
//! On CPU, every packed member matches an isolated single-model run bit for
//! bit; on CUDA, differences stay within the documented TF32 tolerance.

use crate::ckpt::{Checkpoint, Shape, TRAINABLE_FAMILIES, sha256_hex};
use crate::corpus::Split;
use crate::corpus_mmap::{CorpusData, MmapSplit, ReplyBitset, manifest_mask_sha256};
use crate::model::{self, IS_MATRIX, Rope};
use crate::tok::EXPECTED_SHA256;
use crate::train::{self, Schedule};
use crate::{device, flag};
use burn::tensor::activation::{log_softmax, silu, softmax};
use burn::tensor::{Bool, Device, Int, Tensor, TensorData};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

/// Parameters for `M` packed models, each family stored as `[M, family_len]`.
pub type PackedFlat = Tensor<2>;

/// Reshaped views of `M` packed models, matching `model::Params` with leading axis `M`.
pub struct PackedParams {
    pub shape: Shape,
    pub members: usize,
    pub emb: Tensor<3>,
    pub rms_att: Tensor<3>,
    pub wq: Tensor<4>,
    pub wk: Tensor<4>,
    pub wv: Tensor<4>,
    pub wo: Tensor<4>,
    pub rms_ffn: Tensor<3>,
    pub w1: Tensor<4>,
    pub w2: Tensor<4>,
    pub w3: Tensor<4>,
    pub rms_final: Tensor<2>,
}

impl PackedParams {
    pub fn view(flat: &[PackedFlat], shape: Shape, members: usize) -> Self {
        let s = |i: usize| flat[i].clone();
        let (m, v, d, h, l, kv) = (
            members,
            shape.vocab,
            shape.dim,
            shape.hidden,
            shape.layers,
            shape.kv(),
        );
        Self {
            shape,
            members,
            emb: s(0).reshape([m, v, d]),
            rms_att: s(1).reshape([m, l, d]),
            wq: s(2).reshape([m, l, d, d]),
            wk: s(3).reshape([m, l, kv, d]),
            wv: s(4).reshape([m, l, kv, d]),
            wo: s(5).reshape([m, l, d, d]),
            rms_ffn: s(6).reshape([m, l, d]),
            w1: s(7).reshape([m, l, h, d]),
            w2: s(8).reshape([m, l, d, h]),
            w3: s(9).reshape([m, l, h, d]),
            rms_final: s(10).reshape([m, d]),
        }
    }
}

fn layer_t(w: &Tensor<4>, members: usize, l: usize, rows: usize, cols: usize) -> Tensor<3> {
    // [M, L, rows, cols] -> [M, rows, cols] -> transposed [M, cols, rows].
    w.clone()
        .slice([0..members, l..l + 1, 0..rows, 0..cols])
        .reshape([members, rows, cols])
        .swap_dims(1, 2)
}

fn gain(g: &Tensor<3>, members: usize, l: usize, dim: usize) -> Tensor<3> {
    g.clone()
        .slice([0..members, l..l + 1, 0..dim])
        .reshape([members, 1, dim])
}

fn rmsnorm(x: Tensor<3>, g: Tensor<3>) -> Tensor<3> {
    let ms = x.clone().powf_scalar(2.0).mean_dim(2);
    x * (ms + 1e-5).sqrt().recip() * g
}

/// Batched forward pass for `M` independent models:
/// `tokens` has shape `[M, B, T]`; returns logits of shape `[M, B*T, V]`.
pub fn forward(p: &PackedParams, tokens: Tensor<3, Int>, rope: &Rope) -> Tensor<3> {
    let s = p.shape;
    let m = p.members;
    let (v, dim, hidden, heads, kv_heads, head, kv) = (
        s.vocab,
        s.dim,
        s.hidden,
        s.heads,
        s.kv_heads,
        s.head(),
        s.kv(),
    );
    let [tm, b, t] = tokens.dims();
    debug_assert_eq!(tm, m);
    let n = b * t;
    let mb = m * b;
    let dev = tokens.device();

    // Shift member m's token IDs by m * V into flattened [M * V, D] embedding table.
    let offsets: Vec<i32> = (0..m).map(|mi| (mi * v) as i32).collect();
    let offset_t = Tensor::<1, Int>::from_data(TensorData::new(offsets, [m]), &dev).reshape([m, 1, 1]);
    let shifted = (tokens + offset_t).reshape([m * n]);
    let emb_flat = p.emb.clone().reshape([m * v, dim]);
    let mut x = emb_flat.select(0, shifted).reshape([m, n, dim]);

    let rep = heads / kv_heads;
    let scale = 1.0 / (head as f64).sqrt();
    let future: Tensor<4, Bool> =
        Tensor::<2, Bool>::tril_mask([t, t], 0, &dev).reshape([1, 1, t, t]);

    for l in 0..s.layers {
        let h = rmsnorm(x.clone(), gain(&p.rms_att, m, l, dim));
        let q = h
            .clone()
            .matmul(layer_t(&p.wq, m, l, dim, dim))
            .reshape([mb, t, dim]);
        let k = h
            .clone()
            .matmul(layer_t(&p.wk, m, l, kv, dim))
            .reshape([mb, t, kv]);
        let v_proj = h.matmul(layer_t(&p.wv, m, l, kv, dim));

        let q = rope.apply_batched(q).reshape([mb, t, heads, head]).swap_dims(1, 2);
        let k = rope
            .apply_batched(k)
            .reshape([mb, t, kv_heads, head])
            .swap_dims(1, 2);
        let v_proj = v_proj.reshape([mb, t, kv_heads, head]).swap_dims(1, 2);

        let widen = |t4: Tensor<4>| {
            t4.unsqueeze_dim::<5>(2)
                .repeat_dim(2, rep)
                .reshape([mb, heads, t, head])
        };
        let (k, v_proj) = (widen(k), widen(v_proj));
        let scores = q.matmul(k.swap_dims(2, 3)) * scale;
        let scores = scores.mask_fill(future.clone().expand([mb, heads, t, t]), -1.0e9);
        let att = softmax(scores, 3)
            .matmul(v_proj)
            .swap_dims(1, 2)
            .reshape([m, n, dim]);
        x = x + att.matmul(layer_t(&p.wo, m, l, dim, dim));

        let h = rmsnorm(x.clone(), gain(&p.rms_ffn, m, l, dim));
        let a = h.clone().matmul(layer_t(&p.w1, m, l, hidden, dim));
        let g = h.matmul(layer_t(&p.w3, m, l, hidden, dim));
        x = x + (silu(a) * g).matmul(layer_t(&p.w2, m, l, dim, hidden));
    }

    let xf = rmsnorm(x, p.rms_final.clone().reshape([m, 1, dim]));
    xf.matmul(p.emb.clone().swap_dims(1, 2))
}

/// Per-member weighted negative log-likelihood, returning shape `[M]`.
pub fn per_member_loss(
    logits: Tensor<3>,
    targets: Tensor<2, Int>,
    weights: Tensor<2>,
) -> Tensor<1> {
    let [m, n] = targets.dims();
    let logp = log_softmax(logits, 2)
        .gather(2, targets.reshape([m, n, 1]))
        .reshape([m, n]);
    (logp * weights).sum_dim(1).reshape([m]).neg()
}

/// Packs `M` members' family vectors (`[M][11][len]`) onto `device` as `[11]` tensors of shape `[M, len]`.
pub fn upload_packed(members: &[Vec<Vec<f32>>], device: &Device) -> Vec<PackedFlat> {
    let m = members.len();
    assert!(m > 0);
    (0..TRAINABLE_FAMILIES)
        .map(|f| {
            let len = members[0][f].len();
            let mut buf = Vec::with_capacity(m * len);
            for member in members {
                assert_eq!(member[f].len(), len);
                buf.extend_from_slice(&member[f]);
            }
            Tensor::<2>::from_data(TensorData::new(buf, [m, len]), device)
        })
        .collect()
}

/// Downloads `[11]` packed tensors of shape `[M, len]` back to `[M][11][len]`.
pub fn download_packed(flat: &[PackedFlat], members: usize) -> Vec<Vec<Vec<f32>>> {
    let raw: Vec<Vec<f32>> = flat
        .iter()
        .map(|t| t.clone().into_data().try_to_vec::<f32>().unwrap())
        .collect();
    (0..members)
        .map(|mi| {
            (0..TRAINABLE_FAMILIES)
                .map(|f| {
                    let len = raw[f].len() / members;
                    raw[f][mi * len..(mi + 1) * len].to_vec()
                })
                .collect()
        })
        .collect()
}

/// Configuration for one member inside a packed multi-model run.
#[derive(Clone, Debug)]
pub struct MemberSpec {
    pub run_dir: PathBuf,
    pub seed: u64,
    pub lr: f64,
    pub wd: f64,
}

/// Shared configuration for a `packed-train` batch.
#[derive(Clone, Debug)]
pub struct PackedRunConfig {
    pub corpus: PathBuf,
    pub shape: Shape,
    pub init: String,
    pub parent: Option<PathBuf>,
    pub steps: usize,
    pub pause_after: Option<usize>,
    pub batch: usize,
    pub seq: usize,
    pub eval_every: usize,
    pub eval_docs: usize,
    pub replies: bool,
    pub sampler: train::SamplerKind,
    pub schedule: Schedule,
    pub readback_every: usize,
    pub loader_memory: bool,
    pub backend: String,
}

/// Summary returned for each packed member after completion or pause.
#[derive(Clone, Debug)]
pub struct MemberResult {
    pub run_dir: PathBuf,
    pub step: usize,
    pub last_dev_bpb: Option<f64>,
    pub last_dev_reply_bpb: Option<f64>,
}

/// Trains `members` together along leading axis `M`, writing standard per-member
/// `config.txt`, `log.tsv`, `stepXXXXXXX.bin`, and `state.t4s` artifacts.
pub fn run_packed_with_vocab(
    cfg: &PackedRunConfig,
    members: &[MemberSpec],
    vocab: &[Vec<u8>],
) -> Result<Vec<MemberResult>, String> {
    if members.is_empty() {
        return Err("packed-train requires at least one member".into());
    }
    if cfg.steps == 0 || cfg.batch == 0 || cfg.eval_every == 0 || cfg.readback_every == 0 {
        return Err("steps, batch, eval_every, and readback_every must be at least 1".into());
    }
    if !(2..=cfg.shape.context).contains(&cfg.seq) {
        return Err(format!("--seq must be 2 to {}", cfg.shape.context));
    }
    let manifest = fs::read(cfg.corpus.join("manifest.tsv"))
        .map_err(|e| format!("corpus manifest: {e}"))?;
    let corpus_sha = sha256_hex(&manifest);

    let template = match cfg.init.as_str() {
        "scratch" => Checkpoint::blank(cfg.shape),
        "parent" => {
            let path = cfg
                .parent
                .clone()
                .unwrap_or_else(|| PathBuf::from("models/stories260K.bin"));
            let raw = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let ckpt = Checkpoint::parse(raw)?;
            if ckpt.shape != cfg.shape {
                return Err(format!(
                    "parent shape {} differs from requested shape {}",
                    ckpt.shape.label(),
                    cfg.shape.label()
                ));
            }
            ckpt
        }
        other => return Err(format!("--init {other}: expected scratch or parent")),
    };

    let (train_data, dev_data) = if cfg.loader_memory {
        let tr = Split::read_with_manifest(&cfg.corpus, "train", &manifest)?;
        let dv = Split::read_with_manifest(&cfg.corpus, "dev", &manifest)?;
        (CorpusData::Memory(tr), CorpusData::Memory(dv))
    } else {
        let tr = MmapSplit::open_verified(&cfg.corpus, "train", &manifest, EXPECTED_SHA256)?;
        let dv = MmapSplit::open_verified(&cfg.corpus, "dev", &manifest, EXPECTED_SHA256)?;
        (CorpusData::Mapped(tr), CorpusData::Mapped(dv))
    };

    let train_w = train::windows_data_pub(&train_data, cfg.seq, usize::MAX)?;
    let dev_w = train::windows_data_pub(&dev_data, cfg.seq, cfg.eval_docs)?;
    if train_w.is_empty() || dev_w.is_empty() {
        return Err("empty corpus split".into());
    }

    let train_mask: Option<ReplyBitset> = if cfg.replies {
        Some(
            if let Some(mask_sha) = manifest_mask_sha256(&manifest, "train") {
                ReplyBitset::open_verified(
                    &cfg.corpus.join("train.mask"),
                    train_data.token_len(),
                    &mask_sha,
                )?
            } else {
                ReplyBitset::from_split_vocab(&train_data, vocab)
            },
        )
    } else {
        None
    };
    let dev_mask: Option<ReplyBitset> = if cfg.replies {
        Some(
            if let Some(mask_sha) = manifest_mask_sha256(&manifest, "dev") {
                ReplyBitset::open_verified(
                    &cfg.corpus.join("dev.mask"),
                    dev_data.token_len(),
                    &mask_sha,
                )?
            } else {
                ReplyBitset::from_split_vocab(&dev_data, vocab)
            },
        )
    } else {
        None
    };

    let m_count = members.len();
    let mut locks = Vec::with_capacity(m_count);
    let mut config_lines = Vec::with_capacity(m_count);
    let mut samplers = Vec::with_capacity(m_count);
    let mut member_params = Vec::with_capacity(m_count);
    let mut member_m = Vec::with_capacity(m_count);
    let mut member_v = Vec::with_capacity(m_count);
    let mut start_step: Option<usize> = None;

    for spec in members {
        fs::create_dir_all(&spec.run_dir).map_err(|e| e.to_string())?;
        locks.push(train::lock_run_pub(&spec.run_dir)?);
        let line = train::format_config_line(
            &corpus_sha,
            &cfg.init,
            cfg.shape,
            spec.seed,
            cfg.steps,
            cfg.batch,
            cfg.seq,
            spec.lr,
            spec.wd,
            cfg.eval_every,
            cfg.eval_docs,
            cfg.replies,
            cfg.sampler,
            cfg.schedule,
        );
        let config_path = spec.run_dir.join("config.txt");
        if config_path.try_exists().map_err(|e| e.to_string())?
            && fs::read_to_string(&config_path)
                .map_err(|e| e.to_string())?
                .trim_end()
                != line
        {
            return Err(format!(
                "{}: run directory belongs to a different configuration",
                spec.run_dir.display()
            ));
        }
        let state_path = spec.run_dir.join("state.t4s");
        let (step, params, m_st, v_st) = if state_path.try_exists().map_err(|e| e.to_string())? {
            train::load_member_state(&state_path, &line, &cfg.shape)?
        } else {
            let params = match cfg.init.as_str() {
                "scratch" => train::init_scratch(&cfg.shape, spec.seed),
                _ => template.families(),
            };
            let zeros: Vec<Vec<f32>> = params.iter().map(|f| vec![0.0; f.len()]).collect();
            if !config_path.try_exists().map_err(|e| e.to_string())? {
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&config_path)
                    .map_err(|e| format!("create {}: {e}", config_path.display()))?;
                writeln!(f, "{line}")
                    .and_then(|()| f.sync_all())
                    .map_err(|e| format!("sync {}: {e}", config_path.display()))?;
            }
            let log_path = spec.run_dir.join("log.tsv");
            if !log_path.try_exists().map_err(|e| e.to_string())? {
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&log_path)
                    .map_err(|e| format!("create {}: {e}", log_path.display()))?;
                writeln!(f, "{}", train::log_header_pub(cfg.replies))
                    .and_then(|()| f.sync_all())
                    .map_err(|e| format!("sync {}: {e}", log_path.display()))?;
            }
            (0usize, params, zeros.clone(), zeros)
        };
        match start_step {
            None => start_step = Some(step),
            Some(s) if s != step => {
                return Err(format!(
                    "packed members must resume from the same step (found {s} and {step})"
                ));
            }
            _ => {}
        }
        samplers.push(train::Sampler::new_with_kind(
            train_w.len(),
            train_w.len(),
            cfg.batch,
            0,
            spec.seed,
            cfg.sampler,
        )?);
        config_lines.push(line);
        member_params.push(params);
        member_m.push(m_st);
        member_v.push(v_st);
    }

    let mut step = start_step.unwrap_or(0);
    let segment_start_step = step;
    let target_step = cfg.pause_after.unwrap_or(cfg.steps).min(cfg.steps);
    let dev = device(&cfg.backend)?;
    let parent_sha256 = (cfg.init == "parent").then(|| sha256_hex(&template.raw));
    let inner_dev = dev.clone().without_autodiff();
    let rope = Rope::new(cfg.seq, &cfg.shape, &dev);

    let mut flat: Vec<PackedFlat> = upload_packed(&member_params, &dev)
        .into_iter()
        .map(|t| t.require_grad())
        .collect();
    let mut m_opt = upload_packed(&member_m, &inner_dev);
    let mut v_opt = upload_packed(&member_v, &inner_dev);

    let mut acc_loss = vec![0.0f64; m_count];
    let mut acc_steps = vec![0usize; m_count];
    let mut seen_tokens = vec![0u64; m_count];
    let mut segment_tokens = vec![0u64; m_count];
    let mut window_tokens = vec![0usize; m_count];
    let mut last_dev_bpb = vec![None; m_count];
    let mut last_dev_reply_bpb = vec![None; m_count];
    let segment_clock = Instant::now();
    let mut clock = Instant::now();

    let mut dev_loss_acc: Option<Tensor<1>> = None;
    let mut dev_sq_acc: Option<Tensor<1>> = None;
    let mut pending_dev_steps = 0usize;

    while step < target_step {
        // Build [M, B, T] tokens, [M, B*T] targets, [M, B*T] weights.
        // Every member uses the same padded sequence length `t_max` across the packed batch
        // (with 0-weight padding for shorter rows, preserving identical gradients per member).
        let mut all_rows: Vec<Vec<Vec<usize>>> = Vec::with_capacity(m_count);
        let mut all_flags: Vec<Option<Vec<Vec<bool>>>> = Vec::with_capacity(m_count);
        let mut t_max = 1usize;
        let mut member_scored = vec![0usize; m_count];
        for (mi, sampler) in samplers.iter_mut().enumerate() {
            let indices = sampler.indices(step);
            let mut rows = Vec::with_capacity(indices.len());
            for &w in indices {
                let (d, s, l) = train_w[w as usize];
                let mut row = Vec::new();
                train_data.read_window_usize(d as usize, s as usize, l as usize, &mut row);
                t_max = t_max.max(row.len() - 1);
                rows.push(row);
            }
            member_scored[mi] = rows.iter().map(|r| r.len() - 1).sum();
            let flags = train_mask.as_ref().map(|mask| {
                indices
                    .iter()
                    .map(|&w| {
                        let (d, s, l) = train_w[w as usize];
                        let mut fv = Vec::new();
                        mask.read_window(
                            train_data.doc_start(d as usize) as usize,
                            s as usize,
                            l as usize,
                            &mut fv,
                        );
                        fv
                    })
                    .collect()
            });
            all_rows.push(rows);
            all_flags.push(flags);
        }

        let b_sz = cfg.batch;
        let n = b_sz * t_max;
        let mut tok_buf = Vec::with_capacity(m_count * n);
        let mut tgt_buf = Vec::with_capacity(m_count * n);
        let mut w_buf = Vec::with_capacity(m_count * n);

        for mi in 0..m_count {
            let rows = &all_rows[mi];
            let norm = match &all_flags[mi] {
                None => 1.0 / member_scored[mi] as f32,
                Some(flags) => {
                    let rep_cnt = flags
                        .iter()
                        .map(|f| f.iter().filter(|&&x| x).count())
                        .sum::<usize>()
                        .max(1);
                    1.0 / rep_cnt as f32
                }
            };
            for (r_idx, ids) in rows.iter().enumerate() {
                for p in 0..t_max {
                    let scored = match &all_flags[mi] {
                        None => p + 1 < ids.len(),
                        Some(flags) => p + 1 < ids.len() && flags[r_idx].get(p).copied().unwrap_or(false),
                    };
                    tok_buf.push(*ids.get(p).unwrap_or(&0) as i32);
                    tgt_buf.push(*ids.get(p + 1).unwrap_or(&0) as i32);
                    w_buf.push(if scored { norm } else { 0.0 });
                }
            }
        }

        let tokens_t = Tensor::<3, Int>::from_data(TensorData::new(tok_buf, [m_count, b_sz, t_max]), &dev);
        let targets_t = Tensor::<2, Int>::from_data(TensorData::new(tgt_buf, [m_count, n]), &dev);
        let weights_t = Tensor::<2>::from_data(TensorData::new(w_buf, [m_count, n]), &dev);

        let logits = forward(&PackedParams::view(&flat, cfg.shape, m_count), tokens_t, &rope);
        let losses = per_member_loss(logits, targets_t, weights_t);
        let total_loss = losses.clone().sum();
        let grads = total_loss.backward();
        let g: Vec<Tensor<2>> = flat.iter().map(|p| p.grad(&grads).unwrap()).collect();

        // Per-member gradient squared norm [M].
        let sq = g
            .iter()
            .map(|x| x.clone().powf_scalar(2.0).sum_dim(1).reshape([m_count]))
            .reduce(|a, b| a + b)
            .unwrap();

        let t_step = (step + 1) as i32;
        let (_, beta2) = train::schedule_lr_beta2(cfg.schedule, 1.0, cfg.steps, step, false);
        let (c1, c2) = (1.0 - 0.9f64.powi(t_step), 1.0 - beta2.powi(t_step));
        let mut lrs = Vec::with_capacity(m_count);
        let mut lr_wds = Vec::with_capacity(m_count);
        for spec in members {
            let (lr, _) = train::schedule_lr_beta2(cfg.schedule, spec.lr, cfg.steps, step, false);
            lrs.push(lr as f32);
            lr_wds.push((lr * spec.wd) as f32);
        }
        let col = |vals: Vec<f32>| Tensor::<2>::from_data(TensorData::new(vals, [m_count, 1]), &inner_dev);
        let lr_t = col(lrs);
        let lr_wd_t = col(lr_wds);

        let clip_t = if cfg.readback_every == 1 {
            let loss_vals: Vec<f32> = losses.inner().into_data().iter::<f32>().collect();
            let sq_vals: Vec<f32> = sq.into_data().iter::<f32>().collect();
            let mut clips = Vec::with_capacity(m_count);
            for mi in 0..m_count {
                let lv = loss_vals[mi] as f64;
                let norm = (sq_vals[mi] as f64).sqrt();
                if !lv.is_finite() || !norm.is_finite() {
                    return Err(format!("member {mi}: nonfinite loss or gradient at step {step}"));
                }
                acc_loss[mi] += lv;
                acc_steps[mi] += 1;
                clips.push((1.0 / norm.max(1.0)) as f32);
            }
            col(clips)
        } else {
            let li = losses.inner();
            dev_loss_acc = Some(match dev_loss_acc {
                Some(a) => a + li,
                None => li,
            });
            dev_sq_acc = Some(match dev_sq_acc {
                Some(a) => a + sq.clone(),
                None => sq.clone(),
            });
            pending_dev_steps += 1;
            sq.sqrt().clamp_min(1.0).recip().reshape([m_count, 1])
        };

        let mut next = Vec::with_capacity(TRAINABLE_FAMILIES);
        for (i, ((p, g), (mi, vi))) in flat
            .into_iter()
            .zip(g)
            .zip(m_opt.iter_mut().zip(v_opt.iter_mut()))
            .enumerate()
        {
            let g = g * clip_t.clone();
            *mi = mi.clone() * 0.9 + g.clone() * 0.1;
            *vi = vi.clone() * beta2 + g.clone() * g * (1.0 - beta2);
            let update = (mi.clone() / c1) / ((vi.clone() / c2).sqrt() + 1e-8);
            let mut p = p.inner();
            if IS_MATRIX[i] {
                p = p.clone() - p * lr_wd_t.clone();
            }
            next.push(Tensor::from_inner(p - update * lr_t.clone()).require_grad());
        }
        flat = next;
        step += 1;
        for mi in 0..m_count {
            seen_tokens[mi] += member_scored[mi] as u64;
            segment_tokens[mi] += member_scored[mi] as u64;
            window_tokens[mi] += member_scored[mi];
        }

        let eval_due = step.is_multiple_of(cfg.eval_every) || step == cfg.steps || step == target_step;
        if pending_dev_steps > 0 && (pending_dev_steps >= cfg.readback_every || eval_due) {
            let (l_t, s_t) = (dev_loss_acc.take().unwrap(), dev_sq_acc.take().unwrap());
            let lv: Vec<f32> = l_t.into_data().iter::<f32>().collect();
            let sv: Vec<f32> = s_t.into_data().iter::<f32>().collect();
            for mi in 0..m_count {
                if !lv[mi].is_finite() || !sv[mi].is_finite() {
                    return Err(format!("member {mi}: nonfinite loss or gradient by step {step}"));
                }
                acc_loss[mi] += lv[mi] as f64;
                acc_steps[mi] += pending_dev_steps;
            }
            pending_dev_steps = 0;
        }

        if eval_due {
            let secs = clock.elapsed().as_secs_f64();
            let all_params = download_packed(&flat, m_count);
            let all_m = download_packed(&m_opt, m_count);
            let all_v = download_packed(&v_opt, m_count);

            let is_scheduled_eval = step.is_multiple_of(cfg.eval_every) || step == cfg.steps;
            for mi in 0..m_count {
                let spec = &members[mi];
                train::save_member_state(
                    &spec.run_dir.join("state.t4s"),
                    &config_lines[mi],
                    step,
                    &all_params[mi],
                    &all_m[mi],
                    &all_v[mi],
                )?;
                if is_scheduled_eval || step == target_step {
                    let single_flat = model::upload(&all_params[mi], &dev);
                    let (all_sc, rep_sc) = train::evaluate_data_pub(
                        &single_flat,
                        cfg.shape,
                        &dev_data,
                        &dev_w,
                        dev_mask.as_ref(),
                        vocab,
                        cfg.batch,
                        cfg.seq,
                        &dev,
                    )?;
                    let bin = template.with_families(&all_params[mi])?;
                    let ckpt_name = format!("step{step:07}.bin");
                    train::publish_checkpoint_pub(&spec.run_dir.join(&ckpt_name), &bin)?;
                    let (lr_now, _) =
                        train::schedule_lr_beta2(cfg.schedule, spec.lr, cfg.steps, step - 1, false);
                    let mean_train = if acc_steps[mi] > 0 {
                        acc_loss[mi] / acc_steps[mi] as f64
                    } else {
                        0.0
                    };
                    let rate = if secs > 0.0 {
                        window_tokens[mi] as f64 / secs
                    } else {
                        0.0
                    };
                    let dev_bpb = all_sc.bits_per_byte();
                    let dev_rep_bpb = rep_sc.map(|r| r.bits_per_byte());
                    let mut row = format!(
                        "{step}\t{lr_now:.6}\t{mean_train:.5}\t{:.5}\t{dev_bpb:.5}\t{}\t{secs:.1}\t{rate:.0}\t{ckpt_name} {}",
                        all_sc.nats_per_token(),
                        seen_tokens[mi],
                        sha256_hex(&bin),
                    );
                    if let Some(r) = rep_sc {
                        write!(row, "\t{:.5}\t{:.5}", r.nats_per_token(), r.bits_per_byte()).unwrap();
                    }
                    let log_path = spec.run_dir.join("log.tsv");
                    let mut log = OpenOptions::new()
                        .append(true)
                        .open(&log_path)
                        .map_err(|e| format!("open {}: {e}", log_path.display()))?;
                    writeln!(log, "{row}")
                        .and_then(|()| log.sync_all())
                        .map_err(|e| format!("append {}: {e}", log_path.display()))?;
                    last_dev_bpb[mi] = Some(dev_bpb);
                    last_dev_reply_bpb[mi] = dev_rep_bpb;
                    acc_loss[mi] = 0.0;
                    acc_steps[mi] = 0;
                    window_tokens[mi] = 0;
                }
            }
            clock = Instant::now();
        }
    }

    let seg_secs = segment_clock.elapsed().as_secs_f64();
    let status = if step == cfg.steps { "completed" } else { "paused" };
    for (mi, spec) in members.iter().enumerate() {
        crate::runs::record_segment(
            &spec.run_dir,
            segment_start_step,
            step,
            segment_tokens[mi],
            seg_secs,
            &cfg.backend,
            parent_sha256.as_deref(),
            status,
        )?;
        if step == cfg.steps {
            crate::runs::finish(&spec.run_dir, &cfg.backend, &manifest, parent_sha256.as_deref())?;
        }
    }

    let _ = locks;
    Ok(members
        .iter()
        .enumerate()
        .map(|(mi, spec)| MemberResult {
            run_dir: spec.run_dir.clone(),
            step,
            last_dev_bpb: last_dev_bpb[mi],
            last_dev_reply_bpb: last_dev_reply_bpb[mi],
        })
        .collect())
}

fn parse_csv_f64(raw: &str, name: &str) -> Result<Vec<f64>, String> {
    raw.split(',')
        .map(|s| s.trim().parse::<f64>().map_err(|_| format!("invalid {name} entry {s:?}")))
        .collect()
}

fn parse_csv_u64(raw: &str, name: &str) -> Result<Vec<u64>, String> {
    raw.split(',')
        .map(|s| s.trim().parse::<u64>().map_err(|_| format!("invalid {name} entry {s:?}")))
        .collect()
}

/// CLI verb:
/// `packed-train --corpus DIR --runs DIR1,DIR2,... --lrs LR1,LR2,... [--seeds 1,2,...]
/// [--wds 0.01,...] --init scratch|parent [--shape D,H,L,QH,KVH] [--context N]
/// [--steps N] [--pause-after N] [--batch N] [--seq N] [--eval-every N] [--eval-docs N]
/// [--loss-on all|replies] [--sampler legacy|feistel] [--schedule cosine|wsd]
/// [--readback-every N] [--corpus-loader mmap|memory] [--backend cpu|cuda]`
pub fn run(args: &[String]) -> Result<String, String> {
    let corpus = PathBuf::from(flag(args, "--corpus").ok_or("missing --corpus DIR")?);
    let runs_raw = flag(args, "--runs").ok_or("missing --runs DIR1,DIR2,...")?;
    let run_dirs: Vec<PathBuf> = runs_raw
        .split(',')
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    if run_dirs.is_empty() {
        return Err("--runs needs at least one directory".into());
    }
    let m = run_dirs.len();

    let lrs = match flag(args, "--lrs") {
        Some(raw) => parse_csv_f64(&raw, "--lrs")?,
        None => vec![1e-3; m],
    };
    let seeds = match flag(args, "--seeds") {
        Some(raw) => parse_csv_u64(&raw, "--seeds")?,
        None => (1..=m as u64).collect(),
    };
    let wds = match flag(args, "--wds") {
        Some(raw) => parse_csv_f64(&raw, "--wds")?,
        None => vec![0.01; m],
    };
    let expand_f64 = |v: Vec<f64>, name: &str| -> Result<Vec<f64>, String> {
        if v.len() == m {
            Ok(v)
        } else if v.len() == 1 {
            Ok(vec![v[0]; m])
        } else {
            Err(format!("{name} length {} must be 1 or match --runs ({m})", v.len()))
        }
    };
    let expand_u64 = |v: Vec<u64>, name: &str| -> Result<Vec<u64>, String> {
        if v.len() == m {
            Ok(v)
        } else if v.len() == 1 {
            Ok(vec![v[0]; m])
        } else {
            Err(format!("{name} length {} must be 1 or match --runs ({m})", v.len()))
        }
    };
    let lrs = expand_f64(lrs, "--lrs")?;
    let seeds = expand_u64(seeds, "--seeds")?;
    let wds = expand_f64(wds, "--wds")?;

    let init = flag(args, "--init").unwrap_or_else(|| "scratch".into());
    let context: usize = flag(args, "--context")
        .map(|v| v.parse().map_err(|_| "invalid --context"))
        .transpose()?
        .unwrap_or(512);
    let shape = match flag(args, "--shape") {
        Some(raw) => Shape::parse(&raw, context)?,
        None => Shape::STOCK,
    };
    let steps: usize = flag(args, "--steps")
        .map(|v| v.parse().map_err(|_| "invalid --steps"))
        .transpose()?
        .unwrap_or(100);
    let pause_after: Option<usize> = flag(args, "--pause-after")
        .map(|v| v.parse().map_err(|_| "invalid --pause-after"))
        .transpose()?;
    let batch: usize = flag(args, "--batch")
        .map(|v| v.parse().map_err(|_| "invalid --batch"))
        .transpose()?
        .unwrap_or(16);
    let seq: usize = flag(args, "--seq")
        .map(|v| v.parse().map_err(|_| "invalid --seq"))
        .transpose()?
        .unwrap_or(64);
    let eval_every: usize = flag(args, "--eval-every")
        .map(|v| v.parse().map_err(|_| "invalid --eval-every"))
        .transpose()?
        .unwrap_or(steps);
    let eval_docs: usize = flag(args, "--eval-docs")
        .map(|v| v.parse().map_err(|_| "invalid --eval-docs"))
        .transpose()?
        .unwrap_or(200);
    let readback_every: usize = flag(args, "--readback-every")
        .map(|v| v.parse().map_err(|_| "invalid --readback-every"))
        .transpose()?
        .unwrap_or(1);
    let replies = match flag(args, "--loss-on").as_deref() {
        None | Some("all") => false,
        Some("replies") => true,
        Some(o) => return Err(format!("--loss-on {o}: expected all or replies")),
    };
    let sampler = match flag(args, "--sampler").as_deref() {
        None | Some("legacy") => train::SamplerKind::Legacy,
        Some("feistel") => train::SamplerKind::Feistel,
        Some(o) => return Err(format!("--sampler {o}: expected legacy or feistel")),
    };
    let schedule = match flag(args, "--schedule").as_deref() {
        None | Some("cosine") => Schedule::Cosine,
        Some("wsd") => {
            let decay_frac: f64 = flag(args, "--decay-frac")
                .map(|v| v.parse().map_err(|_| "invalid --decay-frac"))
                .transpose()?
                .unwrap_or(0.2);
            let decay_beta2: f64 = flag(args, "--decay-beta2")
                .map(|v| v.parse().map_err(|_| "invalid --decay-beta2"))
                .transpose()?
                .unwrap_or(0.99);
            Schedule::Wsd {
                decay_frac,
                decay_beta2,
            }
        }
        Some(o) => return Err(format!("--schedule {o}: expected cosine or wsd")),
    };
    let loader_memory = match flag(args, "--corpus-loader").as_deref() {
        None | Some("mmap") => false,
        Some("memory") => true,
        Some(o) => return Err(format!("--corpus-loader {o}: expected mmap or memory")),
    };
    let backend = flag(args, "--backend").unwrap_or_else(|| crate::default_backend().into());

    let cfg = PackedRunConfig {
        corpus,
        shape,
        init,
        parent: flag(args, "--parent").map(PathBuf::from),
        steps,
        pause_after,
        batch,
        seq,
        eval_every,
        eval_docs,
        replies,
        sampler,
        schedule,
        readback_every,
        loader_memory,
        backend: backend.clone(),
    };
    let members: Vec<MemberSpec> = (0..m)
        .map(|i| MemberSpec {
            run_dir: run_dirs[i].clone(),
            seed: seeds[i],
            lr: lrs[i],
            wd: wds[i],
        })
        .collect();
    let vocab = crate::corpus::tokenizer(args)?.vocab;
    let start = Instant::now();
    let results = run_packed_with_vocab(&cfg, &members, &vocab)?;
    let elapsed = start.elapsed().as_secs_f64();
    let mut out = format!(
        "packed-train ({m} members, shape {}, backend {backend}, {elapsed:.2}s host training time):",
        shape.label()
    );
    for (i, r) in results.iter().enumerate() {
        let score = r
            .last_dev_reply_bpb
            .or(r.last_dev_bpb)
            .map(|v| format!("{v:.6} bpb"))
            .unwrap_or_else(|| "-".into());
        write!(
            out,
            "\n  member {i} ({}): step {} dev {score}",
            r.run_dir.display(),
            r.step
        )
        .unwrap();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-packed-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn packed_forward_and_backward_match_solo_on_cpu() {
        let dev = device("cpu").unwrap();
        let shape = Shape::parse("16,32,2,4,2", 64).unwrap();
        let rope = Rope::new(16, &shape, &dev);
        let p0 = train::init_scratch(&shape, 11);
        let p1 = train::init_scratch(&shape, 29);
        let flat0: Vec<model::Flat> = model::upload(&p0, &dev).into_iter().map(|t| t.require_grad()).collect();
        let flat_packed: Vec<PackedFlat> = upload_packed(&[p0, p1], &dev).into_iter().map(|t| t.require_grad()).collect();

        let ids0: Vec<usize> = vec![1, 5, 10, 15, 20, 25, 30, 2];
        let ids1: Vec<usize> = vec![1, 7, 14, 21, 28, 35, 42, 2];
        let b0 = crate::batch(&[(&ids0, 1)], 1.0 / 7.0, &dev);
        let logits_solo = model::forward(&model::Params::view(&flat0, shape), b0.tokens.clone(), &rope);
        let loss_solo = model::loss(logits_solo.clone(), b0.targets.clone(), b0.weights.clone());
        let grads_solo = loss_solo.backward();

        let mut tok_buf = Vec::new();
        let mut tgt_buf = Vec::new();
        let mut w_buf = Vec::new();
        for ids in [&ids0, &ids1] {
            for p in 0..7 {
                tok_buf.push(ids[p] as i32);
                tgt_buf.push(ids[p + 1] as i32);
                w_buf.push(1.0 / 7.0);
            }
        }
        let tokens_p = Tensor::<3, Int>::from_data(TensorData::new(tok_buf, [2, 1, 7]), &dev);
        let targets_p = Tensor::<2, Int>::from_data(TensorData::new(tgt_buf, [2, 7]), &dev);
        let weights_p = Tensor::<2>::from_data(TensorData::new(w_buf, [2, 7]), &dev);
        let logits_p = forward(&PackedParams::view(&flat_packed, shape, 2), tokens_p, &rope);
        let losses_p = per_member_loss(logits_p.clone(), targets_p, weights_p);
        let grads_p = losses_p.clone().sum().backward();

        let l_solo: Vec<f32> = logits_solo.into_data().iter::<f32>().collect();
        let l_p0: Vec<f32> = logits_p.slice([0..1, 0..7, 0..512]).into_data().iter::<f32>().collect();
        assert_eq!(
            l_solo.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            l_p0.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            "forward logits must be bit-exact"
        );
        for f in 0..TRAINABLE_FAMILIES {
            let gs: Vec<f32> = flat0[f].grad(&grads_solo).unwrap().into_data().iter::<f32>().collect();
            let len = gs.len();
            let gp: Vec<f32> = flat_packed[f]
                .grad(&grads_p)
                .unwrap()
                .slice([0..1, 0..len])
                .into_data()
                .iter::<f32>()
                .collect();
            assert_eq!(
                gs.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                gp.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                "family {f} backward grad must be bit-exact"
            );
        }
    }

    #[test]
    fn packed_members_match_isolated_cpu_runs_bit_for_bit() {
        let root = temp_dir("parity");
        let corpus = root.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        let tok = crate::assist::tests::synthetic();
        crate::train::tests::write_tiny_corpus(&corpus, &tok);

        let shape = Shape::parse("16,32,2,4,2", 64).unwrap();
        let specs = [
            (11u64, 0.002f64, 0.01f64),
            (29u64, 0.005f64, 0.02f64),
            (47u64, 0.001f64, 0.00f64),
        ];

        // Case 1: equal window length across members (--seq 8, matching fixed-window training)
        // with distinct seeds, learning rates, weight decays, and reply masks -> BIT-EXACT on CPU.
        for &replies in &[false, true] {
            let tag = if replies { "rep" } else { "all" };
            let packed_members: Vec<MemberSpec> = specs
                .iter()
                .enumerate()
                .map(|(i, &(seed, lr, wd))| MemberSpec {
                    run_dir: root.join(format!("packed-{tag}-{i}")),
                    seed,
                    lr,
                    wd,
                })
                .collect();

            let cfg = PackedRunConfig {
                corpus: corpus.clone(),
                shape,
                init: "scratch".into(),
                parent: None,
                steps: 4,
                pause_after: None,
                batch: 2,
                seq: 8,
                eval_every: 4,
                eval_docs: 10,
                replies,
                sampler: train::SamplerKind::Legacy,
                schedule: Schedule::Cosine,
                readback_every: 1,
                loader_memory: false,
                backend: "cpu".into(),
            };
            run_packed_with_vocab(&cfg, &packed_members, &tok.vocab).unwrap();

            for (i, &(seed, lr, wd)) in specs.iter().enumerate() {
                let solo_dir = root.join(format!("solo-{tag}-{i}"));
                let mut args = vec![
                    "train".into(),
                    "--corpus".into(),
                    corpus.to_string_lossy().into_owned(),
                    "--run".into(),
                    solo_dir.to_string_lossy().into_owned(),
                    "--init".into(),
                    "scratch".into(),
                    "--shape".into(),
                    "16,32,2,4,2".into(),
                    "--context".into(),
                    "64".into(),
                    "--seed".into(),
                    seed.to_string(),
                    "--lr".into(),
                    lr.to_string(),
                    "--wd".into(),
                    wd.to_string(),
                    "--steps".into(),
                    "4".into(),
                    "--batch".into(),
                    "2".into(),
                    "--seq".into(),
                    "8".into(),
                    "--eval-every".into(),
                    "4".into(),
                    "--eval-docs".into(),
                    "10".into(),
                    "--backend".into(),
                    "cpu".into(),
                ];
                if replies {
                    args.push("--loss-on".into());
                    args.push("replies".into());
                }
                train::train_with_vocab_pub(&args, &tok.vocab).unwrap();

                let packed_bin = fs::read(packed_members[i].run_dir.join("step0000004.bin")).unwrap();
                let solo_bin = fs::read(solo_dir.join("step0000004.bin")).unwrap();
                assert_eq!(
                    packed_bin, solo_bin,
                    "member {i} (replies={replies}): packed checkpoint must equal solo checkpoint bit for bit on CPU"
                );
                let packed_state = fs::read(packed_members[i].run_dir.join("state.t4s")).unwrap();
                let solo_state = fs::read(solo_dir.join("state.t4s")).unwrap();
                assert_eq!(
                    packed_state, solo_state,
                    "member {i} (replies={replies}): packed optimizer state must equal solo state bit for bit on CPU"
                );
                crate::runs::run(&[
                    "--verify".into(),
                    packed_members[i].run_dir.to_string_lossy().into_owned(),
                ])
                .unwrap();
            }
        }

        // Case 2: heterogeneous per-member padding lengths (--seq 32 across short variable docs)
        // introduces zero-weight padded rows into GEMM tiling, staying within 1e-6 of solo.
        let var_members: Vec<MemberSpec> = specs
            .iter()
            .enumerate()
            .map(|(i, &(seed, lr, wd))| MemberSpec {
                run_dir: root.join(format!("packed-var-{i}")),
                seed,
                lr,
                wd,
            })
            .collect();
        let var_cfg = PackedRunConfig {
            corpus: corpus.clone(),
            shape,
            init: "scratch".into(),
            parent: None,
            steps: 4,
            pause_after: None,
            batch: 2,
            seq: 32,
            eval_every: 4,
            eval_docs: 10,
            replies: false,
            sampler: train::SamplerKind::Legacy,
            schedule: Schedule::Cosine,
            readback_every: 1,
            loader_memory: false,
            backend: "cpu".into(),
        };
        run_packed_with_vocab(&var_cfg, &var_members, &tok.vocab).unwrap();
        let solo_var_dir = root.join("solo-var-0");
        let solo_var_args = vec![
            "train".into(),
            "--corpus".into(),
            corpus.to_string_lossy().into_owned(),
            "--run".into(),
            solo_var_dir.to_string_lossy().into_owned(),
            "--init".into(),
            "scratch".into(),
            "--shape".into(),
            "16,32,2,4,2".into(),
            "--context".into(),
            "64".into(),
            "--seed".into(),
            specs[0].0.to_string(),
            "--lr".into(),
            specs[0].1.to_string(),
            "--wd".into(),
            specs[0].2.to_string(),
            "--steps".into(),
            "4".into(),
            "--batch".into(),
            "2".into(),
            "--seq".into(),
            "32".into(),
            "--eval-every".into(),
            "4".into(),
            "--eval-docs".into(),
            "10".into(),
            "--backend".into(),
            "cpu".into(),
        ];
        train::train_with_vocab_pub(&solo_var_args, &tok.vocab).unwrap();
        let pf = Checkpoint::parse(fs::read(var_members[0].run_dir.join("step0000004.bin")).unwrap())
            .unwrap()
            .floats();
        let sf = Checkpoint::parse(fs::read(solo_var_dir.join("step0000004.bin")).unwrap())
            .unwrap()
            .floats();
        let max_diff = pf.iter().zip(&sf).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "variable-padding max_diff={max_diff:e}");

        let _ = fs::remove_dir_all(&root);
    }
}
