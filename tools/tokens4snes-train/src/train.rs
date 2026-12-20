//! AdamW training of any supported shape on a prepared corpus, with resume.
//! `--init parent` keeps the parent's shape; `--init scratch --shape
//! DIM,HIDDEN,LAYERS,HEADS,KV_HEADS [--context N]` starts a new one.
//!
//! Schedule and optimizer follow the #39 recipe: AdamW betas 0.9/0.95,
//! epsilon 1e-8, weight decay on matrices only, global gradient clip 1.0,
//! linear warmup over the first 5% of updates, then cosine to 10% of peak.
//! Each update normalizes once over all scored targets in the batch.
//! Every `--eval-every` updates it scores the dev split, appends a log row,
//! exports a cartridge-format checkpoint and saves resumable state.
//!
//! `--loss-on replies` scores only the model's own turns (see
//! `assist::reply_mask`). An explicit `--prompt-weight` includes prompt
//! targets at the specified weight and masks runtime results. A batch with
//! zero total weight fails before the optimizer runs in this explicit mode.
//! The dev columns of the log still cover every
//! token, so they compare with other runs; such a run appends two columns,
//! `dev_reply_nats` and `dev_reply_bpb`, for the dev score on reply tokens
//! alone, which is what it trains.

mod objective;
mod replay;
mod journal;
mod qat_eval;

use crate::assist::TurnTarget;
use crate::ckpt::{Checkpoint, Shape, TRAINABLE_FAMILIES, sha256_hex};
use crate::corpus::Split;
use crate::corpus_mmap::{CorpusData, MmapSplit, ReplyBitset, manifest_mask_sha256};
use crate::model::{self, Flat, IS_MATRIX, Params, Rope};
use crate::tok::EXPECTED_SHA256;
use crate::{batch, device, flag};
use burn_tensor::{Tensor, TensorData};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;

pub(crate) use replay::{Sampler, SamplerKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Schedule {
    Cosine,
    Wsd { decay_frac: f64, decay_beta2: f64 },
}

pub(crate) fn schedule_lr_beta2(
    schedule: Schedule,
    peak_lr: f64,
    steps: usize,
    step: usize,
    is_decay_branch: bool,
) -> (f64, f64) {
    match schedule {
        Schedule::Cosine => {
            let warm = (steps as f64 * 0.05).max(1.0);
            let s = step as f64;
            if s < warm {
                return (peak_lr * (s + 1.0) / warm, 0.95);
            }
            let progress = ((s - warm) / (steps as f64 - warm).max(1.0)).min(1.0);
            (
                peak_lr * (0.1 + 0.9 * 0.5 * (1.0 + (std::f64::consts::PI * progress).cos())),
                0.95,
            )
        }
        Schedule::Wsd {
            decay_frac,
            decay_beta2,
        } => {
            if is_decay_branch {
                let progress = (step as f64 / steps.max(1) as f64).min(1.0);
                return (peak_lr * (1.0 - progress), decay_beta2);
            }
            let warm = (steps as f64 * 0.05).max(1.0);
            let decay_steps = ((steps as f64) * decay_frac).round().max(1.0) as usize;
            let decay_start = steps.saturating_sub(decay_steps);
            let s = step as f64;
            if s < warm {
                (peak_lr * (s + 1.0) / warm, 0.95)
            } else if step < decay_start {
                (peak_lr, 0.95)
            } else {
                let progress = ((step - decay_start) as f64 / decay_steps.max(1) as f64).min(1.0);
                (peak_lr * (1.0 - progress), decay_beta2)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn format_config_line(
    corpus_sha: &str,
    init: &str,
    shape: Shape,
    seed: u64,
    steps: usize,
    batch: usize,
    seq: usize,
    lr: f64,
    wd: f64,
    eval_every: usize,
    eval_docs: usize,
    replies: bool,
    sampler: SamplerKind,
    schedule: Schedule,
) -> String {
    let cfg = Config {
        corpus: PathBuf::new(),
        corpus_sha: corpus_sha.to_string(),
        init: init.to_string(),
        shape,
        seed,
        steps,
        batch,
        seq,
        lr,
        wd,
        eval_every,
        eval_docs,
        replies,
        prompt_weight: None,
        sampler,
        schedule,
        decay_from: None,
        cooldown_corpus_sha: None,
        cooldown_ratio: None,
        kd_teacher_sha: None,
        kd_cache_sha: None,
        kd_alpha: None,
        kd_temp: None,
        kd_entropy_gate: None,
        qat: crate::qat::QatConfig {
            mode: crate::qat::QatMode::None,
            fractions: crate::qat::Fractions::STOCK,
            from_step: 0,
            lr_mult: 1.0,
            freeze_frac: 0.15,
        },
    };
    cfg.line()
}

pub(crate) fn windows_data_pub(
    split: &CorpusData,
    seq: usize,
    docs: usize,
) -> Result<Vec<(u32, u32, u16)>, String> {
    windows_data(split, seq, docs)
}

pub(crate) fn lock_run_pub(dir: &Path) -> Result<File, String> {
    lock_run(dir)
}

pub(crate) fn log_header_pub(replies: bool) -> String {
    log_header(replies)
}

pub(crate) fn publish_checkpoint_pub(path: &Path, expected: &[u8]) -> Result<(), String> {
    publish_checkpoint(path, expected)
}

#[allow(clippy::type_complexity)]
pub(crate) fn load_member_state(
    path: &Path,
    config: &str,
    shape: &Shape,
) -> Result<(usize, Vec<Vec<f32>>, Vec<Vec<f32>>, Vec<Vec<f32>>), String> {
    let (s, _) = load_state_with_digest(path, config, shape)?;
    Ok((s.step, s.params, s.m, s.v))
}

pub(crate) fn save_member_state(
    path: &Path,
    config: &str,
    step: usize,
    params: &[Vec<f32>],
    m: &[Vec<f32>],
    v: &[Vec<f32>],
) -> Result<String, String> {
    let s = State {
        step,
        params: params.to_vec(),
        m: m.to_vec(),
        v: v.to_vec(),
    };
    save_state(path, config, &s)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_data_pub(
    flat: &[Flat],
    shape: Shape,
    dev_split: &CorpusData,
    wins: &[(u32, u32, u16)],
    mask: Option<&ReplyBitset>,
    vocab: &[Vec<u8>],
    rows: usize,
    seq: usize,
    device: &burn_tensor::Device,
) -> Result<(Scored, Option<Scored>), String> {
    let (all, replies) = evaluate_data(flat, shape, dev_split, wins, mask, vocab, rows, seq, device);
    all.validate("all-token")?;
    if let Some(r) = replies {
        r.validate("reply-only")?;
    }
    Ok((all, replies))
}

pub(crate) fn train_with_vocab_pub(args: &[String], vocab: &[Vec<u8>]) -> Result<String, String> {
    train_with_vocab(args, || Ok(vocab.to_vec()))
}

struct Config {
    corpus: PathBuf,
    corpus_sha: String,
    init: String,
    shape: Shape,
    seed: u64,
    steps: usize,
    batch: usize,
    seq: usize,
    lr: f64,
    wd: f64,
    eval_every: usize,
    eval_docs: usize,
    /// Score only the model's own turns (`--loss-on replies`).
    replies: bool,
    prompt_weight: Option<f64>,
    sampler: replay::SamplerKind,
    schedule: Schedule,
    decay_from: Option<String>,
    cooldown_corpus_sha: Option<String>,
    cooldown_ratio: Option<f64>,
    kd_teacher_sha: Option<String>,
    kd_cache_sha: Option<String>,
    kd_alpha: Option<f64>,
    kd_temp: Option<f64>,
    kd_entropy_gate: Option<f64>,
    qat: crate::qat::QatConfig,
}

impl Config {
    fn line(&self) -> String {
        let mut line = format!(
            "T4SADAMW1 corpus={} init={} seed={} steps={} batch={} seq={} lr={} wd={} beta1=0.9 beta2=0.95 eps=1e-8 clip=1 warmup=0.05 floor=0.1 eval_every={} eval_docs={}",
            self.corpus_sha, self.init, self.seed, self.steps, self.batch, self.seq, self.lr, self.wd, self.eval_every, self.eval_docs
        );
        // The stock line is unchanged so that earlier runs still resume.
        if self.shape != Shape::STOCK {
            write!(line, " shape={}", self.shape.label()).unwrap();
        }
        if self.replies {
            line.push_str(" loss=replies");
        }
        if let Some(weight) = self.prompt_weight {
            write!(line, " prompt_weight={weight}").unwrap();
        }
        if self.sampler == replay::SamplerKind::Feistel {
            line.push_str(" sampler=feistel");
        }
        if let Schedule::Wsd { decay_frac, decay_beta2 } = self.schedule {
            write!(line, " schedule=wsd decay_frac={decay_frac} decay_beta2={decay_beta2}").unwrap();
        }
        if let Some(ref state_sha) = self.decay_from {
            write!(line, " decay_from={state_sha}").unwrap();
        }
        if let (Some(cd_sha), Some(ratio)) = (&self.cooldown_corpus_sha, self.cooldown_ratio) {
            write!(line, " cooldown_corpus={cd_sha} cooldown_ratio={ratio}").unwrap();
        }
        if let Some(ref sha) = self.kd_teacher_sha {
            write!(
                line,
                " kd_teacher={sha} kd_alpha={} kd_temp={}",
                self.kd_alpha.unwrap(),
                self.kd_temp.unwrap()
            )
            .unwrap();
            if let Some(g) = self.kd_entropy_gate {
                write!(line, " kd_entropy_gate={g}").unwrap();
            }
        } else if let Some(ref sha) = self.kd_cache_sha {
            write!(
                line,
                " kd_cache={sha} kd_alpha={} kd_temp={}",
                self.kd_alpha.unwrap(),
                self.kd_temp.unwrap()
            )
            .unwrap();
            if let Some(g) = self.kd_entropy_gate {
                write!(line, " kd_entropy_gate={g}").unwrap();
            }
        }
        if self.qat.mode != crate::qat::QatMode::None {
            let [r, g, a] = self.qat.fractions.0;
            write!(
                line,
                " qat_mode={} qat_from={} qat_lr_mult={} qat_freeze_frac={} qat_graph={} qat_fraction_bits={r},{g},{a}",
                self.qat.mode.label(),
                self.qat.from_step,
                self.qat.lr_mult,
                self.qat.freeze_frac,
                crate::qat::EXPORT_VERSION
            )
            .unwrap();
        }
        line
    }

    fn cooldown_start_step(&self) -> usize {
        if self.decay_from.is_some() {
            return 0;
        }
        match self.schedule {
            Schedule::Wsd { decay_frac, .. } => {
                let decay_steps = ((self.steps as f64) * decay_frac).round().max(1.0) as usize;
                self.steps.saturating_sub(decay_steps)
            }
            Schedule::Cosine => self.steps,
        }
    }

    fn lr_and_beta2(&self, step: usize) -> (f64, f64) {
        schedule_lr_beta2(
            self.schedule,
            self.lr,
            self.steps,
            step,
            self.decay_from.is_some(),
        )
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn normal(&mut self) -> f64 {
        let u1 = ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
        let u2 = ((self.next() >> 11) as f64) / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// Document-aligned windows: (doc, start, len). Windows of at most `seq`
/// tokens overlap by one so every transition is scored exactly once.
fn add_window_count(count: usize, added: usize) -> Result<usize, String> {
    count.checked_add(added)
        .filter(|&total| u32::try_from(total).is_ok())
        .ok_or_else(|| "corpus exceeds the u32 window index limit".into())
}

fn windows_data(split: &CorpusData, seq: usize, docs: usize) -> Result<Vec<(u32, u32, u16)>, String> {
    let docs = split.doc_count().min(docs);
    let count = (0..docs).try_fold(0usize, |count, d| {
        add_window_count(count, (split.doc_len(d) - 1).div_ceil(seq - 1))
    })?;
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(|e| format!("reserve corpus windows: {e}"))?;
    for d in 0..docs {
        let n = split.doc_len(d);
        for s in (0..n - 1).step_by(seq - 1) {
            out.push((d as u32, s as u32, (n - s).min(seq) as u16));
        }
    }
    Ok(out)
}

fn windows(split: &Split, seq: usize, docs: usize) -> Result<Vec<(u32, u32, u16)>, String> {
    let docs = split.starts.len().min(docs);
    let count = (0..docs).try_fold(0usize, |count, d| {
        add_window_count(count, (split.doc(d).len() - 1).div_ceil(seq - 1))
    })?;
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(|e| format!("reserve corpus windows: {e}"))?;
    for d in 0..docs {
        let n = split.doc(d).len();
        for s in (0..n - 1).step_by(seq - 1) {
            out.push((d as u32, s as u32, (n - s).min(seq) as u16));
        }
    }
    Ok(out)
}

/// UTF-8 bytes each target token adds to decoded text, as the CLI's
/// decoder prints it: BOS and EOS add none, a byte piece adds one, and a
/// piece right after BOS drops its leading space.
fn piece_bytes(vocab: &[Vec<u8>], prev: u16, tok: u16) -> usize {
    if tok < 3 {
        return 0;
    }
    let p = &vocab[tok as usize];
    if p.len() == 6 && p.starts_with(b"<0x") && p.ends_with(b">") {
        return 1;
    }
    p.len() - usize::from(prev == 1 && p.starts_with(b" "))
}

/// Seeded random weights for `shape`: gains 1, matrices normal(0, 0.02).
pub(crate) fn init_scratch(shape: &Shape, seed: u64) -> Vec<Vec<f32>> {
    let mut rng = Rng(seed ^ 0x9e37_79b9_7f4a_7c15);
    let residual = 0.02 / (2.0 * shape.layers as f64).sqrt();
    shape.families()[..TRAINABLE_FAMILIES]
        .iter()
        .enumerate()
        .map(|(i, &(_, n))| {
            if !IS_MATRIX[i] {
                return vec![1.0; n];
            }
            // wo (5) and w2 (8) feed the residual stream, scaled as in llama2.c.
            let std = if i == 5 || i == 8 { residual } else { 0.02 };
            (0..n).map(|_| (rng.normal() * std) as f32).collect()
        })
        .collect()
}

struct State {
    step: usize,
    params: Vec<Vec<f32>>,
    m: Vec<Vec<f32>>,
    v: Vec<Vec<f32>>,
}

fn lock_run(dir: &Path) -> Result<File, String> {
    let path = dir.join("train.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    lock.try_lock().map_err(|e| format!("lock run {}: {e}", dir.display()))?;
    Ok(lock)
}

fn checkpoint_exists_with_bytes(path: &Path, expected: &[u8]) -> Result<bool, String> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("open checkpoint {}: {e}", path.display())),
    };
    let mismatch = || format!("checkpoint {} differs from the expected bytes", path.display());
    let expected_len = expected.len() as u64;
    if file
        .metadata()
        .map_err(|e| format!("stat checkpoint {}: {e}", path.display()))?
        .len()
        != expected_len
    {
        return Err(mismatch());
    }
    let mut actual = [0; 16 * 1024];
    for chunk in expected.chunks(actual.len()) {
        let actual = &mut actual[..chunk.len()];
        file.read_exact(actual).map_err(|e| format!("read checkpoint {}: {e}", path.display()))?;
        if actual != chunk {
            return Err(mismatch());
        }
    }
    Ok(true)
}

/// The run lock makes staging private to this writer. Unlink leftovers rather
/// than truncating them: a stopped publisher may have already linked the file.
fn clear_checkpoint_stage(stage: &Path) -> Result<(), String> {
    match fs::remove_file(stage) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("remove checkpoint stage {}: {e}", stage.display())),
    }
}

fn publish_checkpoint(path: &Path, expected: &[u8]) -> Result<(), String> {
    let stage = path.with_extension("bin.staging");
    if checkpoint_exists_with_bytes(path, expected)? {
        return clear_checkpoint_stage(&stage);
    }
    clear_checkpoint_stage(&stage)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stage)
        .map_err(|e| format!("create checkpoint stage {}: {e}", stage.display()))?;
    file.write_all(expected)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("sync checkpoint stage {}: {e}", stage.display()))?;
    drop(file);
    match fs::hard_link(&stage, path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists && checkpoint_exists_with_bytes(path, expected)? => {}
        Err(e) => return Err(format!("publish checkpoint {}: {e}", path.display())),
    }
    clear_checkpoint_stage(&stage)
}

fn checkpoint_name(step: usize) -> String {
    format!("step{step:07}.bin")
}

fn save_state(path: &Path, config: &str, s: &State) -> Result<String, String> {
    let mut raw = format!("{config}\nstep={}\n", s.step).into_bytes();
    for group in [&s.params, &s.m, &s.v] {
        for f in group {
            for x in f {
                raw.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    let digest = sha256_hex(&raw);
    raw.extend_from_slice(digest.as_bytes());
    let tmp = path.with_extension("tmp");
    clear_checkpoint_stage(&tmp)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)
        .map_err(|e| format!("create {}: {e}", tmp.display()))?;
    file.write_all(&raw)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|e| format!("publish {}: {e}", path.display()))?;
    Ok(digest)
}

/// Loads any verified `state.t4s` matching `shape`, regardless of its original
/// config line, for branching a cooldown run with `--decay-from STATE`.
fn load_branch_state(path: &Path, shape: &Shape) -> Result<(State, String), String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let (body, digest) = raw.split_at(raw.len().checked_sub(64).ok_or("state truncated")?);
    let actual = sha256_hex(body);
    if actual.as_bytes() != digest {
        return Err("branch state checksum mismatch".into());
    }
    let first = body.iter().position(|&b| b == b'\n').ok_or("state header")?;
    let rest = &body[first + 1..];
    let second = rest.iter().position(|&b| b == b'\n').ok_or("state step")?;
    let step: usize = std::str::from_utf8(&rest[..second])
        .ok()
        .and_then(|l| l.strip_prefix("step="))
        .and_then(|v| v.parse().ok())
        .ok_or("state step")?;
    let mut floats = rest[second + 1..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b));
    let families = shape.families();
    let mut group = || -> Vec<Vec<f32>> {
        families[..TRAINABLE_FAMILIES].iter().map(|&(_, n)| floats.by_ref().take(n).collect()).collect()
    };
    let (params, m, v) = (group(), group(), group());
    if !(rest.len() - second - 1).is_multiple_of(4)
        || floats.next().is_some()
        || v.iter().zip(&families).any(|(f, &(_, n))| f.len() != n)
    {
        return Err("branch state shape differs from target shape".into());
    }
    Ok((State { step, params, m, v }, actual))
}

fn load_state_with_digest(path: &Path, config: &str, shape: &Shape) -> Result<(State, String), String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let (body, digest) = raw.split_at(raw.len().checked_sub(64).ok_or("state truncated")?);
    let actual = sha256_hex(body);
    if actual.as_bytes() != digest {
        return Err("state checksum mismatch".into());
    }
    let first = body.iter().position(|&b| b == b'\n').ok_or("state header")?;
    if &body[..first] != config.as_bytes() {
        return Err(format!(
            "state was written for a different configuration:\n  {}\n  {config}",
            String::from_utf8_lossy(&body[..first])
        ));
    }
    let rest = &body[first + 1..];
    let second = rest.iter().position(|&b| b == b'\n').ok_or("state step")?;
    let step: usize = std::str::from_utf8(&rest[..second])
        .ok()
        .and_then(|l| l.strip_prefix("step="))
        .and_then(|v| v.parse().ok())
        .ok_or("state step")?;
    let mut floats = rest[second + 1..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b));
    let families = shape.families();
    let mut group = || -> Vec<Vec<f32>> {
        families[..TRAINABLE_FAMILIES].iter().map(|&(_, n)| floats.by_ref().take(n).collect()).collect()
    };
    let (params, m, v) = (group(), group(), group());
    if !(rest.len() - second - 1).is_multiple_of(4)
        || floats.next().is_some()
        || v.iter().zip(&families).any(|(f, &(_, n))| f.len() != n)
    {
        return Err("state size mismatch".into());
    }
    Ok((State { step, params, m, v }, actual))
}

