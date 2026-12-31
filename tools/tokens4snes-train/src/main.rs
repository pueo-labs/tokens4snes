//! Optional GPU trainer for stock-fit and custom-architecture Tokens4SNES
//! students (decision D21, `t4s-pkg-v1` #104).
//!
//! Exports both llama2.c float checkpoints (for stock replay) and canonical
//! `t4s-pkg-v1` packages (for 4 MiB HiROM and 6 MiB ExHiROM packing). Parity
//! with the CLI CPU reference is checked by `check`, `smoke`, and `qat-check`.

mod assist;
#[path = "../../assistant_decode.rs"]
mod assistant_decode;
#[path = "../../assistant_tools.rs"]
mod assistant_tools;
mod bpe;
mod ckpt;
mod corpus;
mod corpus_mmap;
mod curve;
mod decide;
mod distill;
mod fallback;
mod fit;
mod g2p;
mod judge;
mod judge_eval;
mod model;
#[path = "../../model_pkg.rs"]
#[allow(dead_code)]
mod model_pkg;
mod overlap;
mod packed;
mod planner;
mod qat;
#[cfg(test)]
#[path = "../../qat_fixture.rs"]
mod qat_fixture;
mod quality;
mod queue;
mod termination;
mod recurrent;
mod runs;
mod sealed;
mod sweep;
mod teach;
mod tok;
mod tok_v2;
mod train;

use burn_tensor::{Device, Int, Tensor, TensorData};
use ckpt::{Checkpoint, Shape};
use model::{Flat, Params, Rope};
use std::path::PathBuf;
use std::time::Instant;

pub(crate) fn device(name: &str) -> Result<Device, String> {
    let base = match name {
        #[cfg(feature = "cuda")]
        "cuda" => Device::cuda(0),
        #[cfg(feature = "rocm")]
        "rocm" => Device::rocm(0),
        #[cfg(feature = "vulkan")]
        "vulkan" => Device::vulkan(burn_tensor::DeviceKind::DefaultDevice),
        #[cfg(feature = "metal")]
        "metal" => Device::metal(burn_tensor::DeviceKind::DefaultDevice),
        #[cfg(feature = "flex")]
        "cpu" => Device::flex(),
        _ => return Err(format!("backend {name} is not compiled in")),
    };
    Ok(base.autodiff())
}

pub(crate) fn default_backend() -> &'static str {
    if cfg!(feature = "cuda") {
        "cuda"
    } else if cfg!(feature = "rocm") {
        "rocm"
    } else if cfg!(feature = "metal") {
        "metal"
    } else if cfg!(feature = "vulkan") {
        "vulkan"
    } else {
        "cpu"
    }
}

pub(crate) fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

pub(crate) fn load_parent(args: &[String]) -> Result<Checkpoint, String> {
    let path = PathBuf::from(flag(args, "--parent").unwrap_or("models/stories260K.bin".into()));
    let raw = std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    Checkpoint::parse(raw)
}

/// One batch of equal-length rows: token IDs [b, t], targets and weights [b*t].
pub(crate) struct Batch {
    tokens: Tensor<2, Int>,
    targets: Tensor<1, Int>,
    weights: Tensor<1>,
}

/// Rows of IDs with the first scored transition index: row r position p
/// predicts ids[p + 1] when p + 1 >= first. Each scored target gets
/// weight `norm`; shorter rows pad with ID 0 at weight 0.
pub(crate) fn batch(rows: &[(&[usize], usize)], norm: f32, device: &Device) -> Batch {
    let t = rows.iter().map(|r| r.0.len() - 1).max().unwrap();
    let (mut tok, mut tgt, mut w) = (Vec::new(), Vec::new(), Vec::new());
    for (ids, first) in rows {
        for p in 0..t {
            let scored = p + 1 < ids.len() && p + 1 >= *first;
            tok.push(*ids.get(p).unwrap_or(&0) as i32);
            tgt.push(*ids.get(p + 1).unwrap_or(&0) as i32);
            w.push(if scored { norm } else { 0.0 });
        }
    }
    let b = rows.len();
    Batch {
        tokens: Tensor::from_data(TensorData::new(tok, [b, t]), device),
        targets: Tensor::from_data(TensorData::new(tgt, [b * t]), device),
        weights: Tensor::from_data(TensorData::new(w, [b * t]), device),
    }
}

