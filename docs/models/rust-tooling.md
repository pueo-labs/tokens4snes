# Rust ML tooling and the trainer: state of the art and gaps

> **Status.** Assessment of December 12, 2026, from reading the code, the docs, crates.io and upstream release notes. No builds or jobs were run for it. Training rates are host GPU rates, not console speeds, and carry no parity tier. The ranked list in section 7 is a proposal; the issues that track it are listed in [model-program.md](model-program.md). Where this page disagrees with the [start-here page](README.md), the start-here page wins.

Scope: read-only assessment of `tools/tokens4snes-train` and the model pieces of `tools/tokens4snes-cli`, against the current Rust ML ecosystem. No builds or jobs were run. Versions are from crates.io (queried 2026-12-12) and the upstream release notes and docs linked below. Every throughput figure below is a host GPU training rate, not a console speed, and carries no parity tier.

## 0. Short answer

- **Stay on Burn.** It is the only Rust framework with all of these: real autodiff training, a custom kernel language (CubeCL), op fusion, autotune, graph capture, DDP, and first-class Windows plus CUDA. candle and tch-rs are credible but each loses on something we need (candle: training and fusion are thin; tch-rs: libtorch is a large C++ runtime, which breaks the spirit of the Rust-only rule). dfdx and luminal are not options in late 2026.
- **The trainer is overhead-bound because of how it drives Burn, not because of Burn.** The hand-rolled AdamW is about 60 small tensor ops per step over 11 families, the loss and gradient norm are read back to the host every step (a full sync), batches are built on the CPU in the critical path, and the forward pass is eager with no capture. Fixing those, then packing several models per process, is worth more than any framework change.
- **The biggest quality gap is not GPU speed.** It is that the trainer optimizes and selects in float while the console runs integer. The integer reference (`ref_model.rs`) handles only the stock `stories260K` shape, there is no fake-quant or QAT in `model.rs`, and `score` and `heldout` are float only. An elite pipeline trains with the cartridge's quantizer in the loop and selects checkpoints on the integer path.

## 1. Survey of Rust ML options (December 2026)