fn upload(v: &[Vec<f32>], dev: &burn_tensor::Device) -> Vec<Tensor<1>> {
    v.iter().map(|f| Tensor::from_data(TensorData::new(f.clone(), [f.len()]), dev)).collect()
}

/// Per token of a split: is it a target the model's own turn scores?
fn split_mask(split: &Split, vocab: &[Vec<u8>]) -> Vec<bool> {
    let mut mask = vec![false; split.tokens.len()];
    for d in 0..split.starts.len() {
        let at = split.starts[d] as usize;
        let doc = split.doc(d);
        mask[at..at + doc.len()].copy_from_slice(&crate::assist::reply_mask(doc, vocab));
    }
    mask
}

enum TrainMask {
    Bitset(ReplyBitset),
    PromptWeighted(Vec<TurnTarget>, f64),
}

impl TrainMask {
    fn new(
        split: &CorpusData,
        dir: &Path,
        manifest: &[u8],
        has_replay: bool,
        vocab: &[Vec<u8>],
        config: &Config,
    ) -> Result<Option<Self>, String> {
        if let Some(weight) = config.prompt_weight {
            let mut targets = Vec::with_capacity(split.token_len());
            let mut doc_buf = Vec::new();
            for d in 0..split.doc_count() {
                split.read_doc(d, &mut doc_buf);
                targets.extend(crate::assist::turn_targets(&doc_buf, vocab));
            }
            Ok(Some(Self::PromptWeighted(targets, weight)))
        } else if config.replies {
            let bitset = if !has_replay
                && let Some(mask_sha) = manifest_mask_sha256(manifest, "train")
            {
                ReplyBitset::open_verified(&dir.join("train.mask"), split.token_len(), &mask_sha)?
            } else {
                ReplyBitset::from_split_vocab(split, vocab)
            };
            Ok(Some(Self::Bitset(bitset)))
        } else {
            Ok(None)
        }
    }
}

fn window_targets<'a>(mask: &'a [TurnTarget], split: &CorpusData, win: (u32, u32, u16)) -> &'a [TurnTarget] {
    let (d, s, l) = win;
    let g = split.doc_start(d as usize) as usize + s as usize;
    &mask[g + 1..g + l as usize]
}

/// The scored flags of one window's targets: target p + 1 of a window that
/// starts at token s of its document is token s + p + 1 of that document.
#[cfg(test)]
fn window_flags<'a, T>(mask: &'a [T], split: &Split, win: (u32, u32, u16)) -> &'a [T] {
    let (d, s, l) = win;
    let g = split.starts[d as usize] as usize + s as usize;
    &mask[g + 1..g + l as usize]
}

/// A dev score: nats, scored tokens and the decoded bytes of those tokens.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Scored {
    pub(crate) nats: f64,
    pub(crate) count: usize,
    pub(crate) bytes: usize,
}

impl Scored {
    pub(crate) fn validate(&self, label: &str) -> Result<(), String> {
        if self.count == 0 || self.bytes == 0 || !self.nats.is_finite() {
            return Err(format!("{label} dev score needs scored tokens, decoded bytes and finite loss"));
        }
        Ok(())
    }

    pub(crate) fn nats_per_token(&self) -> f64 {
        self.nats / self.count as f64
    }

    pub(crate) fn bits_per_byte(&self) -> f64 {
        self.nats / std::f64::consts::LN_2 / self.bytes as f64
    }
}

/// Tokens and decoded bytes of the targets of `window`; with flags, of the
/// flagged targets only.
fn window_size(vocab: &[Vec<u8>], window: &[u16], flags: Option<&[bool]>) -> (usize, usize) {
    let (mut count, mut bytes) = (0, 0);
    for (p, pair) in window.windows(2).enumerate() {
        if flags.is_none_or(|f| f[p]) {
            count += 1;
            bytes += piece_bytes(vocab, pair[0], pair[1]);
        }
    }
    (count, bytes)
}

/// Score windows of the dev split over every token and, when `mask` flags
/// the split's reply tokens, over those alone as well.
#[allow(clippy::too_many_arguments)]
fn evaluate_data(
    flat: &[Flat],
    shape: Shape,
    dev_split: &CorpusData,
    wins: &[(u32, u32, u16)],
    mask: Option<&ReplyBitset>,
    vocab: &[Vec<u8>],
    rows: usize,
    seq: usize,
    device: &burn_tensor::Device,
) -> (Scored, Option<Scored>) {
    // Score without building a graph: plain tensors on the base device.
    let inner: Vec<Flat> = flat.iter().map(|t| t.clone().inner()).collect();
    let infer = device.clone().without_autodiff();
    let rope = Rope::new(seq, &shape, &infer);
    let mut all = Scored::default();
    let mut replies = mask.map(|_| Scored::default());
    for chunk in wins.chunks(rows) {
        let mut data_u16: Vec<Vec<u16>> = Vec::with_capacity(chunk.len());
        let mut owned: Vec<Vec<usize>> = Vec::with_capacity(chunk.len());
        for &(d, s, l) in chunk {
            let mut u16_row = Vec::new();
            dev_split.read_window_u16(d as usize, s as usize, l as usize, &mut u16_row);
            owned.push(u16_row.iter().map(|&t| usize::from(t)).collect());
            data_u16.push(u16_row);
        }
        let refs: Vec<(&[usize], usize)> = owned.iter().map(|w| (w.as_slice(), 1)).collect();
        let b = batch(&refs, 1.0, &infer);
        let logits = model::forward(&Params::view(&inner, shape), b.tokens.clone(), &rope);
        if let (Some(mask), Some(r)) = (mask, replies.as_mut()) {
            let mut flag_vecs: Vec<Vec<bool>> = Vec::with_capacity(chunk.len());
            for &(d, s, l) in chunk {
                let mut fv = Vec::new();
                mask.read_window(
                    dev_split.doc_start(d as usize) as usize,
                    s as usize,
                    l as usize,
                    &mut fv,
                );
                flag_vecs.push(fv);
            }
            let masked: Vec<(&[usize], &[bool])> = owned
                .iter()
                .map(Vec::as_slice)
                .zip(flag_vecs.iter().map(Vec::as_slice))
                .collect();
            let (_, _, weights, _) = crate::masked_rows(&masked, 1.0);
            let n = weights.len();
            let weights = Tensor::from_data(TensorData::new(weights, [n]), &infer);
            r.nats += model::loss(logits.clone(), b.targets.clone(), weights).into_scalar::<f32>() as f64;
            for (w, f) in data_u16.iter().zip(&flag_vecs) {
                let (count, bytes) = window_size(vocab, w, Some(f));
                r.count += count;
                r.bytes += bytes;
            }
        }
        all.nats += model::loss(logits, b.targets, b.weights).into_scalar::<f32>() as f64;
        for w in &data_u16 {
            let (count, bytes) = window_size(vocab, w, None);
            all.count += count;
            all.bytes += bytes;
        }
    }
    (all, replies)
}

/// The file a run writes into: the parent's header and RoPE block, or for
/// `--init scratch --shape` a new header and generated RoPE block.
fn template(args: &[String], init: &str) -> Result<Checkpoint, String> {
    match (init, flag(args, "--shape")) {
        ("parent", Some(_)) => {
            Err("--shape applies only to --init scratch; --init parent keeps the parent's shape".into())
        }
        ("scratch", Some(text)) => {
            if flag(args, "--parent").is_some() {
                return Err("--parent and --shape conflict: a scratch run with --shape has no parent".into());
            }
            let context = match flag(args, "--context") {
                Some(v) => v.parse().map_err(|_| "invalid --context")?,
                None => 512,
            };
            Ok(Checkpoint::blank(Shape::parse(&text, context)?))
        }
        ("scratch" | "parent", None) => {
            if flag(args, "--context").is_some() {
                return Err("--context applies only with --shape".into());
            }
            crate::load_parent(args)
        }
        (other, _) => Err(format!("--init {other}: expected scratch or parent")),
    }
}

fn replies_requested(args: &[String]) -> Result<bool, String> {
    match flag(args, "--loss-on").as_deref() {
        None | Some("all") => Ok(false),
        Some("replies") => Ok(true),
        Some(other) => Err(format!("--loss-on {other}: expected all or replies")),
    }
}

fn parse_option<T: FromStr>(args: &[String], name: &str) -> Result<Option<T>, String> {
    let mut index = None;
    for (i, arg) in args.iter().enumerate() {
        if arg == name {
            if index.replace(i).is_some() {
                return Err(format!("specify {name} only once"));
            }
        } else if arg.strip_prefix(name).is_some_and(|suffix| suffix.starts_with('=')) {
            return Err(format!("use {name} VALUE"));
        }
    }
    index.map(|i| {
        args.get(i + 1).and_then(|arg| arg.parse().ok()).ok_or_else(|| format!("invalid {name}"))
    }).transpose()
}

// Historically cadence one selected a host f64 norm and all other
// cadences used the device tensor. Preserve untagged runs on resume.
fn clipping(args: &[String], cadence: usize) -> Result<(bool, Option<String>), String> {
    let mode = parse_option::<String>(args, "--clip-mode")?;
    let device = match mode.as_deref() {
        None => cadence > 1,
        Some("device") => true,
        Some("host") if cadence == 1 => false,
        Some("host") => return Err("--clip-mode host requires --readback-every 1".into()),
        _ => return Err("--clip-mode expects host or device".into()),
    };
    Ok((device, mode))
}

struct TrainNumbers {
    seed: u64,
    steps: usize,
    batch: usize,
    seq: usize,
    lr: f64,
    wd: f64,
    eval_every: usize,
    eval_docs: usize,
    pause: Option<usize>,
    checkpoint_every: Option<usize>,
}

fn train_numbers(args: &[String]) -> Result<TrainNumbers, String> {
    let positive = |name: &str, default: usize| -> Result<usize, String> {
        let value = parse_option(args, name)?.unwrap_or(default);
        if value == 0 {
            return Err(format!("{name} must be at least 1"));
        }
        Ok(value)
    };
    let steps = positive("--steps", 10_000)?;
    if i32::try_from(steps).is_err() {
        return Err(format!("--steps must be at most {} for AdamW bias correction", i32::MAX));
    }
    let (seq, eval_docs) = window_limits(args, 2000)?;
    let lr: f64 = parse_option(args, "--lr")?.unwrap_or(0.001);
    if !lr.is_finite() || lr <= 0.0 {
        return Err("--lr must be finite and positive".into());
    }
    let wd: f64 = parse_option(args, "--wd")?.unwrap_or(0.01);
    if !wd.is_finite() || wd < 0.0 {
        return Err("--wd must be finite and nonnegative".into());
    }
    let pause = parse_option(args, "--pause-after")?;
    let checkpoint_every = parse_option(args, "--checkpoint-every")?;
    if checkpoint_every == Some(0) {
        return Err("--checkpoint-every must be at least 1".into());
    }
    if pause.is_some_and(|step| step > steps) {
        return Err("--pause-after cannot exceed --steps".into());
    }
    Ok(TrainNumbers {
        seed: parse_option(args, "--seed")?.unwrap_or(1),
        steps,
        batch: positive("--batch", 256)?,
        seq,
        lr,
        wd,
        eval_every: positive("--eval-every", 1000)?,
        eval_docs,
        pause,
        checkpoint_every,
    })
}