/// The flat rows of `batch_masked` and their length: input IDs, target IDs
/// and weights. Row r position p predicts ids[p + 1] at weight `norm` when
/// flags[p] is set, else 0; padding past a row's end has weight 0.
pub(crate) fn masked_rows(rows: &[(&[usize], &[bool])], norm: f32) -> (Vec<i32>, Vec<i32>, Vec<f32>, usize) {
    let t = rows.iter().map(|r| r.0.len() - 1).max().unwrap();
    let (mut tok, mut tgt, mut w) = (Vec::new(), Vec::new(), Vec::new());
    for (ids, flags) in rows {
        for p in 0..t {
            let scored = p + 1 < ids.len() && flags.get(p).copied().unwrap_or(false);
            tok.push(*ids.get(p).unwrap_or(&0) as i32);
            tgt.push(*ids.get(p + 1).unwrap_or(&0) as i32);
            w.push(if scored { norm } else { 0.0 });
        }
    }
    (tok, tgt, w, t)
}

/// Like `batch`, with an explicit scored flag per target: row r position p
/// predicts ids[p + 1] at weight `norm` when flags[p] is set, else 0.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn batch_masked(rows: &[(&[usize], &[bool])], norm: f32, device: &Device) -> Batch {
    let (tok, tgt, w, t) = masked_rows(rows, norm);
    let b = rows.len();
    Batch {
        tokens: Tensor::from_data(TensorData::new(tok, [b, t]), device),
        targets: Tensor::from_data(TensorData::new(tgt, [b * t]), device),
        weights: Tensor::from_data(TensorData::new(w, [b * t]), device),
    }
}

pub(crate) fn loss_of(flat: &[Flat], shape: Shape, b: &Batch, rope: &Rope) -> Tensor<1> {
    let logits = model::forward(&Params::view(flat, shape), b.tokens.clone(), rope);
    model::loss(logits, b.targets.clone(), b.weights.clone())
}

/// The stories260K parent, for the fixtures that only hold for it.
fn load_stock_parent(args: &[String], verb: &str) -> Result<Checkpoint, String> {
    let parent = load_parent(args)?;
    if parent.shape != Shape::STOCK {
        return Err(format!(
            "{verb} uses stories260K fixtures; parent shape {} is not the stock {}",
            parent.shape.label(),
            Shape::STOCK.label()
        ));
    }
    Ok(parent)
}

fn leaves(families: &[Vec<f32>], device: &Device) -> Vec<Flat> {
    model::upload(families, device).into_iter().map(|t| t.require_grad()).collect()
}

