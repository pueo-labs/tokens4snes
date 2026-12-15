//! Optional GPU trainer for stock-fit Tokens4SNES students (decision D21).
//!
//! Its output is the same llama2.c float file the CLI already converts,
//! evaluates and replays, so every native parity gate applies unchanged.
//! Parity with the CLI's CPU reference is checked by `check` and `smoke`.

mod assist;
#[path = "../../assistant_decode.rs"]
mod assistant_decode;
#[path = "../../assistant_tools.rs"]
mod assistant_tools;
mod bpe;
mod ckpt;
mod corpus;
mod decide;
mod fallback;
mod g2p;
mod judge;
mod model;
mod planner;
mod queue;
mod runs;
mod sealed;
mod teach;
mod tok;
mod train;

use burn::tensor::{Device, Int, Tensor, TensorData};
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
        "vulkan" => Device::vulkan(burn::tensor::DeviceKind::DefaultDevice),
        #[cfg(feature = "metal")]
        "metal" => Device::metal(burn::tensor::DeviceKind::DefaultDevice),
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


/// Training throughput: full 64-token windows of synthetic IDs, forward,
/// backward and one SGD step per batch. Reports scored tokens per second.
/// `--shape DIM,HIDDEN,LAYERS,HEADS,KV_HEADS` times seeded random weights
/// of that shape instead of the parent.
fn bench(args: &[String]) -> Result<String, String> {
    let backend = flag(args, "--backend").unwrap_or(default_backend().into());
    let dev = device(&backend)?;
    let (shape, families) = match flag(args, "--shape") {
        Some(text) => {
            let shape = Shape::parse(&text, 512)?;
            (shape, train::init_scratch(&shape, 1))
        }
        None => {
            let parent = load_parent(args)?;
            (parent.shape, parent.families())
        }
    };
    let rows: usize = flag(args, "--batch").map_or(Ok(256), |v| v.parse()).map_err(|_| "--batch")?;
    let steps: usize = flag(args, "--steps").map_or(Ok(20), |v| v.parse()).map_err(|_| "--steps")?;
    let t = 64;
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
    let b = batch(&refs, 1.0 / (rows * (t - 1)) as f32, &dev);
    let rope = Rope::new(t - 1, &shape, &dev);
    let mut flat = leaves(&families, &dev);
    // One warm-up step compiles and autotunes the kernels.
    let warm = loss_of(&flat, shape, &b, &rope);
    flat = sgd_step(flat, warm, 0.0)?.0;
    let start = Instant::now();
    let mut last = 0.0;
    for _ in 0..steps {
        let loss = loss_of(&flat, shape, &b, &rope);
        let (next, norm) = sgd_step(flat, loss, 0.0)?;
        flat = next;
        last = norm;
    }
    let s = start.elapsed().as_secs_f64();
    let tokens = (steps * rows * (t - 1)) as f64;
    Ok(format!(
        "backend {backend}: shape {}, {} trainable, batch {rows}x{t}, {steps} steps in {s:.3}s, {:.0} scored tokens/s, {:.1} ms/step (grad norm {last:.4})",
        shape.label(),
        shape.trainable(),
        tokens / s,
        1000.0 * s / steps as f64
    ))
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
    let result = match args.first().map(String::as_str) {
        Some("queue") => queue::run(&args[1..]),
        Some("__queue-worker") => queue::worker(&args[1..]),
        _ => dispatch(&args),
    };
    match result {
        Ok(msg) => println!("{msg}"),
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
        Some("decide") => decide::run(args),
        Some("tok-train") => bpe::train(args),
        Some("tok-eval") => bpe::eval(args),
        Some("tok-fallback") => fallback::run(args),
        Some("sealed-check") => sealed::run(args),
        _ => Err("usage: tokens4snes-train check|smoke|bench|decide|tok-train|tok-eval|sealed-check|queue [--backend cuda|cpu] [--parent models/stories260K.bin] [--out file]".into()),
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