struct HostBatch {
    tokens: Vec<i32>,
    targets: Vec<i32>,
    weights: Vec<f32>,
    rows: usize,
    seq: usize,
    scored: usize,
    window_spans: Vec<(usize, usize, usize)>,
}

impl HostBatch {
    fn into_device(self, dev: &burn_tensor::Device) -> (crate::Batch, usize, usize, Vec<(usize, usize, usize)>) {
        let n = self.rows * self.seq;
        let seq = self.seq;
        let b = crate::Batch {
            tokens: Tensor::from_data(TensorData::new(self.tokens, [self.rows, seq]), dev),
            targets: Tensor::from_data(TensorData::new(self.targets, [n]), dev),
            weights: Tensor::from_data(TensorData::new(self.weights, [n]), dev),
        };
        (b, self.scored, seq, self.window_spans)
    }
}

struct CooldownSource {
    train: CorpusData,
    windows: Vec<(u32, u32, u16)>,
    mask: Option<TrainMask>,
    ratio: f64,
    start_step: usize,
}

impl CooldownSource {
    fn row_count(&self, step: usize, batch: usize) -> usize {
        if step < self.start_step || self.ratio <= 0.0 {
            return 0;
        }
        ((batch as f64 * self.ratio).round() as usize).clamp(1, batch)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_host_batch_mixed(
    primary_indices: &[u32],
    train: &CorpusData,
    train_w: &[(u32, u32, u16)],
    scored_mask: &Option<TrainMask>,
    cooldown: Option<(&CooldownSource, &[u32])>,
    record_spans: bool,
    step: usize,
) -> Result<HostBatch, String> {
    let (cd_count, cd_src, cd_idx) = match cooldown {
        Some((src, idxs)) => {
            let n = src.row_count(step, primary_indices.len());
            (n, (n != 0).then_some(src), idxs)
        }
        _ => (0, None, &[][..]),
    };
    let prim_count = primary_indices.len() - cd_count;

    let mut rows: Vec<Vec<usize>> = Vec::with_capacity(primary_indices.len());
    let mut spans: Vec<(usize, usize, usize)> = if record_spans {
        Vec::with_capacity(primary_indices.len())
    } else {
        Vec::new()
    };
    for &w in &primary_indices[..prim_count] {
        let (d, s, l) = train_w[w as usize];
        let mut row = Vec::new();
        train.read_window_usize(d as usize, s as usize, l as usize, &mut row);
        rows.push(row);
        if record_spans {
            spans.push((train.doc_start(d as usize) as usize, s as usize, l as usize));
        }
    }
    if let Some(cd) = cd_src {
        for &w in &cd_idx[..cd_count] {
            let (d, s, l) = cd.windows[w as usize];
            let mut row = Vec::new();
            cd.train.read_window_usize(d as usize, s as usize, l as usize, &mut row);
            rows.push(row);
        }
    }
    let scored: usize = rows.iter().map(|r| r.len() - 1).sum();
    let row_count = rows.len();
    match scored_mask {
        None => {
            let t = rows.iter().map(|r| r.len() - 1).max().unwrap();
            let norm = 1.0 / scored as f32;
            let (mut tok, mut tgt, mut w) = (
                Vec::with_capacity(row_count * t),
                Vec::with_capacity(row_count * t),
                Vec::with_capacity(row_count * t),
            );
            for ids in &rows {
                for p in 0..t {
                    let ok = p + 1 < ids.len();
                    tok.push(*ids.get(p).unwrap_or(&0) as i32);
                    tgt.push(*ids.get(p + 1).unwrap_or(&0) as i32);
                    w.push(if ok { norm } else { 0.0 });
                }
            }
            Ok(HostBatch {
                tokens: tok,
                targets: tgt,
                weights: w,
                rows: row_count,
                seq: t,
                scored,
                window_spans: spans,
            })
        }
        Some(TrainMask::Bitset(mask)) => {
            let mut flag_vecs: Vec<Vec<bool>> = Vec::with_capacity(row_count);
            for &w in &primary_indices[..prim_count] {
                let (d, s, l) = train_w[w as usize];
                let mut fv = Vec::new();
                mask.read_window(
                    train.doc_start(d as usize) as usize,
                    s as usize,
                    l as usize,
                    &mut fv,
                );
                flag_vecs.push(fv);
            }
            if let Some(cd) = cd_src {
                let Some(TrainMask::Bitset(cd_mask)) = cd.mask.as_ref() else {
                    return Err("cooldown corpus missing reply bitset mask".into());
                };
                for &w in &cd_idx[..cd_count] {
                    let (d, s, l) = cd.windows[w as usize];
                    let mut fv = Vec::new();
                    cd_mask.read_window(
                        cd.train.doc_start(d as usize) as usize,
                        s as usize,
                        l as usize,
                        &mut fv,
                    );
                    flag_vecs.push(fv);
                }
            }
            let replies = flag_vecs
                .iter()
                .map(|f| f.iter().filter(|&&x| x).count())
                .sum::<usize>()
                .max(1);
            let refs: Vec<(&[usize], &[bool])> = rows
                .iter()
                .map(Vec::as_slice)
                .zip(flag_vecs.iter().map(Vec::as_slice))
                .collect();
            let (tok, tgt, w, t) = crate::masked_rows(&refs, 1.0 / replies as f32);
            Ok(HostBatch {
                tokens: tok,
                targets: tgt,
                weights: w,
                rows: row_count,
                seq: t,
                scored,
                window_spans: spans,
            })
        }
        Some(TrainMask::PromptWeighted(mask, weight)) => {
            let mut flags: Vec<&[TurnTarget]> = Vec::with_capacity(row_count);
            for &w in &primary_indices[..prim_count] {
                flags.push(window_targets(mask, train, train_w[w as usize]));
            }
            if let Some(cd) = cd_src {
                let Some(TrainMask::PromptWeighted(cd_mask, _)) = cd.mask.as_ref() else {
                    return Err("cooldown corpus missing prompt-weighted mask".into());
                };
                for &w in &cd_idx[..cd_count] {
                    flags.push(window_targets(cd_mask, &cd.train, cd.windows[w as usize]));
                }
            }
            let refs: Vec<_> = rows.iter().map(Vec::as_slice).zip(flags).collect();
            let t = refs.iter().map(|(ids, _)| ids.len() - 1).max().unwrap();
            let (tok, tgt, w) = objective::weighted_rows(&refs, *weight, t)
                .map_err(|e| format!("update {}: {e}", step + 1))?;
            Ok(HostBatch {
                tokens: tok,
                targets: tgt,
                weights: w,
                rows: row_count,
                seq: t,
                scored,
                window_spans: spans,
            })
        }
    }
}

enum KdMode {
    None,
    Online {
        teacher: Box<crate::distill::OnlineTeacher>,
        alpha: f64,
        temp: f64,
        entropy_gate: Option<f64>,
    },
    Cached {
        cache: crate::distill::MmapLogitCache,
        alpha: f64,
        temp: f64,
        entropy_gate: Option<f64>,
    },
}

fn compute_step_loss(
    logits: Tensor<2>,
    b: &crate::Batch,
    kd: &KdMode,
    window_spans: &[(usize, usize, usize)],
    seq_t: usize,
    dev: &burn_tensor::Device,
) -> Tensor<1> {
    match kd {
        KdMode::None => model::loss(logits, b.targets.clone(), b.weights.clone()),
        KdMode::Online {
            teacher,
            alpha,
            temp,
            entropy_gate,
        } => {
            let ce = model::loss(logits.clone(), b.targets.clone(), b.weights.clone());
            if *alpha == 0.0 {
                return ce;
            }
            let t_logits = teacher.detached_logits(&b.tokens, dev);
            let kl = crate::distill::online_forward_kl(
                logits,
                t_logits,
                b.weights.clone(),
                *temp,
                *entropy_gate,
            );
            ce * (1.0 - *alpha) + kl * *alpha
        }
        KdMode::Cached {
            cache,
            alpha,
            temp,
            entropy_gate,
        } => {
            let ce = model::loss(logits.clone(), b.targets.clone(), b.weights.clone());
            if *alpha == 0.0 {
                return ce;
            }
            let (pt, lpt) = cache.batch_tensors(window_spans, seq_t, *temp, dev);
            let kl = crate::distill::cached_forward_kl(
                logits,
                pt,
                lpt,
                b.weights.clone(),
                *temp,
                *entropy_gate,
            );
            ce * (1.0 - *alpha) + kl * *alpha
        }
    }
}

struct FlatOpt {
    flat: Flat,
    m: Tensor<1>,
    v: Tensor<1>,
    wd_mask: Tensor<1>,
}

enum OptState {
    Families {
        flat: Vec<Flat>,
        m: Vec<Tensor<1>>,
        v: Vec<Tensor<1>>,
    },
    FlatBuffer(Box<FlatOpt>),
}

impl OptState {
    fn new(
        use_flat: bool,
        state: &State,
        shape: &Shape,
        dev: &burn_tensor::Device,
        inner_dev: &burn_tensor::Device,
    ) -> Self {
        if use_flat {
            let total = shape.trainable();
            let p = Tensor::from_data(TensorData::new(model::pack_families(&state.params), [total]), dev)
                .require_grad();
            let m = Tensor::from_data(TensorData::new(model::pack_families(&state.m), [total]), inner_dev);
            let v = Tensor::from_data(TensorData::new(model::pack_families(&state.v), [total]), inner_dev);
            let wd_mask = model::wd_mask_for(shape, inner_dev);
            Self::FlatBuffer(Box::new(FlatOpt {
                flat: p,
                m,
                v,
                wd_mask,
            }))
        } else {
            Self::Families {
                flat: upload(&state.params, dev)
                    .into_iter()
                    .map(|t| t.require_grad())
                    .collect(),
                m: upload(&state.m, inner_dev),
                v: upload(&state.v, inner_dev),
            }
        }
    }

    fn download_into(&self, state: &mut State, shape: &Shape) {
        match self {
            Self::Families { flat, m, v } => {
                state.params = model::download(flat);
                state.m = model::download(m);
                state.v = model::download(v);
            }
            Self::FlatBuffer(fb) => {
                let p_raw = fb.flat.clone().into_data().try_to_vec::<f32>().unwrap();
                let m_raw = fb.m.clone().into_data().try_to_vec::<f32>().unwrap();
                let v_raw = fb.v.clone().into_data().try_to_vec::<f32>().unwrap();
                state.params = model::unpack_families(&p_raw, shape);
                state.m = model::unpack_families(&m_raw, shape);
                state.v = model::unpack_families(&v_raw, shape);
            }
        }
    }

    fn eval_families(&self, shape: &Shape) -> Vec<Flat> {
        match self {
            Self::Families { flat, .. } => flat.clone(),
            Self::FlatBuffer(fb) => {
                let mut at = 0usize;
                shape.families()[..TRAINABLE_FAMILIES]
                    .iter()
                    .map(|&(_, len)| {
                        let s = fb.flat.clone().slice(at..at + len);
                        at += len;
                        s
                    })
                    .collect()
            }
        }
    }
}

pub fn run(args: &[String]) -> Result<String, String> {
    train_with_vocab(args, || Ok(crate::corpus::tokenizer(args)?.vocab))
}

fn train_with_vocab(args: &[String], load_vocab: impl FnOnce() -> Result<Vec<Vec<u8>>, String>) -> Result<String, String> {
    train_until(args, load_vocab, |_| crate::termination::requested())
}

fn save_scales(path: &Path, scales: &crate::qat::StaticActScales) -> Result<(), String> {
    let mut raw = Vec::with_capacity(scales.shifts.len() + 1);
    raw.push(u8::from(scales.initialized));
    raw.extend(scales.shifts.iter().map(|&s| s as u8));
    let temp = path.with_extension("tmp");
    clear_checkpoint_stage(&temp)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)
        .map_err(|e| format!("create {}: {e}", temp.display()))?;
    file.write_all(&raw).and_then(|()| file.sync_all())
        .map_err(|e| format!("sync {}: {e}", temp.display()))?;
    drop(file);
    fs::rename(temp, path).map_err(|e| format!("publish {}: {e}", path.display()))
}

fn train_until(
    args: &[String],
    load_vocab: impl FnOnce() -> Result<Vec<Vec<u8>>, String>,
    stop_requested: impl Fn(usize) -> bool,
) -> Result<String, String> {
    let replies = replies_requested(args)?;
    let prompt_weight = objective::prompt_weight(args, replies)?;
    let numbers = train_numbers(args)?;
    let readback_every = parse_option::<usize>(args, "--readback-every")?.unwrap_or(1);
    if readback_every == 0 {
        return Err("--readback-every must be at least 1".into());
    }
    let (device_clip, explicit_clip) = clipping(args, readback_every)?;
    let prefetch = parse_option::<usize>(args, "--prefetch")?.unwrap_or(0);
    let use_flat_opt = match flag(args, "--opt-layout").as_deref() {
        None | Some("families") => false,
        Some("flat") => true,
        Some(other) => return Err(format!("--opt-layout {other}: expected families or flat")),
    };
    let sampler_kind = match flag(args, "--sampler").as_deref() {
        None | Some("legacy") => replay::SamplerKind::Legacy,
        Some("feistel") => replay::SamplerKind::Feistel,
        Some(other) => return Err(format!("--sampler {other}: expected legacy or feistel")),
    };
    let schedule = match flag(args, "--schedule").as_deref() {
        None | Some("cosine") => {
            if flag(args, "--decay-frac").is_some() || flag(args, "--decay-beta2").is_some() {
                return Err("--decay-frac and --decay-beta2 apply only with --schedule wsd".into());
            }
            Schedule::Cosine
        }
        Some("wsd") => {
            let decay_frac = parse_option::<f64>(args, "--decay-frac")?.unwrap_or(0.2);
            let decay_beta2 = parse_option::<f64>(args, "--decay-beta2")?.unwrap_or(0.99);
            if !decay_frac.is_finite() || decay_frac <= 0.0 || decay_frac > 1.0 {
                return Err("--decay-frac must be in (0, 1]".into());
            }
            if !decay_beta2.is_finite() || decay_beta2 <= 0.0 || decay_beta2 >= 1.0 {
                return Err("--decay-beta2 must be in (0, 1)".into());
            }
            Schedule::Wsd { decay_frac, decay_beta2 }
        }
        Some(other) => return Err(format!("--schedule {other}: expected cosine or wsd")),
    };
    let loader_memory = match flag(args, "--corpus-loader").as_deref() {
        None | Some("mmap") => false,
        Some("memory") => true,
        Some(other) => return Err(format!("--corpus-loader {other}: expected mmap or memory")),
    };
    let corpus = PathBuf::from(flag(args, "--corpus").ok_or("missing --corpus directory")?);
    let manifest = std::fs::read(corpus.join("manifest.tsv")).map_err(|e| format!("corpus manifest: {e}"))?;
    let init = flag(args, "--init").unwrap_or("scratch".into());
    let template = template(args, &init)?;
    let shape = template.shape;
    let decay_from_state = match flag(args, "--decay-from") {
        Some(path) => {
            if !matches!(schedule, Schedule::Wsd { .. }) {
                return Err("--decay-from requires --schedule wsd".into());
            }
            Some(load_branch_state(Path::new(&path), &shape)?)
        }
        None => None,
    };
    let cooldown_corpus_path = flag(args, "--cooldown-corpus").map(PathBuf::from);
    let cooldown_ratio_opt = parse_option::<f64>(args, "--cooldown-ratio")?;
    let (cooldown_manifest, cooldown_corpus_sha, cooldown_ratio) = match (&cooldown_corpus_path, cooldown_ratio_opt) {
        (None, None) => (None, None, None),
        (None, Some(_)) => return Err("--cooldown-ratio requires --cooldown-corpus DIR".into()),
        (Some(cd_dir), ratio_opt) => {
            if !matches!(schedule, Schedule::Wsd { .. }) {
                return Err("--cooldown-corpus requires --schedule wsd".into());
            }
            let ratio = ratio_opt.unwrap_or(0.5);
            if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
                return Err("--cooldown-ratio must be in [0.0, 1.0]".into());
            }
            let cd_man = fs::read(cd_dir.join("manifest.tsv"))
                .map_err(|e| format!("cooldown corpus manifest: {e}"))?;
            let cd_sha = sha256_hex(&cd_man);
            (Some(cd_man), Some(cd_sha), Some(ratio))
        }
    };
    let teacher_ckpt_path = flag(args, "--teacher-ckpt").map(PathBuf::from);
    let kd_cache_path = flag(args, "--kd-cache").map(PathBuf::from);
    if teacher_ckpt_path.is_some() && kd_cache_path.is_some() {
        return Err("specify either --teacher-ckpt or --kd-cache, not both".into());
    }
    let kd_alpha_opt = parse_option::<f64>(args, "--kd-alpha")?;
    let kd_temp_opt = parse_option::<f64>(args, "--kd-temp")?;
    let kd_entropy_gate = parse_option::<f64>(args, "--kd-entropy-gate")?;
    let (kd_teacher_sha, kd_cache_sha, kd_alpha, kd_temp) =
        if let Some(ref tp) = teacher_ckpt_path {
            let alpha = kd_alpha_opt.unwrap_or(0.5);
            let temp = kd_temp_opt.unwrap_or(1.0);
            if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
                return Err("--kd-alpha must be in [0.0, 1.0]".into());
            }
            if !temp.is_finite() || temp <= 0.0 {
                return Err("--kd-temp must be positive".into());
            }
            if let Some(g) = kd_entropy_gate
                && (!g.is_finite() || g <= 0.0)
            {
                return Err("--kd-entropy-gate must be positive".into());
            }
            let raw = fs::read(tp).map_err(|e| format!("read teacher {}: {e}", tp.display()))?;
            (Some(sha256_hex(&raw)), None, Some(alpha), Some(temp))
        } else if let Some(ref cp) = kd_cache_path {
            if cooldown_corpus_path.is_some() {
                return Err("--kd-cache cannot be combined with --cooldown-corpus".into());
            }
            let alpha = kd_alpha_opt.unwrap_or(0.5);
            let temp = kd_temp_opt.unwrap_or(1.0);
            if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
                return Err("--kd-alpha must be in [0.0, 1.0]".into());
            }
            if !temp.is_finite() || temp <= 0.0 {
                return Err("--kd-temp must be positive".into());
            }
            if let Some(g) = kd_entropy_gate
                && (!g.is_finite() || g <= 0.0)
            {
                return Err("--kd-entropy-gate must be positive".into());
            }
            let cache_probe = crate::distill::MmapLogitCache::open_verified(
                cp,
                Some(&sha256_hex(&manifest)),
                None,
            )?;
            (None, Some(cache_probe.file_sha256), Some(alpha), Some(temp))
        } else {
            if kd_alpha_opt.is_some() || kd_temp_opt.is_some() || kd_entropy_gate.is_some() {
                return Err("--kd-alpha, --kd-temp, and --kd-entropy-gate require --teacher-ckpt or --kd-cache".into());
            }
            (None, None, None, None)
        };
    let qat_mode = match flag(args, "--qat-mode").as_deref() {
        None | Some("none") => crate::qat::QatMode::None,
        Some(s) => crate::qat::QatMode::parse(s)?,
    };
    let qat_from_opt = parse_option::<usize>(args, "--qat-from")?;
    let qat_lr_mult_opt = parse_option::<f64>(args, "--qat-lr-mult")?;
    let qat_freeze_opt = parse_option::<f64>(args, "--qat-freeze-frac")?;
    let qat_bits = parse_option::<crate::qat::Fractions>(args, "--qat-fraction-bits")?;
    let qat_cfg = if qat_mode == crate::qat::QatMode::None {
        if qat_from_opt.is_some() || qat_lr_mult_opt.is_some() || qat_freeze_opt.is_some() || qat_bits.is_some() {
            return Err("--qat-from, --qat-lr-mult, --qat-freeze-frac and --qat-fraction-bits require --qat-mode".into());
        }
        crate::qat::QatConfig {
            mode: crate::qat::QatMode::None,
            fractions: crate::qat::Fractions::STOCK,
            from_step: 0,
            lr_mult: 1.0,
            freeze_frac: 0.15,
        }
    } else {
        let from_step = qat_from_opt.unwrap_or(0);
        if from_step > numbers.steps {
            return Err("--qat-from cannot exceed --steps".into());
        }
        let lr_mult = qat_lr_mult_opt.unwrap_or(1.0);
        if !lr_mult.is_finite() || lr_mult <= 0.0 {
            return Err("--qat-lr-mult must be finite and positive".into());
        }
        let freeze_frac = qat_freeze_opt.unwrap_or(0.15);
        if !freeze_frac.is_finite() || !(0.0..=1.0).contains(&freeze_frac) {
            return Err("--qat-freeze-frac must be in [0.0, 1.0]".into());
        }
        crate::qat::QatConfig {
            mode: qat_mode,
            fractions: qat_bits.unwrap_or_else(|| crate::qat::Fractions::calibrated(shape)),
            from_step,
            lr_mult,
            freeze_frac,
        }
    };
    let config = Config {
        corpus_sha: sha256_hex(&manifest),
        corpus,
        init,
        shape,
        seed: numbers.seed,
        steps: numbers.steps,
        batch: numbers.batch,
        seq: numbers.seq,
        lr: numbers.lr,
        wd: numbers.wd,
        eval_every: numbers.eval_every,
        eval_docs: numbers.eval_docs,
        replies,
        prompt_weight,
        sampler: sampler_kind,
        schedule,
        decay_from: decay_from_state.as_ref().map(|(_, sha)| sha.clone()),
        cooldown_corpus_sha,
        cooldown_ratio,
        kd_teacher_sha,
        kd_cache_sha,
        kd_alpha,
        kd_temp,
        kd_entropy_gate,
        qat: qat_cfg,
    };
    if !(2..=shape.context).contains(&config.seq) {
        return Err(format!("--seq must be 2 to {} (the model context)", shape.context));
    }
    let mut line = config.line();
    if let Some(mode) = explicit_clip {
        write!(line, " clip_mode={mode} readback_every={readback_every}").unwrap();
    }
    let run_dir = PathBuf::from(flag(args, "--run").ok_or("missing --run directory")?);
    std::fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
    let _run_lock = lock_run(&run_dir)?;
    let state_path = run_dir.join("state.t4s");
    let vocab = &load_vocab()?;
    let has_replay = flag(args, "--replay-corpus").is_some() || flag(args, "--replay-rows").is_some();
    if has_replay && kd_cache_path.is_some() {
        return Err("--kd-cache cannot be combined with --replay-corpus".into());
    }
    let (train, dev_split, primary_docs, replay_rows) = if loader_memory || has_replay {
        let mut train_mem = Split::read_with_manifest(&config.corpus, "train", &manifest)?;
        let dev_mem = Split::read_with_manifest(&config.corpus, "dev", &manifest)?;
        let primary_docs = train_mem.starts.len();
        let replay_rows = replay::append(args, &config, &template, &mut train_mem, &dev_mem, &mut line)?;
        (CorpusData::Memory(train_mem), CorpusData::Memory(dev_mem), primary_docs, replay_rows)
    } else {
        let train_map = MmapSplit::open_verified(&config.corpus, "train", &manifest, EXPECTED_SHA256)?;
        let dev_map = MmapSplit::open_verified(&config.corpus, "dev", &manifest, EXPECTED_SHA256)?;
        let primary_docs = train_map.doc_count();
        (CorpusData::Mapped(train_map), CorpusData::Mapped(dev_map), primary_docs, 0)
    };
    let train_w = windows_data(&train, config.seq, usize::MAX)?;
    let dev_w = windows_data(&dev_split, config.seq, config.eval_docs)?;
    if train_w.is_empty() || dev_w.is_empty() {
        return Err("empty corpus split".into());
    }
    let (cooldown_src, mut cooldown_sampler) = if let (Some(cd_dir), Some(cd_man), Some(ratio)) =
        (&cooldown_corpus_path, &cooldown_manifest, config.cooldown_ratio)
    {
        let cd_train = if loader_memory {
            CorpusData::Memory(Split::read_with_manifest(cd_dir, "train", cd_man)?)
        } else {
            CorpusData::Mapped(MmapSplit::open_verified(cd_dir, "train", cd_man, EXPECTED_SHA256)?)
        };
        let cd_w = windows_data(&cd_train, config.seq, usize::MAX)?;
        if cd_w.is_empty() {
            return Err("empty cooldown corpus split".into());
        }
        let cd_mask = TrainMask::new(&cd_train, cd_dir, cd_man, false, vocab, &config)?;
        let cd_sampler = replay::Sampler::new_with_kind(
            cd_w.len(),
            cd_w.len(),
            config.batch,
            0,
            config.seed ^ 0xc001_da7a_5eed_1234,
            config.sampler,
        )?;
        (
            Some(CooldownSource {
                train: cd_train,
                windows: cd_w,
                mask: cd_mask,
                ratio,
                start_step: config.cooldown_start_step(),
            }),
            Some(cd_sampler),
        )
    } else {
        (None, None)
    };
    let primary_windows = train_w.partition_point(|w| (w.0 as usize) < primary_docs);
    let mut sampler = replay::Sampler::new_with_kind(
        primary_windows,
        train_w.len(),
        config.batch,
        replay_rows,
        config.seed,
        config.sampler,
    )?;
    // Per target token: scored or not. Without --loss-on replies every target counts.
    let scored_mask = TrainMask::new(&train, &config.corpus, &manifest, replay_rows > 0, vocab, &config)?;
    let dev_mask: Option<ReplyBitset> = if config.replies {
        Some(if let Some(mask_sha) = manifest_mask_sha256(&manifest, "dev") {
            ReplyBitset::open_verified(&config.corpus.join("dev.mask"), dev_split.token_len(), &mask_sha)?
        } else {
            ReplyBitset::from_split_vocab(&dev_split, vocab)
        })
    } else {
        None
    };
    let backend = flag(args, "--backend").unwrap_or(crate::default_backend().into());
    let config_path = run_dir.join("config.txt");
    if config_path.try_exists().map_err(|e| e.to_string())?
        && fs::read_to_string(&config_path).map_err(|e| e.to_string())?.trim_end() != line
    {
        return Err("run directory belongs to a different configuration".into());
    }
    let log_path = run_dir.join("log.tsv");
    let journal = journal::Journal::new(&run_dir);
    journal.recover(&line, &template, config.steps, config.eval_every)?;
    let (mut state, mut previous) = if state_path.try_exists().map_err(|e| e.to_string())? {
        let (state, digest) = load_state_with_digest(&state_path, &line, &shape)?;
        if state.step > 0 && (state.step == config.steps || state.step.checked_rem(config.eval_every) == Some(0)) {
            let checkpoint = run_dir.join(checkpoint_name(state.step));
            if checkpoint
                .try_exists()
                .map_err(|e| format!("check {}: {e}", checkpoint.display()))?
            {
                checkpoint_exists_with_bytes(&checkpoint, &template.with_families(&state.params)?)?;
            }
        }
        (state, Some(digest))
    } else {
        if run_dir.join("run.json").try_exists().map_err(|e| e.to_string())?
            || (log_path.try_exists().map_err(|e| e.to_string())?
                && fs::read(&log_path).map_err(|e| e.to_string())?
                    != format!("{}\n", log_header(config.replies)).as_bytes())
        {
            return Err("found evaluation artifacts without resumable state, use a fresh run directory".into());
        }
        let init_state = if let Some((mut branched, _)) = decay_from_state {
            branched.step = 0;
            branched
        } else {
            let params = match config.init.as_str() {
                "scratch" => init_scratch(&shape, config.seed),
                _ => template.families(),
            };
            let zeros: Vec<Vec<f32>> = params.iter().map(|f| vec![0.0; f.len()]).collect();
            State { step: 0, params, m: zeros.clone(), v: zeros }
        };
        if !config_path.try_exists().map_err(|e| e.to_string())? {
            let mut config_file = OpenOptions::new().write(true).create_new(true).open(&config_path)
                .map_err(|e| format!("open run config: {e}"))?;
            writeln!(config_file, "{line}").and_then(|()| config_file.sync_all())
                .map_err(|e| format!("sync run config: {e}"))?;
        }
        (init_state, None)
    };
    let header = log_header(config.replies);
    if !log_path.exists() {
        if state.step >= config.eval_every || state.step == config.steps {
            return Err("optimizer state already reached an evaluation but log.tsv is missing".into());
        }
        let mut log = OpenOptions::new().write(true).create_new(true).open(&log_path)
            .map_err(|e| format!("create evaluation log: {e}"))?;
        writeln!(log, "{header}").and_then(|()| log.sync_all())
            .map_err(|e| format!("sync evaluation log header: {e}"))?;
    }
    journal.validate_progress(&header, state.step, config.steps, config.eval_every)?;
    if state.step == config.steps {
        crate::runs::confirm_complete(&run_dir)?;
        return Ok(format!("{line}\ncompleted and verified at update {}", state.step));
    }
    let dev = device(&backend)?;
    let kd_mode = if let Some(ref tp) = teacher_ckpt_path {
        KdMode::Online {
            teacher: Box::new(crate::distill::OnlineTeacher::load(tp, config.seq, &dev)?),
            alpha: config.kd_alpha.unwrap(),
            temp: config.kd_temp.unwrap(),
            entropy_gate: config.kd_entropy_gate,
        }
    } else if let Some(ref cp) = kd_cache_path {
        KdMode::Cached {
            cache: crate::distill::MmapLogitCache::open_verified(
                cp,
                Some(&config.corpus_sha),
                Some(train.token_len()),
            )?,
            alpha: config.kd_alpha.unwrap(),
            temp: config.kd_temp.unwrap(),
            entropy_gate: config.kd_entropy_gate,
        }
    } else {
        KdMode::None
    };
    let record_spans = matches!(kd_mode, KdMode::Cached { .. });
    let parent_sha256 = (config.init == "parent").then(|| sha256_hex(&template.raw));
    let inner_dev = dev.clone().without_autodiff();
    let mut opt = OptState::new(use_flat_opt, &state, &shape, &dev, &inner_dev);
    let rope = Rope::new(config.seq, &shape, &dev);
    let qat_luts = (config.qat.mode != crate::qat::QatMode::None).then(|| crate::qat::RomLuts::build(&shape));
    let scales_path = run_dir.join("qat-scales.bin");
    let mut qat_scales = if config.qat.mode == crate::qat::QatMode::Int8Static {
        if scales_path.try_exists().map_err(|e| e.to_string())? {
            let raw = fs::read(&scales_path).map_err(|e| format!("read qat-scales.bin: {e}"))?;
            if raw.len() != shape.layers * 7 + 2 {
                return Err("corrupt qat-scales.bin length".into());
            }
            Some(crate::qat::StaticActScales {
                initialized: raw[0] != 0,
                shifts: raw[1..].iter().map(|&b| b as i8).collect(),
            })
        } else {
            Some(crate::qat::StaticActScales::new(shape.layers))
        }
    } else {
        None
    };
    let mut last_qat_model: Option<crate::qat::QuantizedModel> = None;
    let mut qat_clamps = crate::qat::ClampCounts::default();
    let mut qat_steps_run = 0usize;
    let (mut acc_loss, mut acc_steps) = (0.0, 0usize);
    let mut seen = sampler.transitions_before(
        state.step,
        &train_w,
        cooldown_src.as_ref().zip(cooldown_sampler.as_mut()),
    )?;
    let segment_start_step = state.step;
    let mut segment_tokens = 0u64;
    let segment_clock = Instant::now();
    let mut clock = Instant::now();
    let mut window_tokens = 0usize;
    let mut summary = String::new();
    let mut dev_loss_acc: Option<Tensor<1>> = None;
    let mut dev_sq_acc: Option<Tensor<1>> = None;
    let mut pending_dev_steps = 0usize;
    // --pause-after N stops after update N and saves resumable state.
    let pause = numbers.pause;
    let stop_at = pause.unwrap_or(config.steps).min(config.steps);
    let start_step = state.step;
    let train_ref = &train;
    let train_w_ref = &train_w;
    let scored_mask_ref = &scored_mask;
    let cooldown_ref = cooldown_src.as_ref();
    let paused_msg: Option<String> = std::thread::scope(|scope| -> Result<Option<String>, String> {
        let (mut prefetch_rx, mut sync_samplers) = if prefetch > 0 && start_step < stop_at {
            let (tx, rx) = std::sync::mpsc::sync_channel::<Result<HostBatch, String>>(prefetch);
            let mut pf_sampler = sampler;
            let mut pf_cd_sampler = cooldown_sampler;
            scope.spawn(move || {
                for s in start_step..stop_at {
                    let indices = pf_sampler.indices(s);
                    let cd_pair = match (cooldown_ref, pf_cd_sampler.as_mut()) {
                        (Some(src), Some(cs)) => Some((src, cs.indices(s))),
                        _ => None,
                    };
                    let hb = build_host_batch_mixed(
                        indices,
                        train_ref,
                        train_w_ref,
                        scored_mask_ref,
                        cd_pair,
                        record_spans,
                        s,
                    );
                    if tx.send(hb).is_err() {
                        break;
                    }
                }
            });
            (Some(rx), None)
        } else {
            (None, Some((sampler, cooldown_sampler)))
        };

        while state.step < config.steps {
            let stopping = stop_requested(state.step);
            let pausing = stopping || pause == Some(state.step);
            // Evaluations already sync a complete snapshot. A periodic save
            // updates only resumable state and never inserts a dev score.
            let periodic = state.step > start_step
                && !state.step.is_multiple_of(config.eval_every)
                && numbers.checkpoint_every.is_some_and(|n| state.step.is_multiple_of(n));
            if pausing || periodic {
                if let (Some(l_t), Some(s_t)) = (dev_loss_acc.take(), dev_sq_acc.take()) {
                    let both = Tensor::cat(vec![l_t, s_t], 0).into_data().iter::<f32>().collect::<Vec<_>>();
                    if !both[0].is_finite() || !both[1].is_finite() {
                        return Err(format!("nonfinite loss or gradient before checkpoint at step {}", state.step));
                    }
                    acc_loss += both[0] as f64;
                    acc_steps += pending_dev_steps;
                    pending_dev_steps = 0;
                }
                opt.download_into(&mut state, &shape);
                previous = Some(save_state(&state_path, &line, &state)?);
                if let Some(ref sc) = qat_scales {
                    save_scales(&scales_path, sc)?;
                }
                journal::sync_dir(&run_dir)?;
            }
            if pausing {
                crate::runs::record_segment(
                    &run_dir,
                    segment_start_step,
                    state.step,
                    segment_tokens,
                    segment_clock.elapsed().as_secs_f64(),
                    &backend,
                    parent_sha256.as_deref(),
                    "paused",
                )?;
                let reason = if stopping { "SIGTERM, " } else { "" };
                return Ok(Some(format!("{reason}paused after update {}; state saved", state.step)));
            }
            let step = state.step;
            let host_batch = if let Some(ref rx) = prefetch_rx {
                rx.recv().map_err(|_| format!("prefetch worker ended before step {step}"))??
            } else {
                let (s, cd_s) = sync_samplers.as_mut().unwrap();
                let indices = s.indices(step);
                let cd_pair = match (cooldown_ref, cd_s.as_mut()) {
                    (Some(src), Some(cs)) => Some((src, cs.indices(step))),
                    _ => None,
                };
                build_host_batch_mixed(
                    indices,
                    train_ref,
                    train_w_ref,
                    scored_mask_ref,
                    cd_pair,
                    record_spans,
                    step,
                )?
            };
            let qat_active = config.qat.is_active(step);
            let host_tokens = qat_active.then(|| host_batch.tokens.clone());
            let (b, scored, seq_t, window_spans) = host_batch.into_device(&dev);
            let (base_lr, beta2) = config.lr_and_beta2(step);
            let lr = if qat_active { base_lr * config.qat.lr_mult } else { base_lr };
            let t = (step + 1) as i32;
            let (c1, c2) = (1.0 - 0.9f64.powi(t), 1.0 - beta2.powi(t));
            let eval_next = (step + 1) % config.eval_every == 0 || step + 1 == config.steps;

            let (loss_inner, sq) = match opt {
                OptState::Families { flat, mut m, mut v } => {
                    let logits = if qat_active {
                        let (ste, qm, int_out) = crate::qat::forward_ste(
                            &flat,
                            shape,
                            b.tokens.clone(),
                            host_tokens.as_deref().unwrap(),
                            &rope,
                            qat_luts.as_ref().unwrap(),
                            config.qat.mode,
                            config.qat.fractions,
                            qat_scales.as_mut(),
                            config.qat.is_scale_frozen(step, config.steps),
                            &dev,
                        )?;
                        if step == config.qat.from_step || eval_next {
                            let mm = crate::qat::count_q9_mismatches(&ste, &int_out.logits_q9)?;
                            if mm != 0 {
                                return Err(format!("QAT zero-mismatch violation at step {step}: {mm} mismatches"));
                            }
                        }
                        qat_clamps.add(int_out.clamps);
                        qat_steps_run += 1;
                        last_qat_model = Some(qm);
                        ste
                    } else {
                        model::forward(&Params::view(&flat, shape), b.tokens.clone(), &rope)
                    };
                    let loss = compute_step_loss(logits, &b, &kd_mode, &window_spans, seq_t, &dev);
                    let grads = loss.backward();
                    let g: Vec<Tensor<1>> = flat.iter().map(|p| p.grad(&grads).unwrap()).collect();
                    let sq = g.iter().map(|x| x.clone().powf_scalar(2.0).sum()).reduce(|a, b| a + b).unwrap();
                    let mut next = Vec::with_capacity(TRAINABLE_FAMILIES);
                    let li = loss.inner();
                    if !device_clip {
                        let both = Tensor::cat(vec![li.clone(), sq.clone()], 0)
                            .into_data()
                            .iter::<f32>()
                            .collect::<Vec<_>>();
                        let (loss_value, norm) = (both[0] as f64, (both[1] as f64).sqrt());
                        if !loss_value.is_finite() || !norm.is_finite() {
                            return Err(format!("nonfinite loss or gradient at step {step}"));
                        }
                        let clip = 1.0 / norm.max(1.0);
                        for (i, ((p, g), (mi, vi))) in flat
                            .into_iter()
                            .zip(g)
                            .zip(m.iter_mut().zip(v.iter_mut()))
                            .enumerate()
                        {
                            let g = g * clip;
                            *mi = mi.clone() * 0.9 + g.clone() * 0.1;
                            *vi = vi.clone() * beta2 + g.clone() * g * (1.0 - beta2);
                            let update = (mi.clone() / c1) / ((vi.clone() / c2).sqrt() + 1e-8);
                            let mut p = p.inner();
                            if IS_MATRIX[i] {
                                p = p.clone() - p * (lr * config.wd);
                            }
                            next.push(Tensor::from_inner(p - update * lr).require_grad());
                        }
                        acc_loss += loss_value;
                        acc_steps += 1;
                    } else {
                        let clip_dev = sq.clone().sqrt().clamp_min(1.0).recip();
                        for (i, ((p, g), (mi, vi))) in flat
                            .into_iter()
                            .zip(g)
                            .zip(m.iter_mut().zip(v.iter_mut()))
                            .enumerate()
                        {
                            let g = g * clip_dev.clone();
                            *mi = mi.clone() * 0.9 + g.clone() * 0.1;
                            *vi = vi.clone() * beta2 + g.clone() * g * (1.0 - beta2);
                            let update = (mi.clone() / c1) / ((vi.clone() / c2).sqrt() + 1e-8);
                            let mut p = p.inner();
                            if IS_MATRIX[i] {
                                p = p.clone() - p * (lr * config.wd);
                            }
                            next.push(Tensor::from_inner(p - update * lr).require_grad());
                        }
                    }
                    opt = OptState::Families { flat: next, m, v };
                    (li, sq)
                }
                OptState::FlatBuffer(mut fb) => {
                    // Single flat parameter buffer AdamW (#125): ~6 tensor ops total per step.
                    let logits = if qat_active {
                        let mut at = 0usize;
                        let views: Vec<Flat> = shape.families()[..TRAINABLE_FAMILIES]
                            .iter()
                            .map(|&(_, len)| {
                                let s = fb.flat.clone().slice(at..at + len);
                                at += len;
                                s
                            })
                            .collect();
                        let (ste, qm, int_out) = crate::qat::forward_ste(
                            &views,
                            shape,
                            b.tokens.clone(),
                            host_tokens.as_deref().unwrap(),
                            &rope,
                            qat_luts.as_ref().unwrap(),
                            config.qat.mode,
                            config.qat.fractions,
                            qat_scales.as_mut(),
                            config.qat.is_scale_frozen(step, config.steps),
                            &dev,
                        )?;
                        if step == config.qat.from_step || eval_next {
                            let mm = crate::qat::count_q9_mismatches(&ste, &int_out.logits_q9)?;
                            if mm != 0 {
                                return Err(format!("QAT zero-mismatch violation at step {step}: {mm} mismatches"));
                            }
                        }
                        qat_clamps.add(int_out.clamps);
                        qat_steps_run += 1;
                        last_qat_model = Some(qm);
                        ste
                    } else {
                        model::forward(&Params::view_packed(&fb.flat, shape), b.tokens.clone(), &rope)
                    };
                    let loss = compute_step_loss(logits, &b, &kd_mode, &window_spans, seq_t, &dev);
                    let grads = loss.backward();
                    let g = fb.flat.grad(&grads).unwrap();
                    let sq = g.clone().powf_scalar(2.0).sum();
                    let li = loss.inner();
                    let next_flat = if !device_clip {
                        let both = Tensor::cat(vec![li.clone(), sq.clone()], 0)
                            .into_data()
                            .iter::<f32>()
                            .collect::<Vec<_>>();
                        let (loss_value, norm) = (both[0] as f64, (both[1] as f64).sqrt());
                        if !loss_value.is_finite() || !norm.is_finite() {
                            return Err(format!("nonfinite loss or gradient at step {step}"));
                        }
                        let g = g * (1.0 / norm.max(1.0));
                        fb.m = fb.m * 0.9 + g.clone() * 0.1;
                        fb.v = fb.v * beta2 + g.clone() * g * (1.0 - beta2);
                        let update = (fb.m.clone() / c1) / ((fb.v.clone() / c2).sqrt() + 1e-8);
                        let p = fb.flat.inner();
                        let p = p.clone() - p * fb.wd_mask.clone() * (lr * config.wd);
                        acc_loss += loss_value;
                        acc_steps += 1;
                        Tensor::from_inner(p - update * lr).require_grad()
                    } else {
                        let clip_dev = sq.clone().sqrt().clamp_min(1.0).recip();
                        let g = g * clip_dev;
                        fb.m = fb.m * 0.9 + g.clone() * 0.1;
                        fb.v = fb.v * beta2 + g.clone() * g * (1.0 - beta2);
                        let update = (fb.m.clone() / c1) / ((fb.v.clone() / c2).sqrt() + 1e-8);
                        let p = fb.flat.inner();
                        let p = p.clone() - p * fb.wd_mask.clone() * (lr * config.wd);
                        Tensor::from_inner(p - update * lr).require_grad()
                    };
                    fb.flat = next_flat;
                    opt = OptState::FlatBuffer(fb);
                    (li, sq)
                }
            };
            if device_clip {
                dev_loss_acc = Some(match dev_loss_acc {
                    Some(a) => a + loss_inner,
                    None => loss_inner,
                });
                dev_sq_acc = Some(match dev_sq_acc {
                    Some(a) => a + sq,
                    None => sq,
                });
                pending_dev_steps += 1;
            }
            state.step += 1;
            seen = seen.checked_add(scored as u64).ok_or("training transition count overflow")?;
            segment_tokens = segment_tokens
                .checked_add(scored as u64)
                .ok_or("segment transition count overflow")?;
            window_tokens += scored;
            let eval_due = state.step % config.eval_every == 0 || state.step == config.steps;
            if pending_dev_steps > 0 && (pending_dev_steps >= readback_every || eval_due) {
                let (l_t, s_t) = (dev_loss_acc.take().unwrap(), dev_sq_acc.take().unwrap());
                let both = Tensor::cat(vec![l_t, s_t], 0).into_data().iter::<f32>().collect::<Vec<_>>();
                if !both[0].is_finite() || !both[1].is_finite() {
                    return Err(format!("nonfinite loss or gradient by step {}", state.step));
                }
                acc_loss += both[0] as f64;
                acc_steps += pending_dev_steps;
                pending_dev_steps = 0;
            }
            if eval_due {
                let eval_flat = opt.eval_families(&shape);
                let (all, replies) = evaluate_data(
                    &eval_flat,
                    shape,
                    &dev_split,
                    &dev_w,
                    dev_mask.as_ref(),
                    vocab,
                    config.batch,
                    config.seq,
                    &dev,
                );
                all.validate("all-token")?;
                if let Some(reply) = replies {
                    reply.validate("reply-only")?;
                }
                let secs = clock.elapsed().as_secs_f64();
                let rate = window_tokens as f64 / secs;
                opt.download_into(&mut state, &shape);
                let bin = template.with_families(&state.params)?;
                let name = checkpoint_name(state.step);
                let mut row = format!(
                    "{}\t{lr:.6}\t{:.5}\t{:.5}\t{:.5}\t{seen}\t{secs:.1}\t{rate:.0}\t{name} {}",
                    state.step,
                    acc_loss / acc_steps as f64,
                    all.nats_per_token(),
                    all.bits_per_byte(),
                    sha256_hex(&bin)
                );
                // A reply-only run appends its dev score on reply tokens alone.
                if let Some(r) = replies {
                    write!(row, "\t{:.5}\t{:.5}", r.nats_per_token(), r.bits_per_byte()).unwrap();
                }
                if let Some(ref qm) = last_qat_model {
                    let receipt = qat_eval::publish(
                        qm, qat_luts.as_ref().unwrap(), &dev_split, &dev_w, dev_mask.as_ref(),
                        vocab, &run_dir, state.step,
                    )?;
                    println!("{receipt}");
                }
                previous = Some(journal.commit(&line, &state, previous.as_deref(), &bin, &row)?);
                if let Some(ref sc) = qat_scales {
                    save_scales(&scales_path, sc)?;
                    journal::sync_dir(&run_dir)?;
                }
                println!("{row}");
                summary = row;
                acc_loss = 0.0;
                acc_steps = 0;
                window_tokens = 0;
                clock = Instant::now();
            }
        }
        let _ = prefetch_rx.take();
        Ok(None)
    })?;
    if let Some(msg) = paused_msg {
        return Ok(msg);
    }
    crate::runs::record_segment(
        &run_dir,
        segment_start_step,
        state.step,
        segment_tokens,
        segment_clock.elapsed().as_secs_f64(),
        &backend,
        parent_sha256.as_deref(),
        "completed",
    )?;
    crate::runs::finish(&run_dir, &backend, &manifest, parent_sha256.as_deref())?;
    let mut out = format!("{line}\n{} train windows, {} dev windows\n", train_w.len(), dev_w.len());
    writeln!(out, "last: {summary}").unwrap();
    if qat_steps_run > 0 {
        let acc24 = last_qat_model.as_ref().is_some_and(crate::qat::QuantizedModel::fits_acc24);
        writeln!(
            out,
            "qat: mode={} steps={qat_steps_run} mismatches=0 acc24={acc24} clamps=[res={},norm={},other={}]",
            config.qat.mode.label(),
            qat_clamps.residual,
            qat_clamps.norm,
            qat_clamps.other
        )
        .unwrap();
    }
    Ok(out)
}