| Project | Version (crates.io) | Training | Custom kernels | Fake-quant / QAT | Determinism | Tiny-model overhead | Windows + CUDA |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Burn** (tracel-ai) | 0.22.1 stable (20 Oct 2026); 0.23.0-pre.3 (30 Nov 2026) | Full autodiff, `burn-train` Learner, LoRA/QLoRA, parameter groups, multiple optimizers, gradient accumulation, DDP | CubeCL `#[cube]` kernels in Rust, plus backend extensions that fusion can now generate code for (#5673) | No built-in QAT. Fake-quant by hand with the STE `x + (q(x) - x).detach()` pattern, reusing `burn_tensor::quantization` helpers (Discussion #5107). Quantized autodiff ops landed in 0.22 (#5317), AbsMean ternary calibration (#4989) | 0.23 adds explicit per-op random keys (breaking change to seeded sequences). CUDA matmuls use TF32 by default, so GPU runs are not bit-reproducible; our own `check` already allows for this | Fusion (element-wise, reduce, concat), autotune with on-disk cache, and `burn::tensor::capture(device, closure) -> Graph` for replay. Capture is backed by CUDA graphs on CUDA and HIP, and by recorded dispatch on wgpu | Yes. CUDA via cudarc; we already run it on the 4090 |
| **CubeCL** | 0.11.4 | n/a (kernel layer) | `#[cube]` Rust functions JIT-compiled to PTX (LLVM path or `cuda-cpp`), HIP, MSL, SPIR-V/WGSL, CPU LLVM | Kernel writer can implement any quantizer exactly | Kernel-level, under our control | Autotune, `environment::bundle()` to ship a warm tune cache, compile-only mode | Yes |
| **candle** (Hugging Face) | candle-core 0.11.1 (31 Oct 2026) | `candle-nn` with a `VarMap` and basic optimizers; most use is inference | Custom ops, embedded CUDA kernels, opt-in `cutile` JIT kernels in Rust, FlashAttention v2/v3 crates | GGUF / llama.cpp quant types for inference; no QAT | Not documented | Eager, no general fusion or graph capture | Yes, with DLL caveats |
| **tch-rs** | 0.27.0 (10 Nov 2026), needs libtorch 2.15.0 | Everything PyTorch has | Through libtorch / custom C++ | PyTorch's fake-quant ops are reachable | PyTorch's deterministic mode | CUDA graphs exist in libtorch but are not exposed in tch's docs | Yes, MSVC toolchain only, debug/release ABI pitfalls |
| **dfdx** | 0.13.0, last release July 2023 | Compile-time shapes | Hand CUDA | No | n/a | n/a | Abandoned in practice |
| **luminal** | 0.2.0 on crates.io (March 2024, marked out of date upstream); git main active | Inference focus; no training story in the README | Search-based compiler over 15 primitive ops with egglog rewrites | No | n/a | Ahead-of-time whole-graph compile, so in principle no launch overhead | CUDA "lite" backend |
| **cudarc** | 0.19.10 (24 Sep 2026) | none (driver, NVRTC, cuBLAS bindings) | Raw PTX / NVRTC | DIY | DIY | Exposes CUDA graphs and streams directly | Yes |
| New 2025 to 2026 frameworks (axonml, TenfloweRS, ferrotensor, peregrine-ml, rusty-gradients, neuralrs) | 0.1 to 0.6 | Toy to early | wgpu or hand CUDA | No | No | Unknown | Mixed |

Verdict: Burn is the only choice that satisfies D21 and the "Rust only" rule while giving fusion, capture, custom kernels and DDP. cudarc is the escape hatch if one specific kernel (for example a fused AdamW over a flat parameter buffer, or a fused fake-quant matmul) must be hand-written, but CubeCL covers that inside Burn. Nothing new in 2025 to 2026 is close to production use.

Sources: [Burn releases](https://github.com/tracel-ai/burn/releases), [Burn v0.22.0 notes](https://github.com/tracel-ai/burn/releases/tag/v0.22.0), [Migrating to Burn 0.22](https://burn.dev/books/burn/migrating-to-0.22.html), [`burn::tensor::capture`](https://docs.rs/burn/0.22.1/burn/tensor/fn.capture.html), [Burn issue #5772 (graph capture memory)](https://github.com/tracel-ai/burn/issues/5772), [CubeCL](https://github.com/tracel-ai/cubecl), [CubeCL issue #2470](https://github.com/tracel-ai/cubecl/issues/2470), [Burn Discussion #5107 (QAT by hand)](https://github.com/tracel-ai/burn/discussions/5107), [candle](https://github.com/huggingface/candle), [tch-rs](https://github.com/LaurentMazare/tch-rs), [luminal](https://github.com/luminal-ai/luminal), crates.io API for all versions.

Caveats to verify on our machine before relying on them: (a) whether `capture` composes with autodiff backward in 0.22.1 (the docs do not say; the docs say allocation is not allowed during capture, so the whole step including the optimizer must be allocation-stable); (b) the exact CUDA driver floor for CubeCL 0.11 (not stated in the README).

## 2. Getting tiny-model training off the overhead floor

The measured 143K tok/s (1.1M params) versus 129K tok/s (3.5M params) at batch 256 x 256 says the step time is nearly independent of model size: the GPU is waiting on launches and syncs. At 1.1M params, 6 x N x tokens per second is about 0.9 TFLOP/s, roughly 1% of the 4090's FP32 peak.

What our code does today, from `tools/tokens4snes-train/src/train.rs`:

1. **Per-step host sync.** Lines that `Tensor::cat(vec![loss.inner(), sq], 0).into_data()` force the CPU to wait for the whole step every update, so the next step's kernels cannot be queued while this one runs.
2. **Unfused optimizer.** AdamW is written as separate tensor ops per family (`mi * 0.9 + g * 0.1`, `vi * 0.95 + g*g*0.05`, bias correction, sqrt, divide, weight decay, `from_inner`, `require_grad`), so about 11 families x 6 to 8 ops. Fusion may merge some, but each family is a separate fusion stream.
3. **CPU batch build in the loop.** `rows` is assembled as `Vec<Vec<usize>>`, then converted to `i32` and uploaded each step, synchronously.
4. **Eager forward.** Per layer: RoPE as slice, mul, cat; GQA as `repeat_dim`; masked softmax over [b, heads, t, t]. No fused attention.
5. **Per-family grad-norm.** 11 `powf_scalar(2).sum()` reductions concatenated.

Ranked fixes, cheapest first:

| Fix | What Burn supports today | Expected effect |
| --- | --- | --- |
| Remove the per-step readback: keep the loss and norm on device, apply the clip factor on device (`clip = min(1, 1/norm)` as a tensor), and read the accumulated loss and a nonfinite flag only at log time | Plain tensor ops | Lets the CUDA stream run ahead; usually the single largest win for overhead-bound loops |
| One flat parameter buffer with views (we already store `Flat` per family; go to one buffer with offsets) and one fused AdamW kernel in CubeCL | `#[cube]` kernel or fusion on one tensor | Replaces about 70 launches with 1 to 3 |
| Prefetch thread for batches, pinned staging, upload of `u16` tokens with cast on device | std threads, Burn `from_data` | Hides host work |
| Graph capture of the whole step (forward, backward, optimizer) with fixed shapes | `burn::tensor::capture`; needs allocation-stable step; verify autodiff support | Removes residual launch cost; must be tested, see caveat above |
| Pack several models per process ("vmapped" models): add a leading model axis M to every family and use batched matmul `[M, N, d] x [M, d, out]` | Batched matmul and broadcast ops exist; no `vmap`, so write the model with the extra axis | Near-linear throughput gain for sweeps and seeds until the GPU saturates. The right tool for ASHA rungs and multi-seed runs |
| Larger effective batch per launch: 512 to 1024 sequences, with LR scaled and validated | Plain | Raises work per launch; quality must be checked against the 256 baseline |
| Mixed precision (bf16 matmul, f32 master weights and AdamW state) | bf16 training example and f32 grad-norm in 0.22; no autocast | Small gain at these widths; low priority, since we are launch-bound and must stay close to the int8 export |
| Fused attention for t up to 512 and head size 16 | Burn has attention ops with GQA on Flex; a CubeCL flash-style kernel is possible | Medium; matters more for the 3.5M shape and longer sequences |

The held-out generation leak per sequence length is consistent with autotune and allocator pools keyed by shape: every new `t` gets new tuned kernels and new pool buckets. The 64-token bucket workaround is the right pattern; the better fix is to stop generating on the GPU at all (see section 5, integer reference with a KV cache on the CPU).

## 3. Data pipeline

Today: `corpus.rs` `Split::read` does `std::fs::read` of `train.tok` and copies into a `Vec<u16>`, then `train.rs` builds a `Vec<(u32, u32, u16)>` window table and, for `--loss-on replies`, a `Vec<bool>` of one byte per token. That is why a run holds about 15 GB.

Elite pattern:

- **Memory-mapped shards** with `memmap2` 0.9.12: map `*.tok` as `&[u16]` (little-endian, aligned) and `*.idx` as `&[[u8; 12]]`. Zero copy, shared page cache between consecutive runs, near-zero resident set.
- **Precomputed artifacts on disk, also mapped:** the window table (`train.win`) and the reply mask as a bitset (`train.mask`, 1 bit per token, 8x smaller), each named by SHA-256 in the corpus manifest.
- **Deterministic sampling without a materialized permutation:** a keyed bijective permutation (a Feistel network over the window index, keyed by seed and epoch) gives the same order as today's Fisher-Yates, resumes at any step in O(1), and needs no `Vec<u32>` per epoch. Keep `xorshift64*` for compatibility or move to `rand_chacha` 0.10.0 (counter-based, seekable) if we accept a new dependency. Writing a 20-line Feistel needs no crate.
- **Packing instead of padding:** concatenate documents into full `seq` rows with a document-boundary attention mask (or reset positions), so every launch is full. Today windows are document-aligned and short documents pad, which wastes tokens at these batch sizes.
- **Streaming mixtures:** a mixture spec (corpus A weight w1, corpus B weight w2) sampled deterministically from (seed, step), for the curriculum in spec section 4.1.4.
- Parquet input already uses `parquet` 60.2.0; keep it at corpus build time only.

Recommended crates: `memmap2` (de facto standard, about 485M downloads), optionally `rand_chacha`. Nothing else is needed.

## 4. Experiment management

What exists in Rust: nothing comparable to W&B, MLflow or Optuna. `burn-train` has a TUI dashboard, metrics and checkpointers, but our trainer does not use the Learner. There is no maintained Rust ASHA or Hyperband crate. `tensorboard-rs` is stale (2022).

What we already have, and it is good: `config.txt` with the full `T4SADAMW1` line and corpus SHA, `log.tsv` per run, SHA-256 named checkpoints, write-once outputs (`write_new`), checksummed resumable state that refuses a changed configuration, teacher and judge manifests (`teach.rs`, `judge.rs`) with grammar and filter versions.

What we should write (small, Rust, no new crates beyond `serde_json`, already a dependency):

- **Run manifest** (`run.json`) per run: git revision, binary SHA-256, Burn and CubeCL versions, backend, driver and GPU name, corpus manifest SHA, tokenizer SHA, seed, full config, sealed-set digests (#88), and final checkpoint SHAs. This is the trainer half of the #104 package manifest.
- **Model card** generated from the manifest plus eval receipts (float BPB, integer BPB, held-out task scores with intervals from #96, parity result), as the README's "what a run must hand back" asks.
- **Results table:** a `runs` verb that scans run directories and prints one Markdown or TSV table (run, shape, tokens, float BPB, int BPB, held-out scores, status). Plain files, no database.
- **Sweeps:** an `ASHA` driver (successive halving, about 200 lines) that launches rungs through the job queue (section 6c) or packs rung members into one multi-model process (section 2). Spec 4.4 already asks for this.

## 5. Gap analysis of our tooling

### Already strong

- **End-to-end parity for the stock shape.** `console-bench --suite inference --emu --model ... --model-sha256 ...` converts, builds SlowROM and FastROM, and compares token IDs, all 1,360 KV bytes, final logits and layer checksums against the Rust integer reference on Snes9x and Mesen-S (`tools/tokens4snes-cli/src/console_bench.rs`, `emu.rs`, `convert.rs`, `ref_model.rs`). A GPU-trained student already passed this.
- **Gradient parity gates.** `check` and `smoke` in `tools/tokens4snes-train/src/main.rs` pin the Burn forward and backward to the CLI's float reference and an independent derivative fixture, with a documented TF32 tolerance and NaN-safe comparisons.
- **Reproducibility discipline.** Seeded init and order, byte-identical pause and resume (`--pause-after`, checksummed `state.t4s`, config-line guard), write-once checkpoints named by SHA-256 (`train.rs`).
- **Data provenance.** Hash-based splits independent of shard order (`corpus.rs`), sealed test bucket never exported, teacher and judge manifests with grammar and filter versions (`teach.rs`, `judge.rs`), local-only teacher and judge servers.
- **Shape-generic float trainer.** Any llama2.c v0 shape with GQA (`model.rs`, `ckpt.rs`), reply-only loss (`assist.rs` `reply_mask`), and a byte-normalized metric that matches the CLI decoder (`piece_bytes`).
- **Integer eval for the stock shape.** `tokens4snes-cli eval` reports float and integer bits per byte (`corpus_eval.rs`), and `decoding_eval.rs` compares decoding rules.

### Missing (ranked by impact on final console quality)

1. **Integer reference for any shape.** `ref_model.rs` imports fixed `DIM`, `N_LAYERS`, `VOCAB` from `convert.rs`, so the 1.1M and 3.5M students have no integer path, no `eval`, no `console-bench`. Every non-stock result today is float only, which the spec (4.1.7) says must never promote a model.
2. **Quantization in the training loop.** No fake-quant of weights (per-row int8 as `convert.rs` does it) or activations (the `quantize_vec_i16` rule) in `model.rs`, and no ternary STE path for the design default. Post-hoc int8 error is not measured during training, so checkpoint selection can pick a model that degrades most when quantized.
3. **Distillation.** Spec 4.1.3 makes logit KD the cheapest quality lever (arch-experiments: KD and n-gram tables stack). The trainer has no teacher-logit loss and no top-k logit cache format.
4. **The design-default architecture.** The trainer only builds the llama2.c transformer. The recurrent core, untied head and hashed n-gram tables (the measured winner in `docs/models/arch-experiments.md`) exist only as unpublished scratch code. This is blocked on #87 kernel receipts for the cartridge, but the host side can proceed.
5. **Uncertainty.** No intervals on any figure (#96). Promotion on small differences needs a seeded bootstrap.
6. **Run manifest, model card, results table, sweeps** (section 4), and the #104 package contract on the trainer side.
7. **A local job queue** (section 6c).

### Weak

- **Throughput:** overhead-bound loop (section 2).
- **Memory:** 15 GB per run from copying the corpus and the window table (section 3).
- **Held-out generation:** `assist.rs` `greedy` recomputes the full prefix every token with no KV cache on the GPU, which is quadratic, and is where the shape-keyed leak appeared. It is also float, so it does not measure what the console will say.
- **Float versus integer selection:** `score` (float BPB on the training corpus) and `eval` (integer BPB on the TinyStories fixture) measure different corpora, so there is no same-windows float versus integer gap per checkpoint.
- **Double rounding in the activation quantizer** (#94) is a known accuracy loss in the integer rule that every student inherits.
- **Teacher runtime note:** `teach.rs` documents mistral.rs as the local server while D23 names llama.cpp first; the manifest records the runner either way, but the docs should agree.

### The integer-exact evaluation path, as it should be

1. Generalize `ref_model.rs` to a `Shape` (dims, layers, heads, kv heads, context), keeping the stock path byte-identical (its T0 receipts must not move).
2. `eval-int --corpus DIR --models ...` on the training corpus dev split with the same windows as `score`, printing float BPB, integer BPB, their gap, top-1 agreement and KL, each with a bootstrap interval (#96). Multithreaded over windows on the CPU; no GPU needed, so it can run between GPU jobs.
3. `heldout` re-pointed at the integer reference with an incremental KV cache: exact, linear in length, no GPU memory, and it reports what the cartridge will actually emit.
4. Parity receipts: for the promoted checkpoint only, `console-bench` on both cores and both mappings. For non-stock shapes this needs `convert` and the 65816 kernels to accept the shape (#104), which is the long pole.

## 6. Rented compute, results per GPU-hour, and a local job queue

### 6a. Running the Burn trainer unchanged on a rented Linux GPU, and on several GPUs

- **Build.** Build on Linux (or in the WSL Ubuntu already used for console-bench) with `--release --features cuda`, target `x86_64-unknown-linux-gnu`. A fully static musl binary is not practical with CUDA because the driver library (`libcuda.so`) is always loaded from the host; cudarc links the CUDA libraries at run time, so the binary itself carries no CUDA toolkit. Ship one glibc binary built on an older distro base (for example Ubuntu 22.04) so it runs on most rental images. Verify the minimum driver for CubeCL 0.11 with `check --backend cuda` and `smoke` on the box before any paid hour is spent; that is a 1 minute parity gate we already own.
- **Autotune cache.** Run once, then ship the CubeCL tune cache (or `cubecl::environment::bundle()`) with the binary for the same GPU model, so the first paid minutes are not spent autotuning.
- **Data shipping.** Ship the prepared corpus directory (`*.tok`, `*.idx`, `manifest.tsv`) and the tokenizer, never parquet or teacher text. Check SHA-256 on arrival against `manifest.tsv` (the trainer already hashes the manifest into the config line). Teacher data is regenerated locally per D23 and never uploaded; only the token files go.
- **Preemption.** Resume already works and is byte-exact. Add: a `--checkpoint-every` independent of `--eval-every` (cheap state saves every few minutes), SIGTERM handling that saves state and exits, and an rsync of `state.t4s` plus `log.tsv` to the owner's machine after each save. Spot instances then lose at most one save interval.
- **Deterministic manifests.** The run manifest (section 4) records GPU model, driver, CUDA runtime, Burn and CubeCL versions and binary SHA. GPU float runs are not bit-identical across machines (TF32), and that is acceptable by owner direction because only the integer export is verified byte for byte.
- **Multiple GPUs.** Burn supports data-parallel training today: 0.19 (Oct 2025) introduced multi-GPU gradient sync, and 0.22 provides `ExecutionStrategy::ddp(devices, DistributedConfig { .. })` for the Learner and `burn::tensor::distributed` with `DistributedContext` and `all_reduce` for custom loops ([migration guide](https://burn.dev/books/burn/migrating-to-0.22.html), [v0.22.0 notes](https://github.com/tracel-ai/burn/releases/tag/v0.22.0)). Our loop is custom, so it would call `all_reduce` on the gradient buffer. For our model sizes, however, DDP is the wrong tool: one 4090 is mostly idle. Several independent runs or packed models per GPU (one process per GPU, no communication) beat DDP on results per GPU-hour. Use DDP only if a single run ever becomes compute-bound.

### 6b. Results per GPU-hour

- **WSD schedule (warmup, stable, decay).** Replace the fixed cosine with warmup then constant LR, plus a short decay branch (10 to 20% of steps) that can start from any saved stable checkpoint. One long stable run then yields final-quality models at many token budgets, and continuing training never needs a restart. Cosine stays available for comparison. Effort is small in `Config::lr_at`, plus a `--decay-from state` option.
- **Small-run extrapolation for early stopping.** Fit a power law plus floor, L(t) = a t^-b + c, to the dev curve in `log.tsv` and stop or demote runs whose predicted final loss cannot beat the incumbent by more than its interval. This is what ASHA does implicitly; an explicit fit lets a paid run stop as soon as the answer is known.
- **Pack several tiny models per GPU** (section 2): seeds, LR points or shapes of one rung in one process. This is the main lever for sweeps.
- **Cheap eval on the CPU between runs:** integer `eval-int` and `heldout` on the CPU (section 5) while the GPU trains the next job, so GPU time is only spent on gradient steps. Today `evaluate` runs on the GPU inside the training loop; keep a small float dev check there and move the full suite out.
- **Do not re-tokenize or rebuild on the rented box**, and pre-warm autotune (6a).

### 6c. Strict one-heavy-job-at-a-time queue on the local machine

The owner requires sequential heavy jobs; parallel runs were killed for memory. A Rust verb is preferable to a shell script so it obeys the same manifest and write-once rules.

- `tokens4snes-train queue add -- <verb and args>` appends a line to `queue.tsv` (id, time, argument vector, state).
- `tokens4snes-train queue run` takes an exclusive lock file (create-new on `queue.lock` holding the PID; stale lock detection by PID), pops the oldest pending job, runs it as a child process with stdout and stderr to `jobs/<id>.log`, records exit code and wall time, and moves on. Only one runner can hold the lock, so two heavy jobs can never overlap.
- Jobs marked `light` (CPU eval of a finished checkpoint) may optionally run beside a heavy job only if a configured free-memory floor holds; default is strictly serial.
- Preflight per job: refuse to start if free RAM or VRAM is below the job's declared need (the corpus size is known from the manifest), and refuse while a teacher server is up when the job declares that it needs the GPU to itself.
- Resume: a killed runner leaves the job `running`; the next `queue run` restarts it, and the trainer's own resume makes that safe.

This is about 250 lines with only `std` and fits the repository rules.

## 7. Ranked tool improvements

Effort: S is up to 2 days, M is up to 1 week, L is 2 weeks or more. Rank is by expected impact on final console model quality per unit effort.

1. **Shape-generic integer reference and `eval-int`.** What: generalize `ref_model.rs` to any `Shape`; add `eval-int` on the corpus dev windows with float and integer BPB, gap, top-1 and KL. Why: the console runs integer; today non-stock students are selected on float. Effort: M. Depends on: #94 (adopt the single-rounding rule at the same time or right after), #104 for the package. Verify: stock path T0 receipts unchanged byte for byte; integer BPB for `stories260K` on the TinyStories fixture still 0.823991; a synthetic small shape matches a hand-computed fixture.

2. **Quantization-aware training (int8 now, ternary next).** What: fake-quant in `model.rs` that reproduces `convert.rs` per-row int8 weights and the activation quantizer exactly in the forward pass, STE backward; a `--qat-from` step switch; later an AbsMean ternary path for the design default. Why: removes the float to int gap at the source; spec 4.1.2. Effort: M. Depends on: 1 (to measure the gain on the integer path), #94. Verify: with QAT on, Burn forward logits equal the integer reference logits on fixtures within dequantization rounding; integer BPB gap shrinks on `eval-int` with bootstrap intervals that do not overlap.

3. **Strict local job queue** (6c). Why: protects every other run from memory kills and lets eval and training alternate unattended. Effort: S. Depends on: none. Verify: unit tests for lock acquisition, stale lock, resume of a `running` job; a two-job smoke where the second starts only after the first exits.

4. **Overhead fixes in the training step.** What: no per-step readback, on-device clipping and nonfinite flag, single flat parameter buffer with a fused CubeCL AdamW, prefetch thread, then try `burn::tensor::capture` for the whole step. Why: 2 to 5 times more tokens per GPU-hour is plausible from launch-bound starting points (estimate, to be measured with `bench`). Effort: M. Depends on: none. Verify: `check` and `smoke` pass unchanged; a resumed run still reproduces checkpoints byte for byte on CPU; `bench --shape` before and after on the 4090 with setup recorded.

5. **Logit distillation with a cached teacher.** What: a KD loss term (alpha, tau) and a top-k teacher logit cache (memory-mapped) from `stories260K` or a larger same-tokenizer parent. Why: arch-experiments shows KD helps and stacks with n-gram tables; it costs nothing on the console. Effort: M. Depends on: 7 for the cache format. Verify: `eval-int` improvement with intervals over a no-KD control at equal tokens and seeds.

6. **Memory-mapped corpus, mapped window table and bitset reply mask, Feistel order.** Why: from about 15 GB to near zero resident per run, which is also what makes the queue and rented boxes practical. Effort: S. Depends on: none. Verify: identical batches step for step versus the current loader (hash the token stream of the first N batches); resident memory measured.

7. **Run manifest, model card and `runs` results table.** Why: every promotion needs traceable receipts; it is the trainer half of #104. Effort: S. Depends on: #104 field list, #88 digests. Verify: manifest round-trips; the table reproduces the numbers in `log.tsv`; CI test on a tiny CPU run.

8. **Intervals everywhere (#96)** in `score`, `eval-int`, `heldout`, judge reports. Why: avoids promoting noise. Effort: S. Depends on: 1. Verify: bootstrap on a fixed seed is deterministic; a known A versus A comparison yields an interval covering zero.

9. **Integer `heldout` with a KV cache on the CPU.** What: move held-out generation to the integer reference with incremental decoding and threads. Why: measures what the cartridge will say; removes the GPU leak and quadratic recompute. Effort: S once 1 exists. Depends on: 1. Verify: stock-shape generations equal `console-bench` token IDs for the same prompt; runtime and memory measured.

10. **WSD schedule plus decay branches and loss-curve extrapolation.** Why: one stable run serves many budgets; early stopping on fitted curves saves GPU-hours, which matters most for any paid run. Effort: S. Depends on: 7 for logging. Verify: a decayed branch from a stable checkpoint matches or beats a cosine run at equal tokens on `eval-int`; extrapolation error measured on completed runs.

11. **Packed multi-model training plus an ASHA driver.** What: a model axis M over all families, one process trains M seeds or configs; ASHA promotes rung survivors through the queue. Why: the spec 4.4 search becomes hours, not days, on one 4090. Effort: L. Depends on: 3, 4, 7, 10. Verify: each packed member's checkpoint equals the same config trained alone on CPU (bit-exact on CPU, within TF32 tolerance on CUDA); ASHA ranking agrees with full runs on a small held-out set of configs.

12. **Rented-box kit.** What: Linux release build recipe, tune-cache bundling, `--checkpoint-every`, SIGTERM save, arrival hash check, rsync of state. Why: lets a frugal paid run use every minute and survive preemption. Effort: S. Depends on: 6, 7. Verify: a local Linux (WSL) run killed with SIGTERM and resumed reproduces the uninterrupted checkpoints on CPU; `check` and `smoke` pass on the rented GPU before training. DDP is deliberately not on this list; revisit only if a single run becomes compute-bound.

Later, after #87 receipts: the recurrent ternary family with hashed n-gram tables in `model.rs`, constrained-mask training (spec 4.1.6), and the cartridge side of #104 for non-stock shapes so `console-bench` parity covers every promoted model.