/// The gradient fixture documented in docs/model-lab.md and checked by
/// the CLI's `student-gradient` against an independent PyTorch reference.
// `!(d <= tol)` is deliberate: a NaN difference must fail, never pass.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn check(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or(default_backend().into());
    let dev = device(&backend)?;
    let parent = load_stock_parent(args, "check")?;
    let flat = leaves(&parent.families(), &dev);
    let ids = [1, 410, 447, 343, 269, 410, 447];
    let b = batch(&[(&ids, 3)], 0.25, &dev);
    let rope = Rope::new(ids.len(), &parent.shape, &dev);
    let loss = loss_of(&flat, parent.shape, &b, &rope);
    let value = loss.clone().into_scalar::<f32>() as f64;
    let grads = loss.backward();
    let g = |family: usize| -> Vec<f32> {
        flat[family].grad(&grads).unwrap().into_data().try_to_vec::<f32>().unwrap()
    };
    // (label, family, index, independent derivative, tolerance)
    let cases = [
        ("tied token 410 channel 15", 0, 410 * 64 + 15, 0.598670, 0.002),
        ("layer 0 attention norm channel 34", 1, 34, 0.088887, 0.002),
        ("layer 0 query row 47 col 18", 2, 47 * 64 + 18, 0.185136, 0.002),
        ("layer 0 FFN down row 36 col 66", 8, 36 * 172 + 66, 0.849055, 0.002),
    ];
    // CubeCL stages f32 matmuls through TF32 tensor cores on CUDA, so the
    // GPU gate allows TF32 rounding; the CPU backend keeps the CLI's 3e-5.
    let loss_tol = if backend == "cpu" { 0.00003 } else { 0.0005 };
    let mut report = format!("backend {backend}: fixture mean completion loss {value:.8} nats");
    // Written as !(d <= tol) so that NaN fails.
    let mut fail = !((value - 0.88755338).abs() <= loss_tol);
    for (label, family, index, want, tol) in cases {
        let got = g(family)[index] as f64;
        fail |= !((got - want).abs() <= tol);
        report.push_str(&format!("\n  {label}: {got:.6} vs {want:.6}"));
    }
    if fail {
        return Err(format!("{report}\nparity FAILED"));
    }
    Ok(format!("{report}\nparity passed (loss {loss_tol}, gradients 0.002)"))
}

/// Global-norm clip to 1, then step: p -= lr * g / max(|g|, 1).
fn sgd_step(flat: Vec<Flat>, loss: Tensor<1>, lr: f64) -> Result<(Vec<Flat>, f64), String> {
    let grads = loss.backward();
    let g: Vec<Tensor<1>> = flat.iter().map(|p| p.grad(&grads).unwrap()).collect();
    let norm = g.iter().map(|x| x.clone().powf_scalar(2.0).sum()).reduce(|a, b| a + b).unwrap();
    let norm = (norm.into_scalar::<f32>() as f64).sqrt();
    if !norm.is_finite() {
        return Err("nonfinite gradient".into());
    }
    let scale = lr / norm.max(1.0);
    let next = flat
        .into_iter()
        .zip(g)
        .map(|(p, g)| Tensor::from_inner(p.inner() - g * scale).require_grad())
        .collect();
    Ok((next, norm))
}

/// The CLI's eight-row wiring run: 100 cyclic SGD updates at 0.01 with
/// clip 1, scoring only the last token of each row.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn smoke(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or(default_backend().into());
    let dev = device(&backend)?;
    let parent = load_stock_parent(args, "smoke")?;
    let shape = parent.shape;
    let rows: Vec<Vec<usize>> = [
        [1, 410, 447, 343], [1, 410, 269, 447], [1, 447, 343, 269], [1, 447, 410, 343],
        [1, 269, 447, 410], [1, 269, 343, 447], [1, 343, 410, 269], [1, 343, 269, 410],
    ]
    .iter()
    .map(|r| r.to_vec())
    .collect();
    let rope = Rope::new(4, &shape, &dev);
    let mut flat = leaves(&parent.families(), &dev);
    let start = Instant::now();
    for step in 0..100 {
        let b = batch(&[(&rows[step % 8], 3)], 1.0, &dev);
        let loss = loss_of(&flat, shape, &b, &rope);
        flat = sgd_step(flat, loss, 0.01)?.0;
    }
    let all: Vec<(&[usize], usize)> = rows.iter().map(|r| (r.as_slice(), 3)).collect();
    let b = batch(&all, 1.0 / 8.0, &dev);
    let logits = model::forward(&Params::view(&flat, shape), b.tokens.clone(), &rope);
    let top: Vec<i64> = logits.clone().argmax(1).into_data().iter::<i64>().collect();
    let correct = (0..8).filter(|&r| top[r * 3 + 2] as usize == rows[r][3]).count();
    let final_loss = model::loss(logits, b.targets, b.weights).into_scalar::<f32>() as f64;
    let elapsed = start.elapsed().as_secs_f64();
    let bytes = parent.with_families(&model::download(&flat))?;
    let mut report = format!(
        "backend {backend}: 100 updates in {elapsed:.2}s, eight-row loss {final_loss:.8} (CPU receipt 0.22628237), correct {correct}/8, checkpoint {}",
        ckpt::sha256_hex(&bytes)
    );
    if let Some(out) = flag(args, "--out") {
        write_new(&out, &bytes)?;
        report.push_str(&format!(", wrote {out}"));
    }
    if correct != 8 || !((final_loss - 0.22628237).abs() <= 0.001) {
        return Err(format!("{report}\nsmoke parity FAILED"));
    }
    Ok(format!("{report}\nsmoke parity passed (loss within 0.001)"))
}