/// The log header. A reply-only run has two more columns at the end; the
/// first nine never change, so readers of earlier logs still work.
fn log_header(replies: bool) -> String {
    let base = "step\tlr\ttrain_nats\tdev_nats\tdev_bpb\ttokens\tseconds\ttokens_per_s\tcheckpoint";
    if replies { format!("{base}\tdev_reply_nats\tdev_reply_bpb") } else { base.to_string() }
}

/// `score --corpus DIR --models a.bin b.bin ... [--seq 256] [--eval-docs N]
/// [--backend cpu] [--loss-on replies]`: float dev-split bits per byte for
/// any checkpoints on one corpus, the same metric `train` logs, so a parent
/// and its students compare on identical windows. With `--loss-on replies`
/// each line also gives the score on reply tokens alone (the model's own
/// turns), independent of the prompt weight used in training. The optional
/// frozen ternary probe is diagnostic. Deployment needs CLI and core replay.
pub fn score(args: &[String]) -> Result<String, String> {
    if objective::has_prompt_weight(args) {
        return Err("--prompt-weight is a train option; score reports unweighted dev metrics".into());
    }
    let replies = replies_requested(args)?;
    let (seq, docs) = window_limits(args, usize::MAX)?;
    let backend = flag(args, "--backend").unwrap_or(crate::default_backend().into());
    let dev = device(&backend)?;
    let corpus = PathBuf::from(flag(args, "--corpus").ok_or("missing --corpus directory")?);
    let models: Vec<&String> = args.iter().skip_while(|a| *a != "--models").skip(1).take_while(|a| !a.starts_with("--")).collect();
    if models.is_empty() {
        return Err("--models <checkpoint>... is required".into());
    }
    let probe = args.iter().any(|arg| arg == "--ternary-ablation");
    let expected = parse_option::<String>(args, "--model-sha256")?;
    if probe && expected.is_none() {
        return Err("--ternary-ablation needs --model-sha256".into());
    }
    if expected.is_some() && models.len() != 1 {
        return Err("--model-sha256 requires exactly one checkpoint".into());
    }
    let tok = crate::corpus::tokenizer(args)?;
    let dev_split = Split::read(&corpus, "dev")?;
    let wins = windows(&dev_split, seq, docs)?;
    if wins.is_empty() {
        return Err("no dev windows to score".into());
    }
    let mask = replies.then(|| ReplyBitset::from_bools(&split_mask(&dev_split, &tok.vocab)));
    let data = CorpusData::Memory(dev_split);
    let mut out = format!("corpus {} dev windows {} seq {seq} backend {backend}\n", corpus.display(), wins.len());
    for path in models {
        let (ckpt, sha) = scoring_checkpoint(Path::new(path), expected.as_deref())?;
        if seq > ckpt.shape.context {
            return Err(format!("{path}: --seq {seq} exceeds the model context {}", ckpt.shape.context));
        }
        let master = ckpt.families();
        let flat = model::upload(&master, &dev).into_iter().map(|t| t.require_grad()).collect::<Vec<_>>();
        let (all, replies) =
            evaluate_data(&flat, ckpt.shape, &data, &wins, mask.as_ref(), &tok.vocab, 64, seq, &dev);
        all.validate("all-token")?;
        write!(out, "{path}\tsha256 {sha}\tnats/token {:.5}\tfloat BPB {:.5}", all.nats_per_token(), all.bits_per_byte())
            .unwrap();
        if let Some(r) = replies {
            r.validate("reply-only")?;
            write!(
                out,
                "\treply tokens {}\treply nats/token {:.5}\treply float BPB {:.5}",
                r.count,
                r.nats_per_token(),
                r.bits_per_byte()
            )
            .unwrap();
        }
        out.push('\n');
        if probe {
            out.push_str(&qat_eval::ternary_ablation(ckpt.shape, &master, &data, &wins, mask.as_ref(), &tok.vocab)?);
        }
    }
    Ok(out)
}

fn scoring_checkpoint(path: &Path, expected: Option<&str>) -> Result<(Checkpoint, String), String> {
    let mut raw = Vec::new();
    let file = File::open(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    // Cap the new digest-pinned study at 32M f32 words including the header.
    let limit = if expected.is_some() { 128 * 1024 * 1024 } else { u64::MAX - 1 };
    file.take(limit + 1).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    if raw.len() as u64 > limit {
        return Err("pinned scoring checkpoint exceeds 128 MiB".into());
    }
    let sha = sha256_hex(&raw);
    if expected.is_some_and(|digest| !digest.eq_ignore_ascii_case(&sha)) {
        return Err(format!("wrong model SHA-256 for {}", path.display()));
    }
    let model = Checkpoint::parse(raw)?;
    if expected.is_some() && model.floats().iter().any(|v| !v.is_finite()) {
        return Err("non-finite scoring checkpoint".into());
    }
    Ok((model, sha))
}

fn window_limits(args: &[String], default_docs: usize) -> Result<(usize, usize), String> {
    let seq = parse_option(args, "--seq")?.unwrap_or(256);
    if !(2..=usize::from(u16::MAX)).contains(&seq) {
        return Err(format!("--seq must be 2 to {}", u16::MAX));
    }
    let docs = parse_option(args, "--eval-docs")?.unwrap_or(default_docs);
    if docs == 0 {
        return Err("--eval-docs must be at least 1".into());
    }
    Ok((seq, docs))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(super) struct TempRun(pub(super) PathBuf);

    impl TempRun {
        pub(super) fn new() -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("tokens4snes-checkpoint-{}-{unique}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempRun {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn run_lock_rejects_another_writer_until_release() {
        let dir = TempRun::new();
        let writer = lock_run(&dir.0).unwrap();
        assert!(lock_run(&dir.0).is_err());
        drop(writer);
        assert!(lock_run(&dir.0).is_ok());
    }

    #[test]
    fn existing_checkpoint_must_match_in_full() {
        let dir = TempRun::new();
        let _writer = lock_run(&dir.0).unwrap();
        let checkpoint = dir.0.join(checkpoint_name(1));
        let expected = b"complete checkpoint";
        for existing in [
            b"complete".as_slice(),
            b"incorrect checkpoint".as_slice(),
            b"COMPLETE checkpoint".as_slice(),
        ] {
            fs::write(&checkpoint, existing).unwrap();
            let error = publish_checkpoint(&checkpoint, expected).unwrap_err();
            assert!(error.contains("differs"), "{error}");
            assert_eq!(fs::read(&checkpoint).unwrap(), existing);
        }
        fs::write(&checkpoint, expected).unwrap();
        publish_checkpoint(&checkpoint, expected).unwrap();
    }

    #[test]
    fn publication_recovers_both_unlinked_and_linked_stages() {
        let dir = TempRun::new();
        let _writer = lock_run(&dir.0).unwrap();
        let checkpoint = dir.0.join(checkpoint_name(1));
        let stage = checkpoint.with_extension("bin.staging");
        let expected = b"complete checkpoint";
        // A stopped write left an incomplete stage with no public name.
        fs::write(&stage, b"partial").unwrap();
        publish_checkpoint(&checkpoint, expected).unwrap();
        assert_eq!(fs::read(&checkpoint).unwrap(), expected);
        assert!(!stage.exists());

        // A stop after linking may leave both names pointing to the same bytes.
        fs::hard_link(&checkpoint, &stage).unwrap();
        publish_checkpoint(&checkpoint, expected).unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(&checkpoint).unwrap(), expected);
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parent_init_refuses_a_shape() {
        let a = args(&["train", "--init", "parent", "--shape", "128,344,6,8,2"]);
        let err = template(&a, "parent").err().unwrap();
        assert!(err.contains("--shape"), "{err}");
    }

    #[test]
    fn scratch_shape_builds_a_new_template() {
        let a = args(&["train", "--init", "scratch", "--shape", "128,344,6,8,2", "--context", "256"]);
        let t = template(&a, "scratch").unwrap();
        assert_eq!(t.shape.header(), [128, 344, 6, 8, 2, 512, 256]);
        let a = args(&["train", "--init", "scratch", "--shape", "128,344,6,8,2"]);
        assert_eq!(template(&a, "scratch").unwrap().shape.context, 512);
        let a = args(&["train", "--init", "scratch", "--shape", "128,344,6,8,2", "--parent", "x.bin"]);
        assert!(template(&a, "scratch").is_err());
        let a = args(&["train", "--init", "parent", "--context", "256"]);
        assert!(template(&a, "parent").is_err());
    }

    #[test]
    fn scratch_init_is_seeded_and_sized_by_shape() {
        let s = Shape::parse("32,64,2,4,2", 64).unwrap();
        let a = init_scratch(&s, 7);
        assert_eq!(a, init_scratch(&s, 7));
        assert_ne!(a, init_scratch(&s, 8));
        let sizes: Vec<usize> = a.iter().map(Vec::len).collect();
        let want: Vec<usize> = s.families()[..TRAINABLE_FAMILIES].iter().map(|f| f.1).collect();
        assert_eq!(sizes, want);
    }

    #[test]
    fn stock_config_line_is_unchanged() {
        let mut c = Config {
            corpus: PathBuf::new(),
            corpus_sha: "x".into(),
            init: "parent".into(),
            shape: Shape::STOCK,
            seed: 1,
            steps: 20,
            batch: 8,
            seq: 64,
            lr: 0.001,
            wd: 0.01,
            eval_every: 20,
            eval_docs: 2000,
            replies: false,
            prompt_weight: None,
            sampler: replay::SamplerKind::Legacy,
            schedule: Schedule::Cosine,
            decay_from: None,
            cooldown_corpus_sha: None,
            cooldown_ratio: None,
            kd_teacher_sha: None,
            kd_cache_sha: None,
            kd_alpha: None,
            kd_temp: None,
            kd_entropy_gate: None,
            qat: crate::qat::QatConfig {
                mode: crate::qat::QatMode::None,
                fractions: crate::qat::Fractions::STOCK,
                from_step: 0,
                lr_mult: 1.0,
                freeze_frac: 0.15,
            },
        };
        assert!(!c.line().contains("shape=") && !c.line().contains("loss="));
        c.shape = Shape::parse("128,344,6,8,2", 512).unwrap();
        assert!(c.line().ends_with(" shape=128,344,6,8,2,512,512"));
        c.replies = true;
        assert!(c.line().ends_with(" shape=128,344,6,8,2,512,512 loss=replies"));
        c.prompt_weight = Some(0.0);
        assert!(c.line().ends_with(" loss=replies prompt_weight=0"));
        c.prompt_weight = Some(0.3);
        assert!(c.line().ends_with(" loss=replies prompt_weight=0.3"));
    }

    /// The first nine log columns never change; a reply-only run appends two.
    #[test]
    fn reply_runs_append_their_dev_columns() {
        let base = "step\tlr\ttrain_nats\tdev_nats\tdev_bpb\ttokens\tseconds\ttokens_per_s\tcheckpoint";
        assert_eq!(log_header(false), base);
        assert_eq!(log_header(true), format!("{base}\tdev_reply_nats\tdev_reply_bpb"));
    }

    #[test]
    fn weighted_targets_keep_runtime_results_out_across_windows() {
        use TurnTarget::{Masked, Prompt, Reply};
        let vocab: Vec<Vec<u8>> = [
            b"".as_slice(),
            b"",
            b"",
            b" System: Brief\n",
            b"User: Price?\n",
            b"Call: price()\n",
            b"Result: 5\n",
            b"runtime continuation\n",
            b"Bot: Five.",
            b"Call: crossing()\nResult: hidden\n",
        ]
        .iter()
        .map(|piece| piece.to_vec())
        .collect();
        let tokens = vec![1, 3, 4, 5, 6, 7, 8, 2, 1, 4, 9, 8, 2];
        let split = Split { tokens, starts: vec![0, 8], bytes: vec![0, 0] };
        let roles: Vec<_> = (0..2).flat_map(|d| crate::assist::turn_targets(split.doc(d), &vocab)).collect();
        assert_eq!(roles, [Masked, Prompt, Prompt, Reply, Masked, Masked, Reply, Reply, Masked, Prompt, Masked, Reply, Reply]);
        let scored: Vec<_> = windows(&split, 3, 2).unwrap().iter().flat_map(|&w| window_flags(&roles, &split, w)).copied().collect();
        assert_eq!(scored, [Prompt, Prompt, Reply, Masked, Masked, Reply, Reply, Prompt, Masked, Reply, Reply]);
        assert_eq!(crate::assist::turn_targets(&[1, 6, 7, 2], &vocab), [Masked; 4]);
        assert_eq!(window_size(&vocab, split.doc(0), None).0, 7);
        let dev = split_mask(&split, &vocab);
        assert_eq!(window_size(&vocab, split.doc(0), Some(window_flags(&dev, &split, (0, 0, 8)))).0, 3);
    }

    #[test]
    fn score_rejects_invalid_windows_and_undefined_dev_metrics() {
        assert_eq!(window_limits(&args(&["score"]), usize::MAX).unwrap(), (256, usize::MAX));
        assert_eq!(window_limits(&args(&["score", "--seq", "2", "--eval-docs", "1"]), usize::MAX).unwrap(), (2, 1));
        for flags in [&["--seq", "0"][..], &["--seq", "1"], &["--seq", "65536"], &["--seq"], &["--eval-docs", "0"], &["--eval-docs", "bad"]] {
            assert!(window_limits(&args(flags), usize::MAX).is_err(), "{flags:?}");
        }
        assert!(score(&args(&["score", "--prompt-weight", "0.3"])).unwrap_err().contains("train option"));
        assert!(Scored::default().validate("all-token").is_err());
        assert!(Scored { nats: 1.0, count: 1, bytes: 0 }.validate("reply-only").is_err());
        assert!(Scored { nats: f64::NAN, count: 1, bytes: 1 }.validate("all-token").is_err());
        assert!(Scored { nats: 1.0, count: 1, bytes: 1 }.validate("reply-only").is_ok());
    }

    #[test]
    fn train_validates_numbers_before_opening_corpus() {
        for (name, value) in [
            ("--seed", "1.5"),
            ("--seed", "-1"),
            ("--seed", "18446744073709551616"),
            ("--steps", "0"),
            ("--steps", "1.5"),
            ("--steps", "2147483648"),
            ("--batch", "0"),
            ("--seq", "1"),
            ("--seq", "65536"),
            ("--lr", "NaN"),
            ("--lr", "inf"),
            ("--lr", "0"),
            ("--wd", "-0.1"),
            ("--wd", "inf"),
            ("--eval-every", "0"),
            ("--checkpoint-every", "0"),
            ("--eval-docs", "0"),
            ("--pause-after", "10001"),
        ] {
            let error = run(&args(&["train", name, value])).unwrap_err();
            assert!(error.contains(name), "{name} {value}: {error}");
        }
        for flags in [&["--steps"][..], &["--steps=3"], &["--steps", "1", "--steps", "2"]] {
            assert!(run(&args(flags)).unwrap_err().contains("--steps"), "{flags:?}");
        }
        let numbers = train_numbers(&args(&[
            "--seed", "18446744073709551615", "--seq", "65535", "--steps", "2147483647",
            "--pause-after", "0", "--wd", "0",
        ])).unwrap();
        assert_eq!(numbers.seed, u64::MAX);
        assert_eq!(numbers.seq, usize::from(u16::MAX));
        assert_eq!(numbers.steps, i32::MAX as usize);
        assert_eq!(numbers.pause, Some(0));
        assert_eq!(numbers.wd, 0.0);
    }

    #[test]
    fn window_count_fits_shuffle_index() {
        let max = u32::MAX as usize;
        assert_eq!(add_window_count(max - 1, 1), Ok(max));
        assert!(add_window_count(max, 1).is_err());
        assert!(add_window_count(usize::MAX, 1).is_err());
    }

    /// Review item 8: the whole reply-only path without a model file or a
    /// backend. Documents go through the encoder, the reply mask, the
    /// training windows, the per-window flags and the batch rows; every
    /// scored target must be a reply token of its document, every reply
    /// token must be scored exactly once, and padding is never scored.
    #[test]
    fn masked_batches_score_exactly_the_reply_tokens() {
        let tok = crate::assist::tests::synthetic();
        let docs = [
            "User: hi\nBot: hello there, the hall is in the hat.",
            "System: Be brief.\nUser: add 2 and 3\nCall: add(a=2, b=3)\nResult: 5\nBot: It is 5.\nUser: thanks\nBot: Any time.",
            "Plain text with no turns is scored in full.",
            "User: is this the end?\nBot: Yes.",
        ];
        let (mut tokens, mut starts, mut bytes) = (Vec::new(), Vec::new(), Vec::new());
        for d in docs {
            starts.push(tokens.len() as u64);
            tokens.extend(tok.encode(d, true, true));
            bytes.push(d.len() as u32);
        }
        let split = Split { tokens, starts, bytes };
        let mask = split_mask(&split, &tok.vocab);
        assert_eq!(mask.len(), split.tokens.len());
        for seq in [5, 16, 64] {
            let wins = windows(&split, seq, usize::MAX).unwrap();
            // Per token of the split: how many times it was a scored target.
            let mut times = vec![0u32; split.tokens.len()];
            for chunk in wins.chunks(3) {
                let owned: Vec<Vec<usize>> = chunk
                    .iter()
                    .map(|&(d, s, l)| split.doc(d as usize)[s as usize..s as usize + l as usize].iter().map(|&t| t as usize).collect())
                    .collect();
                let flags: Vec<&[bool]> = chunk.iter().map(|&w| window_flags(&mask, &split, w)).collect();
                let rows: Vec<(&[usize], &[bool])> = owned.iter().map(Vec::as_slice).zip(flags.iter().copied()).collect();
                let (inputs, targets, weights, t) = crate::masked_rows(&rows, 0.5);
                assert_eq!((inputs.len(), targets.len(), weights.len()), (rows.len() * t, rows.len() * t, rows.len() * t));
                for (r, &(d, s, l)) in chunk.iter().enumerate() {
                    let at = split.starts[d as usize] as usize + s as usize;
                    assert_eq!(flags[r].len(), l as usize - 1);
                    for p in 0..t {
                        let (x, y, w) = (inputs[r * t + p], targets[r * t + p], weights[r * t + p]);
                        if p + 1 < l as usize {
                            assert_eq!(x, split.tokens[at + p] as i32);
                            assert_eq!(y, split.tokens[at + p + 1] as i32, "the target is the next token");
                            assert_eq!(w > 0.0, mask[at + p + 1], "a target is scored when it is a reply token");
                            assert!(w == 0.0 || w == 0.5);
                            times[at + p + 1] += (w > 0.0) as u32;
                        } else {
                            assert_eq!((y, w), (0, 0.0), "padding is never scored");
                        }
                    }
                }
            }
            for (i, &n) in times.iter().enumerate() {
                let first = split.starts.contains(&(i as u64));
                assert_eq!(n, (mask[i] && !first) as u32, "seq {seq} token {i}");
            }
        }
        // The flags are not all one value: conversations mask their prompts,
        // plain text keeps everything after BOS.
        let scored = |d: usize| {
            let at = split.starts[d] as usize;
            mask[at..at + split.doc(d).len()].iter().filter(|&&m| m).count()
        };
        assert!(scored(0) > 0 && scored(0) < split.doc(0).len() - 1);
        assert_eq!(scored(2), split.doc(2).len());
        // Sizes: flagged targets only, and their bytes are the reply text.
        let doc = split.doc(3);
        let (count, bytes) = window_size(&tok.vocab, doc, Some(window_flags(&mask, &split, (3, 0, doc.len() as u16))));
        assert_eq!(bytes, "Bot: Yes.".len());
        assert!(count < doc.len() - 1);
        let (all, all_bytes) = window_size(&tok.vocab, doc, None);
        assert_eq!((all, all_bytes), (doc.len() - 1, docs[3].len()));
    }

    pub(crate) fn write_tiny_corpus(dir: &Path, tok: &crate::tok::Tokenizer) {
        let train_docs = [
            "User: hi\nBot: hello there by the pier.",
            "User: check lamp\nBot: The brass lamp is lit.",
            "User: ring bell\nBot: Two bells rang across the cove.",
            "User: check tide\nBot: Low tide arrives at dawn.",
            "User: open gate\nBot: The north gate is open.",
            "User: pack map\nBot: Packed beside the oil tin.",
        ];
        let dev_docs = [
            "User: where is key\nBot: On the upper shelf.",
            "User: how is wind\nBot: Steady breeze from east.",
        ];
        let mut manifest = String::from("split\ttok_sha256\tidx_sha256\ttokens\tdocs\n");
        let mut mask_lines = String::new();
        for (name, docs) in [("train", &train_docs[..]), ("dev", &dev_docs[..]), ("test", &[][..])] {
            let mut tokens = Vec::new();
            let mut starts = Vec::new();
            let mut bytes = Vec::new();
            let mut flags = Vec::new();
            for &d in docs {
                starts.push(tokens.len() as u64);
                let ids = tok.encode(d, true, true);
                flags.extend(crate::assist::reply_mask(&ids, &tok.vocab));
                tokens.extend(ids);
                bytes.push(d.len() as u32);
            }
            let raw_tok: Vec<u8> = tokens.iter().flat_map(|t| t.to_le_bytes()).collect();
            let mut raw_idx = Vec::new();
            for (&s, &b) in starts.iter().zip(&bytes) {
                raw_idx.extend_from_slice(&s.to_le_bytes());
                raw_idx.extend_from_slice(&b.to_le_bytes());
            }
            let bitset = ReplyBitset::from_bools(&flags);
            let raw_mask = bitset.as_bytes();
            fs::write(dir.join(format!("{name}.tok")), &raw_tok).unwrap();
            fs::write(dir.join(format!("{name}.idx")), &raw_idx).unwrap();
            fs::write(dir.join(format!("{name}.mask")), raw_mask).unwrap();
            writeln!(
                manifest,
                "{name}\t{}\t{}\t{}\t{}",
                sha256_hex(&raw_tok),
                sha256_hex(&raw_idx),
                tokens.len(),
                starts.len()
            )
            .unwrap();
            writeln!(mask_lines, "mask_sha256.{name}\t{}", sha256_hex(raw_mask)).unwrap();
        }
        writeln!(manifest, "\ntokenizer\t{EXPECTED_SHA256}\n{}", mask_lines.trim_end()).unwrap();
        writeln!(manifest, "\nsource\tfixture\nrevision\t1\nlicense\tCC0\nteacher\tnone\nteacher_license\tn/a\nrole\ttest").unwrap();
        fs::write(dir.join("manifest.tsv"), manifest).unwrap();
    }

    #[test]
    fn periodic_checkpoint_and_interrupted_cpu_resume() {
        // Signal disposition is process-wide. Only install it in a fresh
        // single-test child, never in a parallel test runner.
        #[cfg(target_os = "linux")]
        if std::env::var_os("T4S_SIGTERM_TEST_CHILD").is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "train::tests::periodic_checkpoint_and_interrupted_cpu_resume", "--nocapture"])
                .env("T4S_SIGTERM_TEST_CHILD", "1")
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            assert!(String::from_utf8_lossy(&result.stdout).contains("SIGTERM resume verified"));
            return;
        }
        let root = TempRun::new();
        let tok = crate::assist::tests::synthetic();
        let corpus = root.0.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        write_tiny_corpus(&corpus, &tok);
        let full = root.0.join("full");
        let split = root.0.join("split");
        let argv = |run: &Path| {
            let mut args = "train --backend cpu --init scratch --shape 4,8,1,2,1 --context 16 --seed 7 --steps 8 --batch 2 --seq 8 --eval-every 4 --eval-docs 2 --prefetch 2 --readback-every 3"
                .split_whitespace().map(str::to_owned).collect::<Vec<_>>();
            args.extend(["--corpus".into(), corpus.display().to_string(), "--run".into(), run.display().to_string()]);
            args
        };
        let vocab = || Ok(tok.vocab.clone());
        train_with_vocab(&argv(&full), vocab).unwrap();
        let mut args = argv(&split);
        args.extend(["--checkpoint-every".into(), "2".into()]);
        #[cfg(target_os = "linux")]
        crate::termination::install().unwrap();
        let message = train_until(&args, vocab, |step| {
            if step != 3 {
                return false;
            }
            let state = fs::read(split.join("state.t4s")).unwrap();
            assert!(state.split(|&b| b == b'\n').nth(1) == Some(b"step=2".as_slice()));
            #[cfg(target_os = "linux")]
            {
                // SAFETY: send only to this isolated process after installing
                // its atomic handler. No other test shares this disposition.
                assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
                assert!(crate::termination::requested());
            }
            true
        }).unwrap();
        assert!(message.contains("paused after update 3"));
        assert_eq!(fs::read_to_string(split.join("log.tsv")).unwrap().lines().count(), 1);
        // Simulate a new invocation with no outstanding termination request.
        train_until(&args, vocab, |_| false).unwrap();
        for name in ["step0000004.bin", "step0000008.bin", "state.t4s"] {
            assert_eq!(fs::read(full.join(name)).unwrap(), fs::read(split.join(name)).unwrap(), "{name}");
        }
        assert_eq!(fs::read_to_string(split.join("log.tsv")).unwrap().lines().count(), 3);
        assert_eq!(evaluation_counts(&full), evaluation_counts(&split));
        #[cfg(target_os = "linux")]
        println!("SIGTERM resume verified");
    }

    fn evaluation_counts(run: &Path) -> Vec<u64> {
        fs::read_to_string(run.join("log.tsv")).unwrap().lines().skip(1)
            .map(|row| row.split('\t').nth(5).unwrap().parse().unwrap()).collect()
    }

    #[test]
    fn frozen_ternary_probe_checks_model_and_scores_the_same_targets() {
        let root = TempRun::new();
        let tok = crate::assist::tests::synthetic();
        write_tiny_corpus(&root.0, &tok);
        let shape = Shape::parse("8,16,2,2,1", 16).unwrap();
        let mut raw = Checkpoint::blank(shape).with_families(&init_scratch(&shape, 2)).unwrap();
        let file = root.0.join("master.bin");
        fs::write(&file, &raw).unwrap();
        assert!(scoring_checkpoint(&file, Some("wrong")).is_err());
        let (ckpt, _) = scoring_checkpoint(&file, Some(&sha256_hex(&raw))).unwrap();
        let split = Split::read(&root.0, "dev").unwrap();
        let mask = ReplyBitset::from_bools(&split_mask(&split, &tok.vocab));
        let wins = windows(&split, 8, 2).unwrap();
        let count: usize = wins.iter().map(|w| w.2 as usize - 1).sum();
        let text = qat_eval::ternary_ablation(shape, &ckpt.families(), &CorpusData::Memory(split),
            &wins, Some(&mask), &tok.vocab).unwrap();
        for arm in ["ternary", "output", "ffn-value", "gate"] {
            assert!(text.contains(&format!("arm={arm} targets={count} ")));
        }
        assert_eq!(text.matches("reply_bpb=").count(), 4);
        raw[28..32].copy_from_slice(&f32::NAN.to_le_bytes());
        fs::write(&file, &raw).unwrap();
        assert!(scoring_checkpoint(&file, Some(&sha256_hex(&raw))).is_err());
    }

    #[test]
    fn clipping_selection_is_explicit_or_legacy() {
        assert_eq!(clipping(&[], 1).unwrap(), (false, None));
        assert_eq!(clipping(&[], 16).unwrap(), (true, None));
        for bad in ["--clip-mode", "--clip-mode=device", "--clip-mode auto",
                    "--clip-mode device --clip-mode host", "--clip-mode host"] {
            let args = bad.split_whitespace().map(String::from).collect::<Vec<_>>();
            assert!(clipping(&args, 16).is_err(), "{bad}");
        }
    }

    #[test]
    fn mmap_and_memory_loaders_and_wsd_cooldown_branch_match_and_verify() {
        let root = TempRun::new();
        let corpus = root.0.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        let tok = crate::assist::tests::synthetic();
        write_tiny_corpus(&corpus, &tok);
        let corpus_s = corpus.to_string_lossy().into_owned();

        let run_case = |name: &str, extra: &[&str]| {
            let run_dir = root.0.join(name);
            let mut argv = vec![
                "train".to_string(),
                "--backend".into(),
                "cpu".into(),
                "--corpus".into(),
                corpus_s.clone(),
                "--run".into(),
                run_dir.to_string_lossy().into_owned(),
                "--init".into(),
                "scratch".into(),
                "--shape".into(),
                "4,8,1,2,1".into(),
                "--context".into(),
                "16".into(),
                "--seed".into(),
                "7".into(),
                "--steps".into(),
                "4".into(),
                "--batch".into(),
                "2".into(),
                "--seq".into(),
                "8".into(),
                "--lr".into(),
                "0.01".into(),
                "--eval-every".into(),
                "2".into(),
                "--eval-docs".into(),
                "2".into(),
                "--loss-on".into(),
                "replies".into(),
            ];
            argv.extend(extra.iter().map(|s| s.to_string()));
            train_with_vocab(&argv, || Ok(tok.vocab.clone())).unwrap();
            run_dir
        };

        // 1. mmap vs memory loader must produce byte-identical checkpoints.
        let mem_dir = run_case("mem", &["--corpus-loader", "memory"]);
        let mmap_dir = run_case("mmap", &["--corpus-loader", "mmap"]);
        assert_eq!(
            fs::read(mem_dir.join("step0000004.bin")).unwrap(),
            fs::read(mmap_dir.join("step0000004.bin")).unwrap()
        );
        crate::runs::run(&["--verify".into(), mmap_dir.to_string_lossy().into_owned()]).unwrap();

        // 2. Device-side clip with --readback-every 2 matches host-clip closely and pauses/resumes cleanly.
        let rb_full = run_case("rb-full", &["--readback-every", "2"]);
        for layout in ["families", "flat"] {
            let run = |mode: &str, every: &str| {
                let dir = run_case(&format!("{layout}-{mode}-{every}"), &[
                    "--opt-layout", layout, "--readback-every", every, "--clip-mode", mode,
                ]);
                let line = fs::read_to_string(dir.join("config.txt")).unwrap();
                assert!(line.contains(&format!("clip_mode={mode} readback_every={every}")));
                crate::runs::run(&["--verify".into(), dir.to_string_lossy().into_owned()]).unwrap();
                fs::read(dir.join("step0000004.bin")).unwrap()
            };
            let device = run("device", "1");
            assert_eq!(device, run("device", "2"));
            if layout == "families" {
                assert_eq!(device, fs::read(rb_full.join("step0000004.bin")).unwrap());
                assert_eq!(run("host", "1"), fs::read(mem_dir.join("step0000004.bin")).unwrap());
            }
        }
        let rb_split_dir = root.0.join("rb-split");
        let base_rb = |dir: &Path, pause: Option<&str>, mode: Option<&str>, every: &str| {
            let mut argv = vec![
                "train".to_string(),
                "--backend".into(),
                "cpu".into(),
                "--corpus".into(),
                corpus_s.clone(),
                "--run".into(),
                dir.to_string_lossy().into_owned(),
                "--init".into(),
                "scratch".into(),
                "--shape".into(),
                "4,8,1,2,1".into(),
                "--context".into(),
                "16".into(),
                "--seed".into(),
                "7".into(),
                "--steps".into(),
                "4".into(),
                "--batch".into(),
                "2".into(),
                "--seq".into(),
                "8".into(),
                "--lr".into(),
                "0.01".into(),
                "--eval-every".into(),
                "2".into(),
                "--eval-docs".into(),
                "2".into(),
                "--loss-on".into(),
                "replies".into(),
                "--readback-every".into(),
                every.into(),
            ];
            if let Some(m) = mode {
                argv.extend(["--clip-mode".into(), m.into()]);
            }
            if let Some(p) = pause {
                argv.push("--pause-after".into());
                argv.push(p.into());
            }
            train_with_vocab(&argv, || Ok(tok.vocab.clone()))
        };
        let tagged = root.0.join("rb-tagged");
        base_rb(&tagged, Some("2"), Some("device"), "1").unwrap();
        for (mode, every) in [(Some("host"), "1"), (None, "1"), (Some("device"), "2")] {
            assert!(base_rb(&tagged, None, mode, every).unwrap_err().contains("different configuration"));
        }
        base_rb(&tagged, None, Some("device"), "1").unwrap();
        assert_eq!(
            fs::read(rb_full.join("step0000004.bin")).unwrap(),
            fs::read(tagged.join("step0000004.bin")).unwrap()
        );
        base_rb(&rb_split_dir, Some("2"), None, "2").unwrap();
        base_rb(&rb_split_dir, None, None, "2").unwrap();
        assert_eq!(
            fs::read(rb_full.join("step0000004.bin")).unwrap(),
            fs::read(rb_split_dir.join("step0000004.bin")).unwrap()
        );
        let w_ref = Checkpoint::parse(fs::read(mem_dir.join("step0000004.bin")).unwrap()).unwrap().floats();
        let w_rb = Checkpoint::parse(fs::read(rb_full.join("step0000004.bin")).unwrap()).unwrap().floats();
        let max_diff = w_ref
            .iter()
            .zip(&w_rb)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "device-clip max diff {max_diff}");

        // 3. Keyed Feistel sampler + WSD trunk + --decay-from cooldown branch all verify under runs --verify.
        let trunk = run_case(
            "wsd-trunk",
            &[
                "--sampler",
                "feistel",
                "--schedule",
                "wsd",
                "--decay-frac",
                "0.25",
                "--decay-beta2",
                "0.99",
            ],
        );
        crate::runs::run(&["--verify".into(), trunk.to_string_lossy().into_owned()]).unwrap();
        let state_file = trunk.join("state.t4s").to_string_lossy().into_owned();
        let branch = run_case(
            "wsd-branch",
            &[
                "--sampler",
                "feistel",
                "--schedule",
                "wsd",
                "--decay-frac",
                "1.0",
                "--decay-beta2",
                "0.99",
                "--decay-from",
                &state_file,
            ],
        );
        crate::runs::run(&["--verify".into(), branch.to_string_lossy().into_owned()]).unwrap();
        assert!(fs::read_to_string(branch.join("config.txt")).unwrap().contains("decay_from="));

        // 4. Prefetch thread reproduces mmap checkpoints byte for byte.
        let pf_dir = run_case("prefetch", &["--prefetch", "2"]);
        assert_eq!(
            fs::read(mmap_dir.join("step0000004.bin")).unwrap(),
            fs::read(pf_dir.join("step0000004.bin")).unwrap()
        );

        // 5. Flat single-buffer AdamW matches per-family AdamW within 1e-6 and pauses/resumes byte-exact.
        let flat_dir = run_case("flat-opt", &["--opt-layout", "flat", "--readback-every", "2", "--prefetch", "2"]);
        let w_flat = Checkpoint::parse(fs::read(flat_dir.join("step0000004.bin")).unwrap()).unwrap().floats();
        let flat_diff = w_ref
            .iter()
            .zip(&w_flat)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(flat_diff < 1e-6, "flat AdamW max diff {flat_diff}");
    }

    #[test]
    fn cooldown_mixture_online_kd_and_cached_kd_resume_and_verify() {
        let root = TempRun::new();
        let corpus = root.0.join("corpus");
        fs::create_dir_all(&corpus).unwrap();
        let tok = crate::assist::tests::synthetic();
        write_tiny_corpus(&corpus, &tok);
        let corpus_s = corpus.to_string_lossy().into_owned();

        // Build a larger same-vocabulary teacher checkpoint (8,16,2,2,1 teaching 4,8,1,2,1).
        let teacher_shape = Shape::parse("8,16,2,2,1", 16).unwrap();
        let teacher_bytes = Checkpoint::blank(teacher_shape)
            .with_families(&init_scratch(&teacher_shape, 41))
            .unwrap();
        let teacher_path = root.0.join("teacher.bin");
        fs::write(&teacher_path, &teacher_bytes).unwrap();
        let teacher_s = teacher_path.to_string_lossy().into_owned();

        let cache_path = root.0.join("teacher.t4skd");
        crate::distill::build_logit_cache(&corpus, &teacher_path, &cache_path, 16, 8, false, "cpu")
            .unwrap();
        let cache_s = cache_path.to_string_lossy().into_owned();

        let run_case = |dir: &Path, extra: &[&str]| {
            let mut argv = vec![
                "train".to_string(),
                "--backend".into(),
                "cpu".into(),
                "--corpus".into(),
                corpus_s.clone(),
                "--run".into(),
                dir.to_string_lossy().into_owned(),
                "--init".into(),
                "scratch".into(),
                "--shape".into(),
                "4,8,1,2,1".into(),
                "--context".into(),
                "16".into(),
                "--seed".into(),
                "5".into(),
                "--steps".into(),
                "4".into(),
                "--batch".into(),
                "2".into(),
                "--seq".into(),
                "8".into(),
                "--lr".into(),
                "0.01".into(),
                "--eval-every".into(),
                "2".into(),
                "--eval-docs".into(),
                "2".into(),
            ];
            argv.extend(extra.iter().map(|s| s.to_string()));
            train_with_vocab(&argv, || Ok(tok.vocab.clone())).unwrap();
        };

        // 1. Cooldown mixture pauses and resumes byte-exact and verifies under runs --verify.
        let cd_full = root.0.join("cd-full");
        let cd_split = root.0.join("cd-split");
        let cd_flags = [
            "--schedule",
            "wsd",
            "--decay-frac",
            "0.5",
            "--decay-beta2",
            "0.99",
            "--cooldown-corpus",
            &corpus_s,
            "--cooldown-ratio",
            "0.5",
        ];
        run_case(&cd_full, &cd_flags);
        let mut cd_pause = cd_flags.to_vec();
        cd_pause.extend(["--pause-after", "2"]);
        run_case(&cd_split, &cd_pause);
        run_case(&cd_split, &cd_flags);
        assert_eq!(
            fs::read(cd_full.join("step0000004.bin")).unwrap(),
            fs::read(cd_split.join("step0000004.bin")).unwrap()
        );
        crate::runs::run(&["--verify".into(), cd_full.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(evaluation_counts(&cd_full), evaluation_counts(&cd_split));

        // 2. alpha=0 KD reproduces standard CE byte-for-byte.
        let ce_dir = root.0.join("ce-base");
        let kd0_dir = root.0.join("kd-alpha0");
        run_case(&ce_dir, &[]);
        run_case(&kd0_dir, &["--teacher-ckpt", &teacher_s, "--kd-alpha", "0", "--kd-temp", "1.0"]);
        assert_eq!(
            fs::read(ce_dir.join("step0000004.bin")).unwrap(),
            fs::read(kd0_dir.join("step0000004.bin")).unwrap()
        );

        // 3. Online forward-KL + entropy gate pauses/resumes byte-exact and verifies.
        let kd_full = root.0.join("kd-full");
        let kd_split = root.0.join("kd-split");
        let kd_flags = [
            "--teacher-ckpt",
            &teacher_s,
            "--kd-alpha",
            "0.5",
            "--kd-temp",
            "1.0",
            "--kd-entropy-gate",
            "6.5",
        ];
        run_case(&kd_full, &kd_flags);
        let mut kd_pause = kd_flags.to_vec();
        kd_pause.extend(["--pause-after", "2"]);
        run_case(&kd_split, &kd_pause);
        run_case(&kd_split, &kd_flags);
        assert_eq!(
            fs::read(kd_full.join("step0000004.bin")).unwrap(),
            fs::read(kd_split.join("step0000004.bin")).unwrap()
        );
        assert_ne!(
            fs::read(ce_dir.join("step0000004.bin")).unwrap(),
            fs::read(kd_full.join("step0000004.bin")).unwrap()
        );
        crate::runs::run(&["--verify".into(), kd_full.to_string_lossy().into_owned()]).unwrap();

        // 4. Cached top-k KD pauses/resumes byte-exact and verifies.
        let kdc_full = root.0.join("kdc-full");
        let kdc_split = root.0.join("kdc-split");
        let kdc_flags = ["--kd-cache", &cache_s, "--kd-alpha", "0.5", "--kd-temp", "1.0"];
        run_case(&kdc_full, &kdc_flags);
        let mut kdc_pause = kdc_flags.to_vec();
        kdc_pause.extend(["--pause-after", "2"]);
        run_case(&kdc_split, &kdc_pause);
        run_case(&kdc_split, &kdc_flags);
        assert_eq!(
            fs::read(kdc_full.join("step0000004.bin")).unwrap(),
            fs::read(kdc_split.join("step0000004.bin")).unwrap()
        );
        crate::runs::run(&["--verify".into(), kdc_full.to_string_lossy().into_owned()]).unwrap();
    }

    #[test]
    fn qat_warm_start_int8_and_ternary_resume_byte_exact_and_export_codes() {
        let root = TempRun::new();
        let corpus_dir = root.0.join("corpus");
        fs::create_dir_all(&corpus_dir).unwrap();
        let tok = crate::assist::tests::synthetic();
        write_tiny_corpus(&corpus_dir, &tok);
        let corpus_s = corpus_dir.to_string_lossy().into_owned();

        let run_qat = |dir: &Path, extra: &[&str]| -> String {
            let mut args = vec![
                "train".into(),
                "--corpus".into(),
                corpus_s.clone(),
                "--run".into(),
                dir.to_string_lossy().into_owned(),
                "--init".into(),
                "scratch".into(),
                "--shape".into(),
                "8,16,1,2,1".into(),
                "--context".into(),
                "16".into(),
                "--steps".into(),
                "4".into(),
                "--batch".into(),
                "2".into(),
                "--seq".into(),
                "8".into(),
                "--eval-every".into(),
                "4".into(),
                "--eval-docs".into(),
                "2".into(),
                "--seed".into(),
                "7".into(),
                "--backend".into(),
                "cpu".into(),
            ];
            for e in extra {
                args.push((*e).into());
            }
            train_with_vocab(&args, || Ok(tok.vocab.clone())).unwrap()
        };

        // 1. int8 QAT with float warm start (steps 0..2 float, 2..4 int8 QAT):
        //    byte-exact across pause/resume at step 2 AND exports valid T4SQAT1 codes.
        let i8_full = root.0.join("i8-full");
        let i8_split = root.0.join("i8-split");
        let i8_flags = ["--qat-mode", "int8", "--qat-from", "2"];
        let out_i8 = run_qat(&i8_full, &i8_flags);
        assert!(out_i8.contains("qat: mode=int8 steps=2 mismatches=0 acc24=true"), "{out_i8}");
        run_qat(&i8_split, &["--qat-mode", "int8", "--qat-from", "2", "--pause-after", "2"]);
        run_qat(&i8_split, &i8_flags);
        assert_eq!(
            fs::read(i8_full.join("step0000004.bin")).unwrap(),
            fs::read(i8_split.join("step0000004.bin")).unwrap()
        );
        let t4sq_full = fs::read(i8_full.join("qat-step0000004.t4sq")).unwrap();
        let t4sq_split = fs::read(i8_split.join("qat-step0000004.t4sq")).unwrap();
        assert_eq!(t4sq_full, t4sq_split);
        let parsed = crate::qat::QuantizedModel::import_t4sq(&t4sq_full).unwrap();
        assert_eq!(parsed.mode, crate::qat::QatMode::Int8);
        assert!(parsed.fits_acc24());
        let receipt = fs::read_to_string(i8_full.join("qat-step0000004.txt")).unwrap();
        assert_eq!(receipt, fs::read_to_string(i8_split.join("qat-step0000004.txt")).unwrap());
        assert!(receipt.contains(&format!("export_sha256={}", sha256_hex(&t4sq_full))));
        assert!(receipt.contains("integer_bpb="));
        assert!(!receipt.contains("reply_integer_bpb="));
        crate::runs::run(&["--verify".into(), i8_full.to_string_lossy().into_owned()]).unwrap();

        // 2. ternary-q2-gate-head warm start with stage-2 LR multiplier 3.0 + flat AdamW layout.
        let t_dir = root.0.join("ternary-e2");
        let out_t = run_qat(
            &t_dir,
            &[
                "--qat-mode",
                "ternary-q2-gate-head",
                "--qat-from",
                "1",
                "--qat-lr-mult",
                "3.0",
                "--qat-fraction-bits",
                "8,8,9",
                "--loss-on",
                "replies",
                "--opt-layout",
                "flat",
            ],
        );
        assert!(
            out_t.contains("qat: mode=ternary-q2-gate-head steps=3 mismatches=0 acc24=true"),
            "{out_t}"
        );
        let t_raw = fs::read(t_dir.join("qat-step0000004.t4sq")).unwrap();
        let t_parsed = crate::qat::QuantizedModel::import_t4sq(&t_raw).unwrap();
        assert_eq!(t_parsed.mode, crate::qat::QatMode::TernaryQ2GateHead);
        assert_eq!(t_parsed.fractions.0, [8, 8, 9]);
        let config = fs::read_to_string(t_dir.join("config.txt")).unwrap();
        assert!(config.contains("qat_graph=2 qat_fraction_bits=8,8,9"));
        let receipt = fs::read_to_string(t_dir.join("qat-step0000004.txt")).unwrap();
        assert!(receipt.contains("fractions=8,8,9"));
        assert!(receipt.contains("reply_integer_bpb="));
        assert_eq!(t_parsed.emb.mode, crate::qat::WeightMode::Int2);
        assert_eq!(t_parsed.layers[0].w1.mode, crate::qat::WeightMode::Int2);
        assert_eq!(t_parsed.layers[0].wq.mode, crate::qat::WeightMode::Ternary);

        // 3. int8-static learned power-of-two activation scales freeze in tail and resume byte-exact.
        let st_full = root.0.join("static-full");
        let st_split = root.0.join("static-split");
        let st_flags = ["--qat-mode", "int8-static", "--qat-from", "0", "--qat-freeze-frac", "0.25"];
        run_qat(&st_full, &st_flags);
        run_qat(
            &st_split,
            &["--qat-mode", "int8-static", "--qat-from", "0", "--qat-freeze-frac", "0.25", "--pause-after", "2"],
        );
        run_qat(&st_split, &st_flags);
        assert_eq!(
            fs::read(st_full.join("qat-step0000004.t4sq")).unwrap(),
            fs::read(st_split.join("qat-step0000004.t4sq")).unwrap()
        );
    }
}