/// Training throughput: synthetic windows of length `--seq` (default 64),
/// forward, backward and either synthetic SGD (default) or real AdamW
/// (`--adamw`), with optional `--opt-layout families|flat` and
/// `--readback-every N` (#125). Reports warmup time and steady-state host
/// training tokens/s separately (host training rate, not console speed).
fn bench(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or(default_backend().into());
    let dev = device(&backend)?;
    let t: usize = flag(args, "--seq").map_or(Ok(64), |v| v.parse()).map_err(|_| "--seq")?;
    if t < 2 {
        return Err("--seq must be at least 2".into());
    }
    let (shape, families) = match flag(args, "--shape") {
        Some(text) => {
            let shape = Shape::parse(&text, t.max(512))?;
            (shape, train::init_scratch(&shape, 1))
        }
        None => {
            let parent = load_parent(args)?;
            (parent.shape, parent.families())
        }
    };
    if t > shape.context {
        return Err(format!("--seq {t} exceeds shape context {}", shape.context));
    }
    let rows: usize = flag(args, "--batch").map_or(Ok(256), |v| v.parse()).map_err(|_| "--batch")?;
    let steps: usize = flag(args, "--steps").map_or(Ok(20), |v| v.parse()).map_err(|_| "--steps")?;
    if rows == 0 || steps == 0 || steps >= i32::MAX as usize {
        return Err("bench requires a positive batch and 1..=2147483646 measured steps".into());
    }
    // The warmup uses AdamW step 1. Both optimizer layouts use i32 exponents.
    let scored = rows.checked_mul(t - 1).ok_or("bench batch size overflow")?;
    let total_scored = scored.checked_mul(steps).ok_or("bench token count overflow")?;
    if rows.checked_mul(t).is_none_or(|n| n > isize::MAX as usize / size_of::<usize>()) {
        return Err("bench batch allocation overflow".into());
    }
    let use_adamw = args.iter().any(|a| a == "--adamw");
    let readback_every: usize = flag(args, "--readback-every")
        .map_or(Ok(1), |v| v.parse())
        .map_err(|_| "--readback-every")?;
    if readback_every == 0 {
        return Err("--readback-every must be at least 1".into());
    }
    let use_flat = match flag(args, "--opt-layout").as_deref() {
        None | Some("families") => false,
        Some("flat") => true,
        Some(o) => return Err(format!("--opt-layout {o}: expected families or flat")),
    };
    let mut state = 0x2545_f491_u32;
    let ids: Vec<Vec<usize>> = (0..rows)
        .map(|_| {
            (0..t)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    3 + (state as usize) % 509
                })
                .collect()
        })
        .collect();
    let refs: Vec<(&[usize], usize)> = ids.iter().map(|r| (r.as_slice(), 1)).collect();
    let b = batch(&refs, 1.0 / scored as f32, &dev);
    let rope = Rope::new(t - 1, &shape, &dev);

    if !use_adamw {
        let mut flat = leaves(&families, &dev);
        let warm_start = Instant::now();
        let warm = loss_of(&flat, shape, &b, &rope);
        flat = sgd_step(flat, warm, 0.0)?.0;
        let warm_s = warm_start.elapsed().as_secs_f64();

        let start = Instant::now();
        let mut last = 0.0;
        for _ in 0..steps {
            let loss = loss_of(&flat, shape, &b, &rope);
            let (next, norm) = sgd_step(flat, loss, 0.0)?;
            flat = next;
            last = norm;
        }
        let s = start.elapsed().as_secs_f64();
        let tokens = total_scored as f64;
        return Ok(format!(
            "backend {backend} [synthetic-sgd]: shape {}, {} trainable, batch {rows}x{t}, warmup {warm_s:.3}s, {steps} steps in {s:.3}s, {:.0} scored tokens/s (host training rate), {:.1} ms/step (grad norm {last:.4})",
            shape.label(),
            shape.trainable(),
            tokens / s,
            1000.0 * s / steps as f64
        ));
    }

    let inner_dev = dev.clone().without_autodiff();
    let total = shape.trainable();
    let lr = 1e-3f64;
    let wd = 0.01f64;
    let layout = if use_flat { "flat" } else { "families" };
    let mut last_norm = 0.0f64;
    let (warm_s, steady_s) = if use_flat {
        let mut flat = Tensor::<1>::from_data(TensorData::new(model::pack_families(&families), [total]), &dev)
            .require_grad();
        let mut m = Tensor::<1>::from_data(TensorData::new(vec![0.0f32; total], [total]), &inner_dev);
        let mut v = Tensor::<1>::from_data(TensorData::new(vec![0.0f32; total], [total]), &inner_dev);
        let wd_mask = model::wd_mask_for(&shape, &inner_dev);
        let mut run_step = |step: usize, sync: bool| -> Result<Option<f64>, String> {
            let logits = model::forward(&Params::view_packed(&flat, shape), b.tokens.clone(), &rope);
            let loss = model::loss(logits, b.targets.clone(), b.weights.clone());
            let grads = loss.backward();
            let g = flat.grad(&grads).unwrap();
            let sq = g.clone().powf_scalar(2.0).sum();
            let clip = sq.clone().sqrt().clamp_min(1.0).recip();
            let g = g * clip;
            let k = (step + 1) as i32;
            let (c1, c2) = (1.0 - 0.9f64.powi(k), 1.0 - 0.95f64.powi(k));
            m = m.clone() * 0.9 + g.clone() * 0.1;
            v = v.clone() * 0.95 + g.clone() * g * 0.05;
            let update = (m.clone() / c1) / ((v.clone() / c2).sqrt() + 1e-8);
            let p = flat.clone().inner();
            let p = p.clone() - p * wd_mask.clone() * (lr * wd);
            flat = Tensor::from_inner(p - update * lr).require_grad();
            if sync {
                let norm = (sq.into_scalar::<f32>() as f64).sqrt();
                if !norm.is_finite() {
                    return Err("nonfinite gradient".into());
                }
                Ok(Some(norm))
            } else {
                Ok(None)
            }
        };
        let warm_start = Instant::now();
        run_step(0, true)?;
        let warm_s = warm_start.elapsed().as_secs_f64();
        let start = Instant::now();
        for s_idx in 0..steps {
            let sync = (s_idx + 1) % readback_every == 0 || s_idx + 1 == steps;
            if let Some(norm) = run_step(s_idx + 1, sync)? {
                last_norm = norm;
            }
        }
        (warm_s, start.elapsed().as_secs_f64())
    } else {
        let mut flat = leaves(&families, &dev);
        let mut m: Vec<Tensor<1>> = families
            .iter()
            .map(|f| Tensor::from_data(TensorData::new(vec![0.0f32; f.len()], [f.len()]), &inner_dev))
            .collect();
        let mut v: Vec<Tensor<1>> = families
            .iter()
            .map(|f| Tensor::from_data(TensorData::new(vec![0.0f32; f.len()], [f.len()]), &inner_dev))
            .collect();
        let mut run_step = |step: usize, sync: bool| -> Result<Option<f64>, String> {
            let loss = loss_of(&flat, shape, &b, &rope);
            let grads = loss.backward();
            let g: Vec<Tensor<1>> = flat.iter().map(|p| p.grad(&grads).unwrap()).collect();
            let sq = g.iter().map(|x| x.clone().powf_scalar(2.0).sum()).reduce(|a, b| a + b).unwrap();
            let clip = sq.clone().sqrt().clamp_min(1.0).recip();
            let k = (step + 1) as i32;
            let (c1, c2) = (1.0 - 0.9f64.powi(k), 1.0 - 0.95f64.powi(k));
            let mut next = Vec::with_capacity(flat.len());
            for (i, ((p, g), (mi, vi))) in std::mem::take(&mut flat)
                .into_iter()
                .zip(g)
                .zip(m.iter_mut().zip(v.iter_mut()))
                .enumerate()
            {
                let g = g * clip.clone();
                *mi = mi.clone() * 0.9 + g.clone() * 0.1;
                *vi = vi.clone() * 0.95 + g.clone() * g * 0.05;
                let update = (mi.clone() / c1) / ((vi.clone() / c2).sqrt() + 1e-8);
                let mut p = p.inner();
                if model::IS_MATRIX[i] {
                    p = p.clone() - p * (lr * wd);
                }
                next.push(Tensor::from_inner(p - update * lr).require_grad());
            }
            flat = next;
            if sync {
                let norm = (sq.into_scalar::<f32>() as f64).sqrt();
                if !norm.is_finite() {
                    return Err("nonfinite gradient".into());
                }
                Ok(Some(norm))
            } else {
                Ok(None)
            }
        };
        let warm_start = Instant::now();
        run_step(0, true)?;
        let warm_s = warm_start.elapsed().as_secs_f64();
        let start = Instant::now();
        for s_idx in 0..steps {
            let sync = (s_idx + 1) % readback_every == 0 || s_idx + 1 == steps;
            if let Some(norm) = run_step(s_idx + 1, sync)? {
                last_norm = norm;
            }
        }
        (warm_s, start.elapsed().as_secs_f64())
    };
    let tokens = total_scored as f64;
    Ok(format!(
        "backend {backend} [adamw layout={layout} readback={readback_every}]: shape {}, {} trainable, batch {rows}x{t}, warmup {warm_s:.3}s, {steps} steps in {steady_s:.3}s, {:.0} scored tokens/s (host training rate), {:.1} ms/step (grad norm {last_norm:.4})",
        shape.label(),
        shape.trainable(),
        tokens / steady_s,
        1000.0 * steady_s / steps as f64
    ))
}

#[cfg(all(test, feature = "flex"))]
mod bench_tests {
    use super::*;

    fn tiny(options: &[&str]) -> Result<String, String> {
        let args = ["bench", "--backend", "cpu", "--shape", "8,16,1,2,1", "--seq", "4"]
            .into_iter().chain(options.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
        dispatch(&args)
    }

    #[test]
    fn measured_cpu_steps_agree_for_both_adamw_layouts_and_deferred_readback() {
        let norm = |layout: &str, interval: &str| {
            let report = tiny(&["--adamw", "--opt-layout", layout, "--batch", "2",
                "--steps", "3", "--readback-every", interval]).unwrap();
            assert!(report.contains(&format!("layout={layout} readback={interval}")));
            let (_, suffix) = report.rsplit_once("grad norm ").unwrap();
            let value = suffix.trim_end_matches(')').parse::<f64>().unwrap();
            assert!(value.is_finite() && value > 0.0);
            value
        };
        let baseline = norm("families", "1");
        for layout in ["families", "flat"] {
            for interval in ["1", "2", "10"] {
                assert!((norm(layout, interval) - baseline).abs() < 0.001);
            }
        }
        let sgd = tiny(&["--batch", "1", "--steps", "1"]).unwrap();
        assert!(sgd.contains("synthetic-sgd") && !sgd.contains("NaN"));
    }

    #[test]
    fn unusable_benches_fail_before_allocating_a_batch() {
        for args in [
            ["--steps", "0"], ["--batch", "0"], ["--steps", "2147483647"],
            ["--batch", "18446744073709551615"], ["--readback-every", "0"],
            ["--opt-layout", "other"], ["--steps", "bad"],
        ] {
            assert!(tiny(&args).is_err(), "{args:?}");
        }
    }
}

pub(crate) fn write_new(path: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("create {path}: {e} (outputs are never overwritten)"))?;
    f.write_all(bytes).map_err(|e| format!("write {path}: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|s| s == "train")
        && args.iter().any(|s| s == "--checkpoint-every")
        && let Err(error) = termination::install()
    {
        eprintln!("{error}");
        std::process::exit(1);
    }
    let result = match args.first().map(String::as_str) {
        Some("queue") => queue::run(&args[1..]),
        Some("__queue-worker") => queue::worker(&args[1..]),
        _ => dispatch(&args),
    };
    match result {
        Ok(msg) => {
            println!("{msg}");
            if termination::requested() {
                std::process::exit(143);
            }
        }
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(1);
        }
    }
}

fn dispatch(args: &[String]) -> Result<String, String> {
    match args.first().map(String::as_str) {
        Some("check") => check(args),
        Some("smoke") => smoke(args),
        Some("sample") => sample(args),
        Some("score") => train::score(args),
        Some("bench") => bench(args),
        Some("warmup-tsv") => corpus::warmup_tsv(args),
        Some("inspect") => corpus::inspect(args),
        Some("corpus") => corpus::build(args),
        Some("stats") => corpus::stats(args),
        Some("train") => train::run(args),
        Some("packed-train") => packed::run(args),
        Some("sweep") => sweep::run(args),
        Some("fit-curve") => curve::run(args),
        Some("model-fit") => fit::run(args),
        Some("model") => match args.get(1).map(String::as_str) {
            Some("fit") => fit::run(&args[1..]),
            _ => Err("usage: tokens4snes-train model fit [--shape D,H,L,QH,KVH | --search] [--board lorom-512k|hirom-4m|exhirom-6m] [--format int8|t3|t4|t5|q2] [--arch transformer|recurrent]".into()),
        },
        Some("runs") => runs::run(&args[1..]),
        Some("model-card") => runs::model_card(&args[1..]),
        Some("teach") => teach::run(args),
        Some("specs") => teach::specs(args),
        Some("teach-export") => teach::export(args),
        Some("assist-export") => assist::export(args),
        Some("tool-traces") => assist::tool_traces::run(args),
        Some("probe") => assist::probe(args),
        Some("heldout") => assist::heldout(args),
        Some("heldout-compare") => assist::heldout_compare::run(args),
        Some("assist-teach") => assist::teach(args),
        Some("text-export") => assist::text_export(args),
        Some("planner") => planner::run(args),
        Some("g2p") => g2p::run(args),
        Some("judge") => judge::run(args),
        Some("judge-report") => judge::report(args),
        Some("judge-export") => judge_eval::export(args),
        Some("judge-agree") => judge_eval::agree(args),
        Some("quality-fit") => quality::fit_cli(args),
        Some("quality-score") => quality::score_cli(args),
        Some("diff-score") => quality::diff_score_cli(args),
        Some("logit-cache") => distill::logit_cache_cli(args),
        Some("decide") => decide::run(args),
        Some("tok-train") => bpe::train(args),
        Some("tok-eval") => bpe::eval(args),
        Some("tok-fallback") => fallback::run(args),
        Some("tok-v2") => tok_v2::run(args),
        Some("qat-check") => qat::run_check(args),
        Some("recurrent-check") => recurrent::run_check(args),
        Some("recurrent-e4") => recurrent::run_e4(args),
        Some("moe-bakeoff") => recurrent::run_moe_bakeoff(args),
        Some("pack-study") => recurrent::run_pack_study(args),
        Some("rom-capacity-study") => recurrent::run_rom_capacity_study(args),
        Some("sealed-check") => sealed::run(args),
        Some("overlap-scan") => overlap::run(args),
        _ => Err("usage: tokens4snes-train check|smoke|sample|score|bench|warmup-tsv|inspect|corpus|stats|train|packed-train|sweep|fit-curve|model-fit|model fit|runs|model-card|teach|specs|teach-export|assist-export|tool-traces|probe|heldout|heldout-compare|assist-teach|text-export|planner|g2p|judge|judge-report|judge-export|judge-agree|quality-fit|quality-score|diff-score|logit-cache|decide|tok-train|tok-eval|tok-fallback|tok-v2|qat-check|recurrent-check|recurrent-e4|moe-bakeoff|pack-study|rom-capacity-study|sealed-check|overlap-scan|queue [--backend cuda|cpu] [--parent models/stories260K.bin] [--out file]".into()),
    }
}

/// Read what a checkpoint writes: `sample --model ckpt.bin [--prompt text]
/// [--tokens 200] [--temperature 0.8] [--seed 1] [--count 3]`. Float forward
/// pass on the chosen backend (CPU by default); for reading only, never a
/// parity or quality gate.
fn sample(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or("cpu".into());
    let dev = device(&backend)?;
    let path = flag(args, "--model").ok_or("missing --model checkpoint")?;
    let ckpt = Checkpoint::parse(std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?)?;
    let tok = corpus::tokenizer(args)?;
    let prompt = flag(args, "--prompt").unwrap_or_default();
    let max: usize = flag(args, "--tokens").and_then(|v| v.parse().ok()).unwrap_or(200).min(ckpt.shape.context - 1);
    let temp: f64 = flag(args, "--temperature").and_then(|v| v.parse().ok()).unwrap_or(0.8);
    let count: usize = flag(args, "--count").and_then(|v| v.parse().ok()).unwrap_or(3);
    let mut state: u64 = flag(args, "--seed").and_then(|v| v.parse().ok()).unwrap_or(1) | 1;
    let flat = model::upload(&ckpt.families(), &dev);
    let p = Params::view(&flat, ckpt.shape);
    let mut out = String::new();
    for n in 0..count {
        let mut ids: Vec<u16> = tok.encode(&prompt, true, false);
        let start = ids.len();
        while ids.len() < start + max && ids.len() < ckpt.shape.context {
            let t = ids.len();
            let x = Tensor::<2, Int>::from_data(TensorData::new(ids.iter().map(|&i| i as i64).collect::<Vec<_>>(), [1, t]), &dev);
            let logits = model::forward(&p, x, &Rope::new(t, &ckpt.shape, &dev));
            let last: Vec<f32> = logits.slice(t - 1..t).into_data().iter::<f32>().collect();
            let next = if temp <= 0.0 {
                last.iter().enumerate().fold((0, f32::MIN), |a, (i, &v)| if v > a.1 { (i, v) } else { a }).0
            } else {
                let m = last.iter().cloned().fold(f32::MIN, f32::max) as f64;
                let w: Vec<f64> = last.iter().map(|&v| ((v as f64 - m) / temp).exp()).collect();
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let mut r = (state >> 11) as f64 / (1u64 << 53) as f64 * w.iter().sum::<f64>();
                w.iter().position(|&v| { r -= v; r <= 0.0 }).unwrap_or(w.len() - 1)
            };
            // EOS ends a document; a BOS after text starts the next one.
            if next == 2 || (next == 1 && ids.len() > start) {
                break;
            }
            if next == 1 {
                continue;
            }
            ids.push(next as u16);
        }
        let mut text = Vec::new();
        for (k, &id) in ids.iter().enumerate().skip(1) {
            let piece = &tok.vocab[id as usize];
            // Byte-fallback pieces look like <0x0A>.
            if let Some(b) = (piece.len() == 6 && piece.starts_with(b"<0x") && piece.ends_with(b">"))
                .then(|| u8::from_str_radix(std::str::from_utf8(&piece[3..5]).unwrap_or("x"), 16).ok())
                .flatten()
            {
                text.push(b);
                continue;
            }
            text.extend_from_slice(if k == 1 { piece.strip_prefix(b" ").unwrap_or(piece) } else { piece });
        }
        out.push_str(&format!("--- sample {} ({} tokens)\n{}\n", n + 1, ids.len() - start, String::from_utf8_lossy(&text)));
    }
    Ok(out)
}
