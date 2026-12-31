# Training playbook: from data to a two-emulator receipt on one RTX 4090

> **Status.** Operating guide, December 12, 2026. It turns the research pages in this directory into defaults, commands and checks. Commands marked **today** were checked against the trainer and CLI source; everything marked **planned** does not exist yet. Training rates are host GPU rates, not console speeds. Every console speed or size for a custom model is an estimate with no parity tier. This page supersedes [model-design-spec.md](model-design-spec.md) section 4 where the two disagree. Where this page disagrees with the [start-here page](README.md), the start-here page wins. Model types, capacity budgets, the flagship design and the order of work are in [model-program.md](model-program.md).

Use this page with [Make your own model](make-your-own.md), which walks one stock-shape model through every step with commands that ran end to end. This page covers every model type, says which default to use and why, and lists the experiments that would change a default.

Section references look like "pre 2.4": `pre` is [pretraining-and-distillation.md](pretraining-and-distillation.md), `post` is [post-training.md](post-training.md), `quant` is [quantization-and-cores.md](quantization-and-cores.md), `tools` is [rust-tooling.md](rust-tooling.md), `agent` is [agentic-system.md](agentic-system.md), `carts` is [cartridge-slate.md](cartridge-slate.md), `spec` is [model-design-spec.md](model-design-spec.md).

## 1. Ground rules

1. **One heavy job at a time on the training machine.** Training, evaluation, the teacher server, a dataset download and an emulator bench never overlap. No model server runs during a download. Use one `queue` directory for local trainer jobs and end external jobs before draining it.
2. **Integer results promote. Float never does.** A float score chooses what to try next. Only the Rust integer reference and the two-emulator replay decide what ships.
3. **Never train on sealed text.** That means everything under `test/` that is a sealed set (#88), `test/painter/held-out-prompts.txt` and `test/assist/probes.tsv`. Pass sealed texts to `corpus --exclude`. Run a sealed set once per candidate and log its digest.
4. **Nothing heavy is committed.** No weights, corpora, teacher output, ROM images or run directories in the repository. Name a model by the SHA-256 of its checkpoint.
5. **No paid or rented compute without the owner's explicit approval.** Decision D23 ([decisions.md](../decisions.md)) allows no hosted teacher calls for now and caps any later approved hosted teacher use at 50 US dollars in total. The owner's direction is local first: ask for any spend only after the recipe is validated locally. Rented GPUs are a new spend and need their own approval.
6. **Teachers are Apache-2.0 open weights on loopback only.** `teach`, `judge` and `assist-teach` refuse any server address that is not loopback. Record runner, release, weights revision and quantization in every manifest (D23).
7. **Two holds.** No architecture lock-in until the kernel receipts (#87) report. No QAT export until the single-rounding quantizer (#94) lands.
8. **Every speed sits beside its parity tier.** A host training rate is labeled as one. A console figure without a receipt is "estimate, no parity tier".
9. **The author never certifies their own work.** CI or an independent reviewer does. Never weaken a check to get green.
10. **One variable at a time, and keep every result,** including failures. Screen with 2 seeds; use 3 seeds for anything that promotes a model or fixes an architecture (pre 7 and post 7 use 2, quant 8 uses 3; the stricter number applies when the result is hard to undo).

**Terms used below.** Parity tiers T0 to T3 are the ladder in [ROADMAP.md](../../ROADMAP.md) (kernel, layer, token, model fidelity). QAT is quantization-aware training; SFT is supervised fine-tuning on chat and tool traces. WSD is a warmup, stable, decay learning-rate schedule. ASHA is asynchronous successive halving: start many arms and stop the weak ones early. KTO, ORPO and DPO are preference-tuning losses (KTO learns from single good or bad labels, ORPO and DPO from chosen and rejected pairs); GRPO is a policy-gradient method that scores a group of samples against each other. Canon taps are short weighted sums of neighbouring token states with a residual. A STEM table replaces a feed-forward up-projection with a token-indexed table in ROM (it is also the name of one science and technology data source). READ-lite is the arm of experiment X1 in which no routed expert runs while the model reads.

## 2. Tool map

Two Rust crates hold everything. `tools/tokens4snes-train` is the optional GPU trainer (D22; build with `--features cuda`, `rocm`, `vulkan` or `metal`, CPU otherwise). `tools/tokens4snes-cli` is the host CLI with the integer reference, the converter and the emulator harness.

```sh
cargo build --release --features cuda --manifest-path tools/tokens4snes-train/Cargo.toml
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
```

### 2.1 Verbs that exist today

The assistant verbs (`text-export`, `assist-export`, `assist-teach`, `probe`, `heldout`) and `--loss-on` are described with their results in [assistant.md](assistant.md).

| Verb | What it does | Key flags | Output |
| --- | --- | --- | --- |
| `tokens4snes-train check` | Gradient fixture: Burn forward and backward against the CLI float reference | `--backend`, `--parent` | pass or fail with the measured difference |
| `tokens4snes-train smoke` | Eight-row wiring run, 100 SGD updates, compared with the CLI | `--backend`, `--parent` | pass or fail |
| `tokens4snes-train bench` | Host training throughput on synthetic windows (not console speed), separating synthetic SGD from real AdamW | `--backend`, `--shape D,H,L,HEADS,KV`, `--batch` (256), `--seq` (64), `--steps` (20), `--adamw`, `--opt-layout families\|flat`, `--readback-every N` | warmup time, steady-state scored tokens/s, ms per step |
| `tokens4snes-train inspect`, `stats` | Parquet schema peek; row counts by format, audience and seed | `--input` | text report |
| `tokens4snes-train text-export` | Parquet `text` and `license` columns to plain pretraining text; drops paragraphs that cannot be shown | `--out`, `--sources`, `--licenses a,b`, `--min-bytes` (200), `--max-bytes` | text file, counts by license |
| `tokens4snes-train assist-export` | OpenAI-style `messages` JSONL to `User:` / `Call:` / `Result:` / `Bot:` conversations that fit the window | `--out`, `--sources`, `--max-tokens` (256), `--per-source`, `--too-long FILE`, `--probes FILE` (default `test/assist/probes.tsv`; required to exist) | conversations with a split-family line each, refusal counts, rewrite candidates. Never overwrites an output |
| `tokens4snes-train tool-traces` | Execute bounded host calls and replay deterministic training examples (#138, #141) | `--seed`, `--recipe`, `--exclude-export`, `--exclude-typed`, `--probes`, `--families`, `--tokenizer`, `--out` or `--verify` | Paired conversations, split counts, input, state and output digests |
| `tokens4snes-cli tool-intent` | Fit and [audit an integer tool selector](tool-intent.md) on synthetic traces | `fit`, `check`, `ask`, optional `--ranged` and `--varied` on fit and check, `--core` on check | Refitted model digest, collision floor, typed controls, optional native feature and score receipts |
| `tokens4snes-train assist-teach` | Local teacher shortens over-long reference answers to console length; resumable | `--candidates`, `--out`, `--count`, `--start`, `--parallel`, `--server`, `--temperature`, `--max-doc-tokens` (256), and the teacher's provenance, all required: `--teacher`, `--teacher-revision`, `--teacher-license`, `--runtime`, `--quant`, `--role`; `--export FILE --runs DIR...` | `gen.tsv`, `rejects.tsv` and a manifest per run, or one conversation file |
| `tokens4snes-train specs`, `teach`, `teach-export` | Deterministic briefs from a committed grammar and seed; strict `t4s-filter-3` filter (exact Q/A, exact item title, 30x4 `CHAT_REPLY_BOX` wrapping and `chat_font` glyph check); strict export with explicit `--revalidate` for older filter runs | `--seed`, `--start`, `--count`, `--parallel`, `--teacher`, `--teacher-revision`, `--teacher-license`, `--runtime`, `--quant`, `--role`, `--server`; export: `--out`, `--runs`, `--split dev`, `--revalidate` | `gen.tsv`, `rejects.tsv`, `manifest.tsv` (with filter revision and reject reason counts); text file |
| `tokens4snes-train judge`, `judge-report` | Local judge scores each teacher document against its brief, 1 to 5 on four axes, strictly requiring two lines (`SCORES:` and nonempty `WHY:`), pinning `model_id` and `text_sha256` per row; multi-run reports append paired bootstrap 95% intervals and power analysis | `--run`, `--model`, `--judge`, `--judge-revision`, `--judge-license`, `--runtime`, `--quant`, `--parallel`; report: `--runs` | `judge.tsv` (`t4s-judge-tsv-2`), `judge-manifest.tsv`, attempted/valid/unparsed counts, axis means, and paired comparisons |
| `tokens4snes-train judge-export`, `judge-agree` | Export a blinded owner labeling sheet (with optional shuffled double-label copy) and separate hidden key; validate judge agreement (Cohen's kappa, Scott's pi, leniency, length effect, swap consistency, dummy acceptance, self-preference bootstrap CI, power analysis, PASS/FAIL/INCOMPLETE gate) | export: `--runs DIR...`, `--out`, `--key`, `--double-out`, `--count` (300), `--seed`; agree: `--key`, `--labels`, `--labels2`, `--swaps`, `--dummies`, `--self-pref`, `--scale 100\|5` | blinded sheet, hidden key, and agreement gate report |
| `tokens4snes-train sealed-check` | Verify `test/sealed-manifest.tsv` digests, zero unclassified files under `test/`, sealed set structural invariants, zero dev/regression overlap, and scan training inputs for leaks | `[--manifest FILE]`, `[--check-input FILE...]` | pass or fail leak and digest report |
| `tokens4snes-train overlap-scan` | Scan exact and word n-gram (shingle) near-duplicate overlap between training corpora and dev, regression, panel, and sealed files (#303), plus planted positive/negative calibration fixtures | `--input FILE...`, `[--manifest FILE]`, `[--require-sealed-manifest]`, `[--ref FILE...]`, `[--roles LIST]`, `[--ngram 3]`, `[--threshold 0.5]`, `[--short-words 6]`, `[--short-threshold 0.75]`, `[--max-matches N]`, `[--fail-on-overlap]`, `[--json]`, or `--check-fixtures` | Overlapping pairs with both locations, per-file and per-role counts, or fixture calibration table |
| `tokens4snes-train corpus` | Tokenize, dedupe, split by content hash, check training inputs against `test/sealed-manifest.tsv` automatically (printing a warning notice when absent, or failing closed with `--require-sealed-manifest`), write prebuilt `*.mask` reply bitsets and provenance | `--input` (text file or parquet directory), `--out`, `--source`, `--revision`, `--license`, `--teacher`, `--teacher-license`, `--role`, `--exclude`, `--sealed-manifest`, `--require-sealed-manifest`, `--max-docs`, `--formats` | token splits, `*.mask` bitsets, and `manifest.tsv` |
| `tokens4snes-train train` | AdamW with pause, resume, evaluation journal, per-invocation segment log, memory-mapped corpus reader (`mmap` default), keyed Feistel sampler, deferred device readback, flat single-buffer AdamW, batch prefetch thread, WSD schedule with `--decay-from` cooldown branches, cooldown mixture upsampling, and online or cached forward-KL logit distillation | `--corpus`, `--run`, `--init` (`scratch` or `parent`), `--parent`, `--shape`, `--context`, `--seed`, `--steps`, `--batch`, `--seq`, `--lr`, `--wd`, `--eval-every`, `--eval-docs`, `--pause-after`, `--backend`, `--loss-on`, `--prompt-weight`, `--replay-corpus`, `--replay-rows`, `--corpus-loader mmap\|memory`, `--sampler legacy\|feistel`, `--readback-every N`, `--opt-layout families\|flat`, `--prefetch N`, `--schedule cosine\|wsd`, `--decay-frac`, `--decay-beta2`, `--decay-from STATE`, `--cooldown-corpus DIR`, `--cooldown-ratio F`, `--teacher-ckpt FILE` or `--kd-cache FILE`, `--kd-alpha F`, `--kd-temp F`, `--kd-entropy-gate H` | `config.txt`, `log.tsv`, `segments.tsv`, one checkpoint per eval, `state.t4s`, final `run.json` |
| `tokens4snes-train quality-fit`, `quality-score` | Hashed n-gram linear quality model (`T4SQUAL1`) trained on judge runs or labeled TSVs; assigns soft down-weights to the weakest slice without hard-dropping (#134) | fit: `--labels FILE` or `--runs DIR...`, `--out`, `--buckets`, `--epochs`, `--threshold`; score: `--model`, `--input`, `--out`, `--downweight-frac` (0.15), `--low-weight` (0.25) | checksummed quality model; per-document quality probabilities and soft weights |
| `tokens4snes-train diff-score` | MiniPLM difference sampling scoring `train` documents by `L_ref - L_teacher` without touching `dev` or `test` (#134) | `--corpus`, `--teacher`, `--reference`, `--out`, `--keep-frac` (0.35), `--seq`, `--max-docs`, `--backend` | ranked per-document difference TSV |
| `tokens4snes-train logit-cache` | Build a SHA-256-verified memory-mapped top-k teacher logit cache (`T4SKD1`) for offline distillation (#135) | `--corpus`, `--teacher`, `--out`, `--top-k` (16), `--seq`, `--backend` | verified `.t4skd` top-k cache file |
| `tokens4snes-train packed-train` | Batched multi-model training along a leading model axis `M` with independent per-member seeds, learning rates, weight decays, masks, checkpoints, and `state.t4s` (bit-exact with isolated CPU runs on equal window lengths) | `--corpus`, `--runs DIR1,DIR2,...`, `--lrs`, `--seeds`, `--wds`, `--init`, `--shape`, `--steps`, `--pause-after`, `--batch`, `--seq`, `--eval-every`, `--loss-on`, `--sampler`, `--schedule`, `--readback-every`, `--backend` | standard per-member run directories verified by `runs --verify` |
| `tokens4snes-train sweep` | Budget-aware ASHA successive-halving driver promoting top `ceil(n/eta)` survivors strictly on dev loss (never touches sealed sets), via direct, `--packed`, or `--queue` execution; also power-law LR extrapolation (`--extrapolate-lr`) | `--dir`, `--corpus`, `--shape`, `--lrs`, `--seeds`, `--wds`, `--min-steps`, `--max-steps`, `--eta`, `--packed`, `--queue DIR`, `--check-budget --board --format --arch`, `--extrapolate-lr X1,LR1,X2,LR2,TARGET` | `sweep.tsv`, per-trial run directories, winner summary |
| `tokens4snes-train fit-curve` | Huber-loss scaling-law fit `L(D) = c + a * D^(-b)` with seeded bootstrap 95% CI and `--holdout` backtesting | `--points FILE` or `--runs DIR...`, `--target-tokens D`, `--holdout N`, `--resamples`, `--delta`, `--seed` | fitted parameters, target prediction with 95% CI, holdout MAE |
| `tokens4snes-train model-fit` (or `model fit`) | Reject shapes that violate SNES period-hardware budgets (low mirror, WRAM, SRAM, ROM by board and format, accumulator L1 bound) before training, or grid-search feasible shapes (estimates, no parity tier) | `--shape D,H,L,QH,KVH` or `--search`, `--board lorom-512k\|hirom-4m\|exhirom-6m`, `--format int8\|t3\|t4\|t5\|q2`, `--arch transformer\|recurrent`, `--positions`, `--ngram-kib`, `--untied-head` | feasibility verdict or ranked table of feasible shapes |
| `tokens4snes-train queue` | Strict FIFO with [resource checks](queue-preflight.md) and explicit recovery | `--dir PATH add [requirements] -- <verb and args>`, `--dir PATH list [--requirements]`, `--dir PATH cancel ID`, `--dir PATH retry ID`, `--dir PATH run` | `queue.tsv`, `jobs/ID.log`, saved working directory and arguments |
| `tokens4snes-train runs`, `model-card` | [Verify receipts](run-receipts.md), segment provenance, `#49` rights templates, and summarize local checkpoints | `runs --dir PATH [--json]`, `runs --verify RUN`, `runs --backfill RUN`, `model-card --run RUN [--eval FILE] [--sealed FILE] [--parity FILE] [--baseline TEXT] [--rights-out FILE]` | TSV or JSON inventory, development card, `#49` rights TSV |
| `tokens4snes-train score` | Float dev bits per byte for any checkpoints on one corpus, same windows as `train` | `--corpus`, `--models`, `--seq`, `--eval-docs`, `--backend`; `--loss-on replies` also prints the score on reply tokens alone | table |
| `tokens4snes-train sample` | Float sampling for reading only | `--model`, `--prompt`, `--tokens`, `--temperature`, `--seed`, `--count` | text |
| `tokens4snes-train probe` | Greedy float decode on `test/assist/probes.tsv`, stopped where the runtime would stop | `--models`, `--probes`, `--tokens` (120), `--positions` (256, the cartridge cache), `--show`, `--backend` | form and pass counts per kind |
| `tokens4snes-train heldout` | Float benchmark on the eligible export's test bucket | `--conversations`, `--models`, `--limit` (600), `--offset` (0), `--tsv` or `--case-tsv`, `--tokens` (120), `--positions` (256), `--backend` | Aggregate scores or one digest-pinned row per case |
| `tokens4snes-train heldout-compare` | Pair baseline and candidate case TSV files (single or multi-seed), resample families within each stratum, and list per-case lost/gained/unchanged transitions with case and family IDs (#304) | `--baseline`, `--candidate` or `--candidates [LABEL=]FILE...`, optional `--compare-decoders`, `--transitions`, `--lost-only`, `--f1-threshold` (0.5), `--transitions-out FILE`, `--json`, `--cases`, `--seed` (1), `--resamples` (2000) | Case and family counts, absolute scores, paired deltas with 95% intervals, per-stratum lost/gained summaries, and optional per-case transitions |
| `tokens4snes-cli eval-int` | Host float and int8 teacher forcing, same trainer dev windows | `--corpus DIR`, `--model`, `--model-sha256`, `--seq`, `--offset-docs`, `--eval-docs`, `--loss-on replies`, `--threads`, `--rounding`, `--fraction-bits`, `--residual-stats`, `--residual-guard` | BPB, gap, top-1 agreement, KL, intervals, partial-sum bounds, KV payload, clamps |
| `tokens4snes-cli probe-int` | Incremental greedy integer replies to fixed probes | `--model`, `--model-sha256`, `--probes`, `--tokens`, `--positions`, `--rounding`, `--fraction-bits`, `--residual-guard`, `--show` | Form, lexical pass, optional IDs and stop reasons |
| `tokens4snes-cli probe-cart` | Replay one stock-shape probe on both mappings and both cores | `--model`, `--model-sha256`, `--probes`, `--index`, `--tokens` | Checked prefix, decisions, cache, logits and native receipts |
| `tokens4snes-cli heldout-int` | Integer replies to the same held-out cases as the trainer | Same model and decoder flags, `--conversations`, `--offset`, `--limit`, `--case-tsv` or `--show` | Stratum scores or compatible case TSV |
| `tokens4snes-train tok-train`, `tok-eval` | Train a 512-piece BPE in the tok512 layout; bytes per token on the test bucket | train: `--input`, `--out`, `--coverage`, `--max-bytes`, `--vocab` (512 only); eval: `--tokenizer`, `--input` | tokenizer file, slot report, table |
| `tokens4snes-train tok-fallback` | [Compare reversible escape layouts](tokenizer-study.md#reversible-fallback-study) after pinned BPE | `--corpus DIR` for verified training IDs or `--text TEXT` with optional `--tokenizer FILE` | Counts by fallback ID, round trips and newly oversized documents |
| `tokens4snes-train tok-v2` | Versioned `T4STOK2` reversible escape codec (IDs 3..194, escape 195 + payload 131..194, 63 named wire control slots 196..258), streaming undo/save/truncation and constrained-mask checks, and exact two-level factored head branch-and-bound argmax verification (#136) | `slots`, `check [--text TEXT] [--tokenizer FILE]`, `factored-check` | slot layout table, round-trip report, or exact argmax verification |
| `tokens4snes-train planner`, `g2p`, `decide` | Host experiments for the picture planner (#73), the speech front end (#77) and decision models (#78) | see each module header | Markdown reports |
| `tokens4snes-cli eval` | Float and integer bits per byte, rows quantized as the cartridge does; stock shape only | `--corpus`, `--model`, `--model-sha256` | float BPB, integer BPB |
| `tokens4snes-cli console-bench --suite inference --emu` | Converts a checkpoint, builds SlowROM and FastROM, replays on Snes9x and Mesen-S, compares with the integer reference; stock shape only | `--model`, `--model-sha256` | token IDs, 1,360 KV bytes, 512 logits and layer checksums matched or not; frame counts |
| `tokens4snes-cli convert` | Checkpoint to cartridge tables | `--model`, `--tokenizer`, `--out`, `--dry-run`; `--allow-custom-hashes` for any checkpoint that is not the pinned one | packed tables |
| `tokens4snes-cli student-warmup`, `student-train`, `student-refine` | The older CPU stock-shape trainer; kept as the independent gradient reference | see `--help` text in `main.rs` | checkpoints |

### 2.2 What is strong and what is missing

Strong today (tools 5):

- **End-to-end parity for the stock shape.** One command takes a GPU-trained checkpoint to a byte-level comparison on two emulators and two mappings. A GPU-trained student has passed it.
- **Gradient parity gates.** `check` and `smoke` pin the Burn path to the CLI float reference and an independent derivative fixture.
- **Reproducibility.** Seeded init and order, byte-identical pause and resume, write-once checkpoints with their SHA-256 logged beside them, a config line that refuses a changed setting on resume.
- **Provenance.** Content-hash splits that never depend on shard order, a sealed test bucket that no verb exports, teacher and judge manifests with grammar and filter versions, loopback-only servers.

Missing, in order of damage to final console quality (tools 5):

1. **No native parity for the larger students.** Host int8 scoring and greedy generation cover the two tied tok512 shapes. A frozen package and native replay remain open.
2. **No quantization in the training loop.** No fake-quant, no ternary path, and post-hoc int8 error is not measured during training.
3. **No distillation loss.**
4. **Only the llama2.c transformer.** The recurrent core, untied head, n-gram tables and routed experts that the designs call for are not in the trainer.
5. **Partial interval coverage** (#96). The case comparator resamples families. Integer BPB currently resamples documents. Remaining work includes stock receipts, full machine provenance, sweep management and interrupted-job recovery (#124, #127).
6. **The bottleneck is still open.** The 1.1M and 3.5M shapes have similar update costs. The [controlled AdamW measurements](assistant.md#loss-readback-and-optimizer-layout-125) show little benefit from deferring loss reads or changing the parameter layout on this machine.
7. **A run holds about 15 GB of RAM** because the corpus and window table are copied (tools 3).

### 2.3 Planned verbs and trainer changes, ranked

Effort: S is up to 2 days, M up to 1 week, L 2 weeks or more (tools 7). Rank is expected effect on the shipped integer model per unit of work.

| Rank | Change | Why it ranks here | Effort | Depends on | Verified by | Issue |
| ---: | --- | --- | --- | --- | --- | --- |
| 1 | Shape-generic integer reference and `eval-int` (float BPB, integer BPB, gap, top-1 agreement, KL, bootstrap intervals, same windows as `score`) | Without it no non-stock model can be promoted | M | #94, #96, #104 | Stock T0 receipts unchanged byte for byte; `stories260K` integer BPB on the fixture still 0.823991; a small synthetic shape matches a hand-computed fixture | #121 |
| 2 | Bit-exact QAT contract: int8 fake-quant that reproduces `convert.rs`, then ternary and 2-bit (section 3, stage 7) | Removes the float to integer gap at the source; quant 1.2 | M | 1, #94; ternary export also #87 | Trainer forward logits equal integer-reference logits with 0 mismatches; exported codes equal last-forward codes byte for byte | #122, #123 |
| 3 | Interrupted-job recovery after preflight | Resume unattended runs safely | S | Queue and receipts | Inject failures between checkpoint, state, log and receipt writes and recover each without duplicated updates | #124 |
| 4 | Profile the remaining work before trying fused AdamW or graph capture | Under 0.4% spread in synthetic host AdamW rates across the measured cadence and layout combinations for each shape. Budget no gain. Host training only, no console parity. | M | none | Compare update distributions, peak memory, CPU resume and CUDA checkpoints at fixed clipping | #125 |
| 5 | Logit distillation: KD loss term and an online same-vocabulary teacher | Largest expected quality lever for extra compute; pre 3 | M | a trained teacher | PRE-E3 on `eval-int` with intervals | #135 |
| 6 | Memory-mapped corpus, mapped window table, bitset reply mask, Feistel order | About 15 GB to near zero resident per run; makes the queue and any rented box practical | S | none | Identical batches step for step against today's loader; resident memory measured | #126 |
| 7 | Extend run receipts with source revision, device, driver and segment provenance | Trace a resumed run end to end | S | #104 fields, #88 digests | Cross-check recorded evidence against two invocations and reject conflicting manifests | #127 |
| 8 | WSD schedule, `--decay-from` cooldown branches, mixture schedule for the cooldown, `L(D)` fit with Huber loss and bootstrap | One trunk serves many budgets and gives the data-scaling curve; pre 2 | S | 7 | PRE-E1 | #128 |
| 9 | Host `heldout-int` and `probe-int` use an incremental KV cache | One forward pass per consumed token. Validate against native IDs before promotion. | S | 1 | Legacy stock-shape generations equal `console-bench` token IDs for the same prompt | #121 |
| 10 | Prompt-token loss weight (`--loss-on` with a weight), counterfactual and distractor `Result:` generator | Needed for POST-E1 and POST-E3 | S | none (reply-only loss is on main) | Unit tests on the mask; POST-E1 | #142 |
| 11 | Recurrent ternary family in `model.rs`: token-shift gated recurrence, untied head, optional Canon taps, gated-delta recall head, STEM and n-gram tables | The design default for every custom language model | L | 1, 2; lock-in waits on #87 | QA-E1 to QA-E5 | #130 |
| 12 | MoE FFN with family routing from labels, hash and learned member routers, balance and flip-rate receipts | Informs the flagship shape (agent 2.6) | L | Use a small provisional four-weight llama proxy for X1 and X2 before P1 and P2. Require 11 and the packing decision for the final model. | X1, X2 | #131 |
| 13 | Turn-machine host reference (grammar, masks, wire codec, slot table, tool references) and the sealed agent benchmark | Every agent claim is judged by it; agent 9 item 1 | L | #88 conventions | Deterministic scoring reproduces; rules-only and MODEL OFF baselines logged | #139 |
| 14 | Packed multi-model training (a model axis over every family) and an ASHA driver | Sweeps and seeds in one process; spec 4.4 search in hours | L | 3, 4, 7, 8 | Each packed member equals the same config trained alone (bit-exact on CPU) | #129 |
| 15 | `cards`: fact cards, impact-ordered hashed index, binary fuse filter (carts 5.0 says Bloom; quant 6.4 prices the fuse filter lower per fact), question templates, #49 entries | Facts come from ROM, not weights; post 4.4 | M | Wikidata snapshot | POST-E4 | #146 |
| 16 | `memo`: memo tables and anchor states built by the integer reference, each entry verified | Instant replies that are provably the model's own; agent 6.5 | M | 1 | Every entry equals live integer output; a planted mismatch fails | #147 |
| 17 | Document scoring for difference sampling, and a hashed n-gram quality classifier | Data selection that serves every student; pre 1.2, 3.3 | M | 5 for the teacher | PRE-E4 | #134 |
| 18 | `typing-sim`: presses per word for each pad keyboard design with the real predictor | Settles the input design before any cartridge depends on it; carts 3.2 | S | none | Replays held-out sentences with the real predictor | #148 |
| 19 | Tokenizer unpin: `corpus`, `train` and the CLI accept a named tokenizer digest; `tok-train` reserves wire tokens | Needed before any vocabulary change; section 3 stage 1 | M | owner decision on a swap | PRE-E6, X3 | #136 |
| 20 | Rented-box kit: Linux build recipe, tune-cache bundle, `--checkpoint-every`, SIGTERM save, arrival hash check | Lets an approved paid run use every minute; tools 6a | S | 6, 7; owner approval before any use | A WSL run killed and resumed reproduces the uninterrupted checkpoints on CPU | #154 |

Not on the list on purpose: distributed data-parallel training. One GPU is mostly idle at these sizes, so packed models beat it (tools 6a).

### Before comparing trainer runs

Use a small synthetic `bench --backend cpu --shape 8,16,1,2,1 --seq 4 --batch 2 --steps 3 --adamw` run to exercise the optimizer without weights. CPU tests compare final reported gradient norms for family and flat layouts, reading back every 1, 2 or 10 steps. The final step must synchronize even when the interval exceeds the run. GPU profiles and full training remain separate experiments.

For `fit-curve`, choose one input form. Use a tab-separated tokens and loss file with `--points`, or pass directories containing `log.tsv` to `--runs`. Run logs require exactly one `tokens` and one `dev_bpb` column. Empty runs, malformed values, nonpositive token budgets and nonfinite losses fail. Keep each row within 64 KiB. Sort by token count before choosing the last N observations for `--holdout`. A budget shared by several seeds must stay together, leaving at least three distinct training budgets. Use a finite positive Huber delta and 1 to 100,000 bootstrap resamples. Compare the held-out errors before using the extrapolation.

### Save between evaluations

Add `--checkpoint-every N` to a direct `train` invocation to sync `state.t4s` after every N updates. N must be positive. This is an operational option. A restart can change the cadence without changing the learning schedule. Periodic saves retain the latest optimizer state. Only evaluation boundaries add a scored log row and a numbered model. A periodic save that coincides with evaluation uses the evaluation journal.

On Linux the standalone `train` command also installs a [SIGTERM handler](https://man7.org/linux/man-pages/man2/sigaction.2.html) when this option is present. The locked `libc` dependency supplies the platform ABI. The handler sets one atomic flag, leaving all tensor and filesystem calls to the training loop in accordance with [signal safety](https://man7.org/linux/man-pages/man7/signal-safety.7.html). Allow time for the current update, any evaluation and the save to finish. A cooperative stop reports the saved update and exits with status 143. Repeat the same command with the same run directory to resume. A completed run verifies its final receipt.

The signal hook is specific to a direct Linux invocation. The queue and packed trainer retain their existing lifecycle. SIGKILL and abrupt power loss can still interrupt a write. Static activation scales use a separately synced file. Keep the complete run directory together. Training loss after a restart covers the current segment of the evaluation interval. Dev results and cumulative transition counts span the run.

**Local rehearsal for [#154](https://github.com/pueo-labs/tokens4snes/issues/154).** Run `cargo test --locked --manifest-path tools/tokens4snes-train/Cargo.toml periodic_checkpoint`. On Linux an isolated test process receives SIGTERM at update three, after a periodic save at two. It checks the resumed exports at four and eight against a continuous run. A separate Linux CPU test used a local synthetic corpus and these options.

```sh
tokens4snes-train train --backend cpu --init scratch --shape 4,8,1,2,1 \
  --context 16 --seed 7 --steps 24 --batch 2 --seq 8 --eval-every 8 \
  --eval-docs 2 --prefetch 2 --readback-every 3 --checkpoint-every 3 \
  --corpus "$corpus" --run "$run"
```

An external SIGTERM after the first periodic save paused the process at update four. The resumed and uninterrupted runs had identical exports at updates 8, 16 and 24, identical dev scores, cumulative transition counts of 112, 223 and 334, and matching final optimizer bytes (SHA-256 `97928d36483dbd3459f92e927bea7a85959d0d6c527d8f53b4a9b48346bf3137`). This covers CPU resumption. Rental, external synchronization and GPU preemption are separate decisions.


## 3. The pipeline

Each stage lists its purpose, the default, the command, the check that must pass, the evidence to keep and the rule for moving on.

### Stage 0. Recipe and fit

- **Purpose.** Fix the use case, the board (4 MiB HiROM or 6 MiB ExHiROM, D24) and the budget row before any training.
- **Default.** Take the budget row from spec 1.2 or from [model-program.md](model-program.md). A shape is infeasible, not merely penalized, if it breaks one of: widest matrix input within the low-mirror cap (about 340 to 450 inputs for the three-per-byte kernel and 150 to 200 for four per byte, or tables in a long bank at a small cost per weight; estimates, [capacity-math.md](capacity-math.md) section 2), lookup tables plus stack, direct page and NMI state within 8 KiB, state within the WRAM allowance, resume state within the board's SRAM, ROM within the board, and the accumulator guard provable from activation clamps (spec 4.4).
- **Command.** Today: check a candidate shape or search within a board budget with `tokens4snes-train model fit --shape D,H,L,HEADS,KV --board hirom-4m --format t3 --arch recurrent` (or `--search`), then time host training throughput with `tokens4snes-train bench --backend cuda --adamw --opt-layout flat --readback-every 16 --shape D,H,L,HEADS,KV --seq 256` (host training rate, not console speed).
- **Check.** The recipe names its baseline, its sealed set and its ship bar before the first run.
- **Record.** The recipe as key=value text in the run directory.
- **Move on when** the shape passes every static check on the pessimistic cost band. Until #87 reports, every non-stock shape is host-only and provisional.

### Stage 1. Tokenizer

- **Purpose.** Choose the vocabulary once, because a change invalidates every checkpoint, teacher, anchor state and memo table.
- **Default today.** The pinned `models/tok512.bin`. `corpus` and `train` refuse any other tokenizer digest, and `tok-train` writes 512 pieces only.
- **What the study found.** A 512-piece vocabulary trained on our text (`chatmix512-c0.99`) gives 13.5% more bytes per token on `Bot:` replies and 16% to 20% on prose and chat, at the same head cost. A swap needs a retrained model and touches about 25 places ([tokenizer-study.md](tokenizer-study.md)). 259 of the 512 slots are specials and byte fallback. The wire format in agent 3.2 would reserve about 63 IDs.
- **Commands (today, queued).** Set `QUEUE=E:/ML/queue` on the training machine so every heavy verb runs serially through one FIFO lock:

```sh
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 --min-commit-mib 4096 -- \
  tok-train --input mix.txt sft.txt --vocab 512 --coverage 0.99 --out new512.bin
tokens4snes-train queue --dir "$QUEUE" add -- \
  tok-eval --tokenizer models/tok512.bin new512.bin --input mix.txt sft.txt
tokens4snes-train queue --dir "$QUEUE" run
```

- **Check.** Every held-out text decodes back to itself byte for byte.
- **Record.** Tokenizer SHA-256, training files and their digests, coverage, the slot report.
- **Decision rule.** Keep tok512 for every current run. Adopt another vocabulary only at a full retrain boundary, and only if PRE-E6 shows at least 10% more displayed bytes per second at no more than 0.01 worse bits per byte and X3 has fixed the reserved wire tokens. The spec's 256 to 384 output pieces (spec 4.1) and the survey's 384 to 1,024 sweep (pre 6.8) disagree on the best size; PRE-E6 settles it, and 512 stays until then because it is the only size the cartridge loads.
- **Ordering consequence.** The long trunks of stage 3 and the teacher of stage 4 are tied to a vocabulary. Decide the tokenizer before spending multi-day runs that would be discarded by a swap.

### Stage 2. Data

- **Purpose.** Build a corpus whose every source is licensed, recorded and split the same way everywhere.
- **License order.** Project-made first, then CC0 or public domain, then CC BY with attribution. No NC, ND, SA or GPL material in a ROM. Teachers are Apache-2.0 only. TinyStories and SimpleStories-JA are comparison corpora, not training data for shipped models ([README.md](README.md)).
- **Split rule.** Bucket = the first two bytes of SHA-256(text) as a big-endian u16, mod 100. Bucket 0 is dev, bucket 1 is test and is never exported, the rest is train. Generated families split by family key so a paired family never straddles a split. Assistant exports carry a family line keyed by the first `User:` turn, so the same opening question never sits in both train and test, and the export refuses any conversation that opens with a probe prompt.
- **Where the first corpora stand against that order.** `pre-mix1` includes Wikipedia-derived text under CC BY-SA 4.0 and GFDL, CC BY 4.0 text, and chat data under openmdw-1.1; `sft2` is openmdw-1.1 and CC BY 4.0 data. Share-alike material is barred from the ROM, and no decision yet says whether weights trained on it may ship or be published ([model-program.md](model-program.md) section 12). Until the owner decides, models trained on these corpora are host experiments, and a release candidate needs either that decision or a mix without share-alike sources.
- **Historical corpora** (outside the repository): `pre-mix1`, about 3.535B training tokens of general text (Wikipedia, STEM and question-answer text, chat); `sft2`, 101,422 conversations and 17.5M tokens of console chat and tool traces. `sft2` was built before the exporter fixes in PR #120 (an English filter that rejected valid short text, markdown stripping that changed content, parallel tool calls in the wrong order, and a document-hash split), so it is stale: rebuild it with the corrected `assist-export` before any fine-tuning run. The corrected `sft-d624652` export has 72,630 training conversations, 639 development conversations and 579 test conversations. The current prompt-weight trials use this export. Probe and held-out scoring also became stricter in the same PR, so earlier counts do not compare with new ones.
**Generate tool traces from execution.** Use a fresh output file outside the repository. Supply the frozen assistant export for exclusions. The probe file defaults to `test/assist/probes.tsv`. If adding probes, pass a combined TSV containing the originals as well. Keep the receipt and both input digests with the output.

```sh
tokens4snes-train queue --dir "$QUEUE" add -- tool-traces --seed 138 --families 500 --exclude-export assist.txt --out traces.txt
tokens4snes-train queue --dir "$QUEUE" add -- tool-traces --seed 138 --families 500 --exclude-export assist.txt --verify traces.txt
tokens4snes-train queue --dir "$QUEUE" run
```

The development recipe `tool-traces-v1` ranks distinct calls by a seeded SHA-256 digest per tool. It draws families in rotation, two phrasings each, up to 1,500 families. The family digest covers the canonical typed call with sorted multiplication arguments. Reversing the operands, changing the wording or drawing a new dice state cannot move that family between splits. The existing family bucket rule assigns 0 to dev and 1 to test. It keeps the rest for training. Exclude every user turn from both sources, including wrapped text. Block normalized exact matches and recognized variants of the same call. This finite grammar cannot detect arbitrary semantic overlap. Run the broader decontamination checks before mixing in the output (#88).

The [reference](../../tools/assistant_tools.rs) accepts positive integers only. Products use factors 1 through 99. Unit conversion maps 1 through 600 metres to centimetres. Dice use 1 through 10 dice of 2 through 100 sides. See [the arithmetic](../math.md#bounded-assistant-tool-references). The state digest covers the family, start state, end state and value for each pair. RNG state stays outside the dialogue. Each kept example recovers the typed arguments from the question, parses the call, checks the executed result and first-clause answer, and round-trips through pinned tok512 in at most 256 IDs including BOS and EOS. Verification regenerates the entire file and checks every byte. A corrupt record fails the run. The receipt counts excluded families.

These are positive examples with six question templates and one singular dice variant. Test negative intent, ambiguous units, unsupported requests, no-tool controls and final state on independent families before judging tool choice. Keep the generated development and test splits separate from any sealed claim. No teacher, network service or cartridge is needed.

**Train against near misses.** The optional `tool-contrast-v2` recipe adds two user and bot exchanges per family. These cover missing information, unsupported operations, invalid ranges and ordinary questions about the same quantities. They contain no call or result. Each stays in its parent's split. The generator rejects a family if any candidate control overlaps an excluded prompt, including variants it would have skipped for this seed.

```text
tokens4snes-train queue --dir "$QUEUE" add -- tool-traces --seed 138 --families 500 --recipe tool-contrast-v2 --exclude-export assist.txt --exclude-typed development.tsv --out mixed.txt
tokens4snes-train queue --dir "$QUEUE" add -- tool-traces --seed 138 --families 500 --recipe tool-contrast-v2 --exclude-export assist.txt --exclude-typed development.tsv --verify mixed.txt
tokens4snes-train queue --dir "$QUEUE" run
```

The typed development file below is required for the mixed recipe and optional for the original one. Both commands validate its labels with the scorer's parser. They exclude every normalized request and the canonical argument family of every labeled call, including requests in words. The parser rejects contradictory labels for recognized positive templates. Review other paraphrases independently. Use the same exclusion file for both arms, compare their positive records and state digests, and record any change of families. Fix updates, batch, initialization and seed across arms. The mixed arm sees fewer repeats of each positive. Report both exact dispatch and false attempts on independent prompts. A well-formed no-call reply can still be wrong.

**Score typed calls on the host.** Supply a separate ASCII development TSV without a header. Each row has seven tab-separated fields in this order. Use a unique case ID, family ID, unframed user request, canonical call, initial RNG state, expected value and final RNG state. For a no-call control use `-` for call and value and repeat the initial state. Write integers as unsigned decimal. Author the expected value and state independently. The scorer checks every row against the reference before decoding even a subset.

```sh
tokens4snes-cli probe-int --typed-tools --probes tool-dev.tsv --model student.bin --model-sha256 "$SHA" \
  --rounding legacy --fraction-bits 11,11,11 --tokens 64 --positions 256 --show
```

The scorer supplies `User: ` and a trailing newline. Only a standalone canonical `Call: ` line terminated by a newline qualifies as a dispatch. Require exact typed arguments, result and RNG state. A different call with a coincidentally correct value is reported separately. Count lines starting with `Call:` on control cases as attempts, including malformed or truncated calls. A clean, nonempty one-line `Bot: ` response ending in a stop token earns form credit only. Assess whether its content or refusal was appropriate separately. A zero denominator means no examples in that stratum. No live effects are committed. No frozen benchmark uses the generator's own templates as independent evidence.

**Rules-only control.** Before opening a new development panel, fix the parser revision. Run `tokens4snes-cli tool-rules --probes tool-dev.tsv --show` with the same seven-column file. Compare the input digest, ordered arguments and effect, missed calls and false attempts with the integer student. The host rules use the entire printable ASCII request up to 256 bytes. They accept explicit products, metre to centimetre conversions and dice expressions, including decimal integers and simple English numbers through ninety-nine. Unrecognized requests abstain. The parser sees only the request. No checkpoint is loaded and no state is persisted. This control measures dispatch. It earns no credit for writing a reply, reasoning over multiple turns or running on the cartridge.

**Commands for external text and assistant sources (queued)**

```sh
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 -- \
  text-export --out mix.txt --licenses cc-by-4.0,cc0-1.0 --sources a.parquet b.parquet
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 -- \
  assist-export --out assist.txt --max-tokens 256 --too-long candidates.tsv --sources chat.jsonl tool_calling.jsonl
tokens4snes-train queue --dir "$QUEUE" add --require-server 127.0.0.1:1234 -- \
  assist-teach --candidates candidates.tsv --out runs/rewrite-1 --count 50000 --parallel 16 \
  --teacher "..." --teacher-revision "..." --teacher-license "..." --runtime "..." --quant "..." --role train
tokens4snes-train queue --dir "$QUEUE" add -- \
  assist-teach --export rewrites.txt --runs runs/rewrite-1
tokens4snes-train queue --dir "$QUEUE" add -- \
  sealed-check --check-input assist.txt
tokens4snes-train queue --dir "$QUEUE" add -- \
  overlap-scan --check-fixtures
tokens4snes-train queue --dir "$QUEUE" add -- \
  overlap-scan --input assist.txt --require-sealed-manifest
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 --min-commit-mib 4096 --require-idle-server 127.0.0.1:1234 -- \
  corpus --input assist.txt --out corpora/assist --source "..." --revision "..." \
  --license "..." --teacher "none" --teacher-license "n/a" --role train --exclude sealed-texts.txt --require-sealed-manifest
tokens4snes-train queue --dir "$QUEUE" run
```

- **Defaults.**
  - Filter by form and length only (plain ASCII, no code, tables or links, one exchange within 256 tokens).
  - Teacher rewrites are short and plain: at most three short sentences, facts and numbers kept exactly, nothing added (the `assist-teach` prompt; post 1.8).
  - Rewrite the weakest quarter of documents instead of dropping them, and keep real text in the mix (pre 1.3, 1.4).
  - Planned: a hashed n-gram quality classifier trained on a few thousand local judge labels, used to down-weight the bottom 10% to 20%, never as a hard top slice (pre 1.2, 1.7).
  - Repeat data up to about 4 passes. Never repeat teacher-generated text many times (pre 1.8, 3.5).
  - Unknown facts are not taught in SFT. Rewrite them as `Call: lookup` traces or hedged answers (post 4.5, POST-E2).
- **Check.** The export report lists every refusal reason. `judge-report` on a sample is not below the previous data on the same seed. No sealed text appears in the corpus (`--exclude`).
- **Record.** `manifest.tsv` (its SHA-256 goes into the trainer's config line automatically), source URL, revision, license and SHA-256 per source for the #49 manifest, and for teacher data the teacher, runner, release and quantization (D23).
- **Move on when** dev and test buckets exist, provenance is complete, and the license of every source has been rechecked for this run.

### Stage 3. Pretraining

- **Purpose.** Give each console shape as much general language as the data supports. Model size is fixed by console cycles, so the question is how long to train, not how big (pre 0.1).
- **Target.** 3 to 4 passes of the 3.535B-token corpus, 10B to 14B tokens seen (pre 6.1). The spec's 100 to 300 tokens per active parameter (spec 4.1.5) is superseded: at the measured rate a student sees thousands of tokens per parameter in a day, and the over-training evidence says that is safe. PRE-E2 tests the repetition limit at our size.
- **Host compute plan (#125).** At batch 256 x 256 on the local RTX 4090, use the measured corpus rates of about 143K and 129K scored targets per second for 1.1M and 3.5M parameters. At those rates 2B targets take about 3.9 and 4.3 GPU-hours per seed before separate cooldowns, evaluation and retries. [Synthetic AdamW](assistant.md#loss-readback-and-optimizer-layout-125) reached 156,044 to 156,885 and 140,552 to 141,325 tokens per second. Those figures exclude corpus work and do not justify a shorter budget. These are host float training estimates with no console parity. Budget QAT separately.
- For new cadence comparisons pass `train --clip-mode device` on both runs. Set `--readback-every 1` on one and `--readback-every 16` on the other. Preserve the original options on resume. Host clipping requires a read every update. Omitting the mode preserves the historical coupling of cadence and clipping.
- **Command (today, queued).** This is the first run as it was made: 15,000 steps is about a quarter of one pass. A step at this batch sees about 61,000 tokens, so one pass is about 58,000 steps and the 3 to 4 pass target is about 175,000 to 230,000 steps.

```sh
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 --min-commit-mib 4096 --min-vram-mib 4096 --gpu 0 -- \
  check --backend cuda
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 --min-commit-mib 4096 --min-vram-mib 4096 --gpu 0 -- \
  smoke --backend cuda
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 --min-commit-mib 4096 --min-vram-mib 4096 --gpu 0 --require-idle-server 127.0.0.1:1234 -- \
  train --backend cuda --corpus corpora/pre-mix1 --run runs/pre1-s1 \
  --init scratch --shape 128,344,6,8,2 --seed 1 --steps 15000 --batch 256 --seq 256 \
  --lr 0.002 --eval-every 1000
tokens4snes-train queue --dir "$QUEUE" run
```

- **Schedule today.** Fixed defaults are AdamW betas 0.9 and 0.95, weight decay 0.01 on matrices only, clip 1.0, linear warmup over 5% of updates, and cosine to 10% of peak. Warmup-stable-decay (`--schedule wsd --decay-frac 0.2 --decay-beta2 0.99`), cooldown branches (`--decay-from RUN/state.t4s`), cooldown mixture upsampling (`--cooldown-corpus DIR --cooldown-ratio 0.5`), online or cached forward-KL logit distillation (`--teacher-ckpt` or `--kd-cache`, `--kd-alpha`, `--kd-temp`, `--kd-entropy-gate`), `--corpus-loader mmap` (default), `--sampler feistel`, `--readback-every N`, `--opt-layout flat`, `--prefetch N`, and `fit-curve` are available today (#125, #126, #128, #134, #135). Checkpoint averaging remains planned. On the pilot corpus the warmup-stable-decay schedule scored 0.015 float bits per byte below cosine on two seeds, and its cooldown branches gave every shorter budget from one trunk ([results](assistant.md#schedule-comparison-on-the-pilot-corpus-128)). Prefer it for a new pretraining trunk. The trainer default is unchanged.
- **Judge boundaries (#137).** Until `judge-agree` passes all four gates on blinded owner labels (Cohen's kappa at least 0.60, swap consistency at least 90%, dummy-answer acceptance under 5%, and self-preference gap under 5.0 points), local judge scores may compare teachers and prompts only and may never promote a model or steer automated dataset filtering. If `judge-agree` returns `FAIL`, move decisions to reference checks, deterministic verifiers, and a judge from a different model family with abstention.
- **Learning rate.** Sweep 5 values a factor of 2 apart at 200M tokens on two widths, then lower the best value for the long run, because the optimum falls as the horizon grows (pre 2.5). Rescale weight decay with run length to hold the AdamW timescale (pre 2.9). No gradient accumulation (pre 2.8).
- **Results so far (float, dev split of `pre-mix1`).** 1.1M shape, 15,000 steps at learning rate 0.002: 1.68162 bits per byte. 3.5M shape, 23,000 steps at 0.0015: 1.45536. The runs saw 0.91B and 1.40B tokens, well under one pass of the corpus, so both are far from the target above.
- **Check.** `check` and `smoke` pass on the backend first. `log.tsv` shows dev bits per byte falling. A paused and resumed run reproduces its checkpoints.
- **Record.** `config.txt` (the full config line with the corpus digest), `log.tsv`, every checkpoint SHA-256, backend, GPU, trainer revision.
- **Checkpoint publication.** A run-directory lock excludes another trainer writing the same run. The trainer syncs each checkpoint to a sibling staging file, then publishes it through a hard link that requires the final name to be unused. Use a local filesystem with hard-link support, such as NTFS. A trainer rerunning an evaluation accepts a prior checkpoint only when its bytes match. When resuming at an evaluated step, it verifies the corresponding checkpoint if present.
- **Interrupted runs.** Inspect the queue log and rerun the original train arguments for the interrupted job. The [evaluation journal](run-receipts.md#recovering-an-interrupted-evaluation) finishes a pending evaluation under the run lock. Use explicit backfill after verifying a completed state with a missing receipt. The queue does not restart jobs automatically (#124, #127).
- **Move on when** a fitted `L(D) = E + B / D^beta` (Huber loss, bootstrap intervals, at least four branch points; pre 2) predicts less than about 0.01 bits per byte from another GPU-day. The 0.01 floor is proposed here; it is the smallest difference the experiments below treat as real. Until the fit exists, stop at the 10B to 14B target.

### Stage 4. Same-vocabulary teacher and distillation (planned)

- **Purpose.** One larger model on our own tokenizer teaches every student: each size, the int8 and ternary variants, and each per-game fine-tune. Distillation pays when one teacher serves many students (pre 3.1).
- **Default.** A 30M teacher on the current tokenizer, trained on the full corpus plus teacher-written text for about 10B tokens, then online forward-KL into each student with alpha 0.5 and temperature 1. The older plans disagree on the teacher: spec 4.1.3 names `tiny1m`, and tools 7 item 5 a cached top-k logit file. This page takes the larger online teacher, because a 512-way distribution is cheap to compute in the same process and cached top-k logits bias the student (pre 3.4). Use the local Qwen teacher for text and data selection, not for logits (pre 6.4, 6.9).
- **What can run today.** The 13.6M shape (`--shape 512,1376,5,16,1`) can be trained with `train` as a first teacher. The KD loss itself is planned (rank 5).
- **Check.** PRE-E3: the 30M teacher improves the 1.1M student by at least 0.04 bits per byte at equal tokens. If the 10M teacher beats the 30M, do not build a 100M one.
- **Record.** Teacher checkpoint SHA-256, its dev score, alpha, temperature, and the no-KD control at equal tokens and seeds.
- **Move on when** PRE-E3 passes. If neither teacher gains more than 0.02, drop KD and spend the time on data.

### Stage 5. Chat format and supervised fine-tuning

- **Purpose.** Teach the turn format, tool calls and short answers without teaching facts the model cannot hold.
- **Default.**
  1. Put chat and tool-trace text into the last 5% to 10% of pretraining tokens (post 6.4). Planned: it needs the mixture schedule of rank 8. PRE-E5 measures the gain.
  2. Fine-tune from the pretrained checkpoint with reply-only loss, at most about 4 passes of the SFT set (post 1.3, 1.11). `--loss-on replies` scores `Bot:` and `Call:` lines and the closing EOS, so `User:`, `System:` and `Result:` lines are already unscored.
  3. Order the data: general chat first, then tool and question-answer traces, as two consecutive runs (post 1.7).
  4. Include no-tool requests, out-of-catalog requests, error results, and counterfactual, distractor and empty results at about 20%, 10% and 5% of result-bearing examples (post 6.7, 6.8, POST-E3).
- **Command (today, queued).** Windows are document-aligned, one per conversation, so one pass of the first `sft2` build (101,422 conversations) was about 390 updates at batch 256 and four passes about 1,560 [derived]; recount after the rebuild. The commands below assume the rebuilt corpus is `corpora/assist`, made from `assist.txt` as in stage 1. A reply-only run logs the usual all-token dev score and appends `dev_reply_nats` and `dev_reply_bpb`.

```sh
tokens4snes-train queue --dir "$QUEUE" add --min-ram-mib 4096 --min-commit-mib 4096 --min-vram-mib 4096 --gpu 0 --require-idle-server 127.0.0.1:1234 -- \
  train --backend cuda --corpus corpora/assist --run runs/sft-s1 \
  --init parent --parent runs/pre1-s1/step0015000.bin --loss-on replies \
  --seed 1 --steps 1500 --batch 256 --seq 256 --lr 0.0005 --eval-every 250
tokens4snes-train queue --dir "$QUEUE" add -- \
  probe --models runs/sft-s1/step0001500.bin --show
tokens4snes-train queue --dir "$QUEUE" add -- \
  heldout --conversations assist.txt --models runs/sft-s1/step0001500.bin --limit 600
tokens4snes-train queue --dir "$QUEUE" run
```

- **Learning rate.** 0.0005 is the starting point (the make-your-own setting for a parent start, and the rate the closest published micro models used; post 1.1). Sweep one step either side.
- **Ablation.** For POST-E1 use three new run directories with `--loss-on replies --prompt-weight 0`, `0.1` and `0.3`. Keep parent, seed, windows and schedule fixed within each comparison. Give reply and call targets weight one and user and system targets the specified fraction. Mask runtime results, including tokens crossing a result boundary. Divide by the sum of weights in each minibatch. An explicit zero-mass batch stops before the optimizer update. The run identity includes the explicit fraction. Omit the flag only to reproduce the older objective. Dev scores keep their original all-token and reply definitions. The historical `--loss-on all` control also scored runtime results.
- **Check.** Run `probe` and `heldout` alone on the machine, after training ends. Form counts rise; the action-class confusion matrix (answer, call, ask, refuse) is reported, not only an average (post 3.13).
- **For bounded memory.** Process one checkpoint per invocation and use `--limit 60 --offset 0 --tsv`, then advance the offset by 60 for each completed batch. Supply the same eligible export to corpus building and held-out scoring. Apply any corpus exclusions or document cap to the export before scoring. Check the digests and decoding settings in the TSV before combining batches. Sum each kind's counts and F1 sums across batches, then divide by the total cases of that kind.
- **Baseline to beat.** Stock shape, first chat corpus: 1.42250 (parent start) and 1.42140 (scratch) dev bits per byte; probes 5 form and 0 pass, and 11 form and 1 pass, of 26; `stories260K` 0 and 0. Those probe counts used the first, more lenient scoring and have not been rerun under the stricter rules of PR #120, which can only lower them. A 260K model learns some format and almost no content.
- **Record.** Parent SHA-256, loss mode, probe and held-out tables with the probe file digest, the SFT dev curve.
- **Move on when** the model is fluent on the assistant dev split and its held-out scores beat the previous size with a paired interval that excludes zero.

#### Retention during tool training

Keep the same parent, tokenizer, update count, batch size, window length, optimizer, loss and evaluation sets. Run the tool corpus alone and repeat with a fixed quota of ordinary conversation windows. Use at least two paired seeds. For example, append `--replay-corpus E:/ML/corpora/sft-d624652 --replay-rows 16` to a tool run with `--batch 32` and give each arm a fresh run directory. Omit both replay flags for the control.

Each source shuffles independently and drops its incomplete last batch. The trainer checks both manifests and rejects exact encoded training documents shared with either development split or the other training split. Exclude sealed families and near duplicates upstream. The trainer leaves test data unopened. Resume requires the same manifests, quota and initialization template.

The training log scores primary development data. Separately score each integer checkpoint on the fixed chat development set, unseen tool wording, no-call controls and familiar wording. Report exact arguments, false calls, reply bits per byte, and source window counts. Equal updates give different tool exposure and target mass. Follow promising mixtures with exposure-matched controls before attributing gains to replay. Require two-core cart parity on a fixed prompt and preserve the sealed comparison for the frozen candidate.

### Stage 6. After SFT: selection, preferences, reinforcement (planned)

Run in this order and stop at the first stage that does not beat its control (post 6.6).

| Step | What | Guard | Adopt when (POST-E5) |
| --- | --- | --- | --- |
| 1 | Rejection-sampling fine-tuning: sample 8 replies per prompt, keep those that pass deterministic verifiers (call syntax tree match, result copied, answer in the first clause), fine-tune | Only prompts the model sometimes solves | Paired win rate against SFT at least 55% with the interval above 50%, call match not lower, length up by under 20%, and at least 5 points above a random-label control |
| 2 | KTO on pass or fail labels, or ORPO; pairs are teacher rewrite (chosen) against a failing student sample (rejected) | Track the chosen log-probability for likelihood displacement; validated judge only (POST-E6) | Same bar |
| 3 | GRPO, only for verifiable call correctness | fp32 updates, ratio guards, weight rollback, a random-reward arm at the same budget | Beats the random-reward arm; no format collapse |

### Stage 7. Quantization

- **Today.** Both post-hoc stock conversion (`tokens4snes-cli eval`, `eval-ablation`) and bit-exact quantization-aware training (`tokens4snes-train train --qat-mode ...` and `qat-check`, #122, #123) are implemented on the CPU and GPU backends.
- **Active contract (#122, #123; quant 1.2).** The training forward pass executes the integer graph (`tools/tokens4snes-train/src/qat.rs`):
  1. One integer graph, two executors: `IntGraph` executes the canonical integer forward pass and Burn's `forward_ste` reproduces its Q9/512 logits bit-for-bit (0 mismatches at every position and vocab entry) while passing straight-through gradients back to master weights.
  2. Every quantized matrix checks its static L1 partial-sum bound `127 * sum(|q|)` against signed 32-bit capacity and flags whether it fits native signed 24-bit (`<= 8,388,607`, flagging wide int8 layers like width 688 while verifying ternary layers fit).
  3. Rounding rule version 1 (`SingleTiesAwayV1`) uses single-rounding activation quantization (#94) with ties away from zero, tested on exact positive and negative halfway ties.
  4. Optional static power-of-two activation scales (`--qat-mode int8-static`) are tracked on the log2 shift scale and frozen for the final `--qat-freeze-frac` of QAT steps (default `0.15`), persisted cleanly across pause/resume.
  5. RMSNorm `rsqrt`, softmax `exp`, SwiGLU `sigmoid`, RoPE Q14 `cos/sin`, and `scale_m128` use the exact ROM lookup tables.
  6. Every active QAT evaluation writes its last-forward codes to `qat-stepNNNNNNN.t4sq` (`T4SQAT1` version 2 with SHA-256 verification). The adjacent `.txt` scores those reloaded codes with static scales frozen on the same dev windows, including a separate reply score when requested. It records target and byte counts, host integer BPB, i16 clamps in residual, norm and other order, observed signed 24-bit overflows and the export digest. The journal's `dev_bpb` still scores the updated float master in `stepNNNNNNN.bin`. The last training forward precedes that optimizer update. Repacking the float checkpoint can therefore give different codes.
  7. Use `--qat-fraction-bits R,G,A` to select residual, gated and inner precision. The [calibration](assistant.md#integer-calibration-on-the-pilot-checkpoints-121) supplies defaults 8,8,9 for shape `128,344,6,8,2` and 6,6,9 for `256,688,5,8,1`. Other shapes default to 11,11,11. These are starting points. Check the actual clamps before interpreting a score. Start a new run directory when changing fractions or moving from graph version 1. Keep the parent checkpoint and evaluation IDs fixed across controls.
- **Ternary and 2-bit recipe (#123; quant 2.2, 7.5).** Float warm start (`--qat-from STEP`) preserves AdamW state when switching into low-bit QAT, scales the stage-2 learning rate with `--qat-lr-mult` (for 1x, 3x, 10x sweeps), and supports all E2 precision arms plus Q2 activations: `--qat-mode int8 | int8-static | ternary | ternary-q2-gate | ternary-q2-gate-head | q2 | ternary-act-q2`.
- **Storage format.** Four ternary weights per byte is the proposed default and an open decision (#133; #87 measures the kernel, and three per byte is the fallback): it is the densest code a byte can index directly and the fastest unconstrained one (estimate, no parity tier; [capacity-math.md](capacity-math.md) section 1). Five per byte is an experiment on expert matrices only (P1 and P2 in section 6, #133). Train to the format that will ship: the integer reference asserts each format's accumulator and activation bounds.
- **Holds.** Single-rounding (#94) is now live on the cartridge and integer reference. No ternary shape lock-in before #87. Int4 weights are not used (about 58 clocks per weight, estimate, no parity tier; quant 1.2).
- **Check.** Run `tokens4snes-train qat-check --backend cpu` (and repeat on `--backend cuda` on the training machine): verifies 0 logit mismatches across all seven QAT modes, byte-for-byte direct export parity (`T4SQAT1`), tie rounding, signed 24-bit L1 bounds, and clamp counts.
- **Record.** Scales, switch point (`--qat-from`), stage-2 learning rate multiplier (`--qat-lr-mult`), zero ratios, clamp counts, `T4SQAT1` SHA-256, and mismatch count (must be 0).

### Stage 8. Integer evaluation

- **Today, stock shape.**

```sh
tokens4snes-cli eval --corpus TinyStories-valid.txt --model runs/student-a/step0001500.bin --model-sha256 <sha>
```

- **Today, any other shape.** Use `score`, `probe` and `heldout` for float assistant results. For a CPU comparison with stock on the pinned TinyStories validation excerpts, use `tokens4snes-cli eval --corpus TinyStories-valid.txt --candidate-float <checkpoint> --candidate-sha256 <sha>`. The comparison uses complete excerpts that fit the common context, capped at 256 positions. It accepts tied tok512 trainer checkpoints up to 64 MiB. These results cannot promote a model.
- **Host integer study.** Run the example below on a frozen dev range after training. The CLI checks the checkpoint, pinned tokenizer and manifest against the actual dev token and index bytes. The trainer also verifies the train split before optimization. Only trainer `score` accepts missing manifests for legacy data and warns that these inputs are unverified. An invalid manifest fails. Each new window starts at the last token of its predecessor. Every transition including EOS is scored once. The reply column uses the same target mask as trainer `score`. Count decoded bytes, with no bytes for BOS or EOS. Up to eight CPU threads work on separate document ranges. Memory grows with the worker count.

```sh
tokens4snes-cli eval-int --corpus corpora/assist --model student.bin --model-sha256 "$SHA" \
  --seq 256 --offset-docs 16 --eval-docs 623 --threads 2 --loss-on replies \
  --rounding single --fraction-bits 6,6,9
```

Compare `11,11,11` with the [calibration candidates](assistant.md#integer-calibration) using identical documents. The 95% intervals use 2,000 paired resamples with replacement, recomputing pooled ratios. Legacy indexes omit family IDs, so correlated documents can make them too narrow. Larger-model native parity remains open (#121). Stock `eval` uses its own pinned excerpts and EOS convention.

**Diagnose residual saturation.** Repeat the same `eval-int` command first with `--residual-stats` for the fixed-scale control, then with `--residual-guard` for the [adaptive rule](../math.md#candidate-int8-study-v1). The guard implies diagnostics. Compare reply BPB, agreement, KL and clamps at all stages on both seeds. A lower clamp count alone cannot establish a quality gain. Check a zero-clamp control for identical metrics and generated IDs. Both `probe-int` and `heldout-int` accept `--residual-guard` and append `-rg5` to the integer decoder label. Keep this experimental setting off for stock cartridge comparisons.

**Measure generated replies separately.** Run one model at a time after training. Freeze the cases and configuration before using any held-out split. These examples use the 3.5M calibration candidate. For the current stock cartridge use `--rounding legacy --fraction-bits 11,11,11`. Both integer commands require a matching SHA-256 and the pinned tokenizer. Keep model outputs and case files in the training workspace.

```sh
tokens4snes-cli probe-int --model student.bin --model-sha256 "$SHA" \
  --rounding single --fraction-bits 6,6,9 --tokens 120 --positions 256 --show
tokens4snes-cli heldout-int --model student.bin --model-sha256 "$SHA" \
  --conversations eligible.txt --rounding single --fraction-bits 6,6,9 \
  --tokens 120 --positions 256 --offset 0 --limit 600 --case-tsv > integer.tsv
tokens4snes-train heldout --models student.bin --conversations eligible.txt \
  --backend cpu --tokens 120 --positions 256 --offset 0 --limit 600 --case-tsv > float.tsv
tokens4snes-train heldout-compare --compare-decoders --baseline float.tsv \
  --candidate integer.tsv --cases 600 --seed 1
```

With `--compare-decoders`, the model digest must match and the decoder labels must differ. The example compares floating-point CPU generation with `int8-single-6-6-9`. Use the same mode for two integer formats on the same weights. To compare checkpoints, omit that flag and hold the decoder fixed. The default comparison rejects mixed decoders. Keep TSV output separate from JSON and verbose traces. The CLI caps probe files at 4 MiB, eligible exports at 256 MiB and each prompt at 16 KiB. A larger record fails the run. The position budget is at most 256 including BOS, further limited by checkpoint context. A prompt that fills this budget produces no reply and stays in the denominator.

**Check a stock-shape probe on both emulators.** Once the current training or evaluation job finishes, run this on the machine with the pinned Snes9x and Mesen-S cores. Use a tied stock-shape checkpoint and the digest from its run log.

```sh
tokens4snes-cli probe-cart --model student260k.bin --model-sha256 "$SHA" \
  --probes test/assist/probes.tsv --index 0 --tokens 4
```

The index counts parsed probe records from zero. The fixed prompt can contain at most 16 IDs including BOS. Longer prompts fail without truncation. The command fixes legacy rounding, 11/11/11 fractions and a 256-position budget including the last decision. A prompt of 11 IDs and four decisions consumes 14 forward positions. The first decision comes from the last prompt position. A stop token remains in the comparison and ends the trace early.

The generic integer path and canonical Rust reference must match all 512 logits at each position, the continuation and 340 KV bytes per position. The command packs both mappings and checks the Rust 65816 core, Snes9x and Mesen-S against the canonical reference. The native replay checks the per-position decisions, cache and final logits. At most 16 positions use full residuals throughout. Longer traces use a CRC at every layer and position plus selected full residuals. It does not export every earlier logit vector. The tokenizer runs on the host for this fixed-prefix diagnostic. The stop condition comes from the host and fixes the replay length. An exact replay establishes neither a useful answer nor autonomous stopping on the cartridge. Keep the model digest, probe digest, tokenizer digest, both core digests, per-mapping ROM digests, token trace, CRC and per-core frame counts together.

For the float behavior comparison, use one checkpoint per invocation of `heldout --case-tsv`. Join successive 60-case shards for each checkpoint separately. Repeated headers are accepted. Use the same eligible export, backend, token and position limits. For an explicitly selected prefix, pass its exact length as `--cases N`. Omitting it requires the whole population.

```sh
tokens4snes-train heldout-compare --baseline control.tsv --candidate student.tsv --cases 600 --seed 1
tokens4snes-train heldout-compare --baseline control.tsv --candidates s138=student-s138.tsv s139=student-s139.tsv --cases 600 --transitions --transitions-out transitions.tsv
```

The comparator checks case and family IDs, settings, population, missing rows, duplicates and contradictory results for identical model and decoder. It resamples entire observed families within each stratum and pools the case-weighted delta. Alongside the stratum totals, it summarizes per-stratum `lost`, `gained` and `unchanged` counts (using exact binary scores for tool and form metrics, and `--f1-threshold`, default `0.5`, for `word_f1`). Pass `--transitions` (or `--lost-only`, `--transitions-out FILE`, or `--json`) to list the per-case transitions with `case_sha256` and `family_sha256`. With `--candidates [LABEL=]FILE...`, the report also groups flips across seeds (`all_seeds_lost` vs `some_seeds_lost`) so a single-seed flip is easy to separate from a consistent regression (#304). This transition view is diagnostic; promotion still follows integer results and the retention protocol above. A single family gets no interval. A zero-width interval for identical observed outcomes cannot establish zero population risk. Tool scores match lexical prefixes and can count malformed calls. Measure arguments and state changes separately (#139).
- **Rules.** Dev split only while refining. The sealed set runs once per candidate, with its digest, the named baseline on the same set and thresholds fixed beforehand. Paired bootstrap for scores, Wilson intervals for rates, exact McNemar for paired binary outcomes (spec 5). Report a risk and coverage curve for abstention, never one accuracy (agent 5.4).
- **Judges.** A local judge may rank data and open chat only after POST-E6: kappa at least 0.6 against owner labels, swap consistency at least 90%, dummy-answer acceptance under 5%, self-preference gap under 5 points. Teacher and judge are both Qwen-family today, so self-preference is a live risk (post 5.5). Prefer reference "contains" checks where a reference exists.
- **Move on when** the candidate clears its ship bar on dev with margin. Then run the sealed set once.

### Stage 9. Pack and two-emulator parity

- **Command (today, stock shape).** Build the CLI on the host. The two-emulator parity step needs the pinned Snes9x and Mesen-S libretro cores, which CI builds for Linux. On Windows, run that step in WSL or pass cores through `TOKENS4SNES_LIBRETRO` ([make-your-own.md](make-your-own.md), "Before you start").

```sh
tokens4snes-cli console-bench --suite inference --emu --model runs/sft-a/step0001000.bin --model-sha256 <sha>
```

- **What it proves.** Generated token IDs, all 1,360 KV-cache bytes, the final 512 logits and every layer checksum equal the Rust integer reference on both cores, in SlowROM and FastROM (T1/T2 parity).
- **Non-stock shapes.** Planned: the model package (#104), the shape-generic reference (rank 1) and the measured kernels (#87).
- **Record.** The receipt text, core versions, frame counts, the checkpoint SHA-256. A speed is quoted only beside this receipt and its tier.
- **Move on when** both cores and both mappings match with zero differences.

### Stage 10. Model card, rights manifest and release readiness

- **Model card.** Name, digest, architecture and shape, tokenizer digest, data cutoff of every source, teacher and its cutoff, backend, seed, trainer revision, budget row, eval receipts, parity receipt ([README.md](README.md), "What a run must hand back"). Planned generator: rank 7.
- **Rights manifest (#49).** One entry per dataset, teacher and asset: URL, revision or snapshot date, SHA-256, license, obligations, attribution text.
- **Ready to publish means** the card is complete, every source is in the manifest with its license rechecked, no sealed text was trained on (digests), teacher text came only from Apache-2.0 models, and the package carries the checkpoint, the tokenizer and the integer receipts.
- **Two boundaries.** Wikipedia text is CC BY-SA. Share-alike text must never ship in a ROM, so ROM fact cards come from Wikidata (CC0). Whether it may be training text for a shipped or published model is an open owner decision ([model-program.md](model-program.md) section 12). Synthetic datasets are regenerated from recipe and seed and are not published (D21).
- **Publishing anywhere, Hugging Face included, needs the owner's explicit go.** Nothing in this playbook uploads anything. This is engineering diligence, not legal advice.

## 4. Recipes per model type

Shapes for custom kernels are provisional until #87. Ship bars are from spec 5.1 unless another page is named.

| Model type | Shape | Data | Loss and training | Evaluation | Ship bar |
| --- | --- | --- | --- | --- | --- |
| **Stock-shape student** (runs on today's kernels) | The `stories260K` shape, int8, tok512; `--init parent` or `--init scratch` with no `--shape` | A game or chat corpus from `teach` or `assist-export` | Cross-entropy; `--loss-on replies` for chat; post-hoc int8 | `score`, `tokens4snes-cli eval`, `probe`, `heldout`, `console-bench` | Beats `stories260K` on the feature's sealed set; T1/T2 parity on both cores and both mappings |
| **Fast dialogue model** (#76) | Ternary recurrent core, d96 (d128 if ternary needs the width), 3 recurrent layers plus 1 recall layer, FFN 256, at most 0.35M active weights per token (spec 1.2, 6) | Pretraining mix, then game dialogue with paired-fact families; facts through retrieve, rerank and fill | Cross-entropy plus KD; float warm start then ternary QAT; grammar masks on during training for constrained tasks (spec 4.1.6) | Integer path only: paired-fact families, recall probe, sealed domain text | Parity; at least 1.0 live token per second measured; Wilson lower bound at least 0.75 on 60 sealed families; recall at least stock plus 15 points; blind preference at least 60% |
| **General assistant** | Routed experts over a recurrent trunk; see [model-program.md](model-program.md) and agent 2.5. Host stand-ins today: the 1.1M, 3.5M and 13.6M llama shapes | Pretraining mix, console chat, execution-first tool traces with the negative families (agent 7.1) | Dense float warm start, upcycle into experts, family from labels, freeze the router before the ternary switch, nested member dropout for the 4 MiB sibling (agent 2.6); reply-only loss; stage 6 after SFT | The sealed agent benchmark on the integer model, with rules-only and MODEL OFF runs on the same items (agent 7.2) | Hard gates at zero (invalid call executed, unsupported numeral shown, resume or parity mismatch); action class accuracy at least 90%; the full table in agent 7.3 |
| **Dense overnight model** | Every stored weight active on every token; sized in [model-program.md](model-program.md). Host stand-in today: the 13.6M llama shape | The full pretraining mix to exhaustion, plus letters and long-form replies | Cross-entropy plus KD; ternary QAT under the contract | Integer bits per byte on sealed text; replies matched to their letters by blind raters; ledger audit for invented facts | Parity; identical tokens after a power cut and resume; blind match at least 70% against a shuffled control and zero invented player facts (carts 5.2) |
| **Picture planner and critic** (#73, #75) | Hashed word and bigram bag into a small MLP with factorized slot heads under legality masks; exact checklist critic first, learned critic second | Project-made: a deterministic generator of legal plans with authored caption templates | Multi-task cross-entropy over slot heads; `tokens4snes-train planner` | Held-out caption strata; the owner's 22 prompts are a sealed showcase and are never read in training | 100% legal plans; every-subject recall at least 0.95; checklist all-correct at least keyword plus 0.15 on the compositional-novel stratum; plan within 1 s live, measured on both cores |
| **Speech front end** (#77) | Frequency-ranked exception lexicon plus per-letter CART letter-to-sound trees and a duration tree of at most 64 leaves | CMUdict (permitted with notice), the models' own output vocabulary, permitted aligned speech | No gradient language-model training: EM alignment and tree growing; `tokens4snes-train g2p` | Held-out words by hash bucket; held-out generated text | At least 97% token-weighted word accuracy on held-out model output within 16 KiB; rhyme test at least 75% with 24 listeners |
| **Decision models** (#78) | Compiled ROM tables when inputs fit about 15 bits; a 3 KiB bag-of-token linear model; trees; bit-sliced logic-gate networks and Tsetlin learners where tables stop fitting (quant 6.1, 6.3) | Self-play, exact solutions, search teachers | No gradient language-model training: solve exactly when enumerable, else imitate a search teacher and extract a tree or table (spec 4.2); `tokens4snes-train decide`. Gate-network trainer planned | Sealed held-out requests, exploit analyzer, counterfactual sensitivity; for on-console learners, a lesson log replayed by the Rust reference gives the same SRAM bytes (carts 5.3) | Beats or ties the strongest authored rule and wins a paired playtest of at least 23 players; until then authored rules ship |
| **SPC700 music models** (#83, #13) | Tables or a few KiB of int8 or gate logic resident in audio RAM, stepped by the SPC700's own timers (carts 5.5) | Project-made patterns and the rule songwriter's output | Counting and small fits on the host; no language-model training | Event-log hash for repetition, beat timing under full 65816 load, audio compared across both cores | No dropped beat under full 65816 load with audio compared across both cores; at least 65% of 12 or more musicians prefer it to a fixed loop (carts 5.5; listening protocol in [pulse-deck-fun.md](pulse-deck-fun.md)) |
| **Memo tables and fact cards** | Reply token IDs and anchor states in ROM; cards with an impact-ordered hashed index and a binary fuse filter | Cards from Wikidata (CC0); memo contexts from the most likely first turns | Nothing is trained: the integer reference generates each memo entry; `cards` and `memo` builders planned | Every entry recomputed and compared; POST-E4 for the index | Every memo entry equals live integer output on both cores and a planted mismatch fails CI; index under 1.5 MiB with top-1 at least 60% on owner-written in-store questions; a filter hit is confirmed against the retrieved card before anything is marked as checked (carts 5.0) |

## 5. Compute plan for one RTX 4090

**What a GPU-day buys (measured host training rates, batch 256 x 256, GPU to itself).**

| Job | Rate | One GPU-day |
| --- | --- | --- |
| 1.1M shape `128,344,6,8,2` | about 143K tokens per second | about 12.4B tokens, about 3.5 passes of `pre-mix1` |
| 3.5M shape `256,688,5,8,1` | about 129K tokens per second | about 11.1B tokens, about 3.1 passes |
| 13.6M shape `512,1376,5,16,1` | not measured; run `bench` first | unknown |
| One pass of the first `sft2` build (about 390 updates at batch 256) | same loop | about 3 minutes [derived] |
| Local teacher (Qwen4-35B-A3B, 16 slots) | about 270 completion tokens per second | about 23M teacher tokens ([make-your-own.md](make-your-own.md); pre 1.4) |

So one student reaches the 10B to 14B target in about a day, and the scarce resources are unique data and teacher tokens, not student compute (pre 5a). The loop fixes of rank 4 would shift that further.

**Order runs so nothing is repeated.**

1. Measure first. `bench` every new shape. Run the short learning-rate sweep before any long run.
2. Settle the tokenizer before the long trunks (stage 1).
3. One trunk per shape. With the planned WSD schedule, cooldown branches at each doubling give a final-quality model at every budget and the `L(D)` curve from a single run; SFT, KD and QAT then fork from saved stable checkpoints. With today's cosine schedule a run cannot be extended, so size it deliberately.
4. Train each teacher once and reuse it for every student, variant and fine-tune.
5. Pack seeds and sweep arms into one process and prune with ASHA once rank 14 exists. Until then, run arms back to back through the queue.
6. Keep evaluation off the GPU's clock where possible, but still serial: integer evaluation is a queued CPU job, not a background task.

**Budgets at the measured student rate (pre 5a).**

| Budget | Plan |
| --- | --- |
| 1 GPU-day | Learning-rate sweep at two widths (about 10 runs of 200M tokens); one trunk of the production shape through one full pass with cooldown branches; a cooldown data-mix check. No teacher. |
| 7 GPU-days | The same for three shapes; a 30M same-vocabulary teacher on about 10B tokens (1 to 3 days, estimate); every student distilled over 2 to 4 passes; difference sampling with the teacher. Teacher generation on other days. |
| 30 GPU-days | A 100M teacher only if PRE-E3 says size still pays; 15 to 20 days of interleaved teacher generation for about 30% more unique data; students retrained on the larger corpus with KD; the vocabulary study; per-game fine-tunes. |

**When renting would be justified.** Only for batched teacher generation, the one step the local card cannot match and whose output never needs redoing (pre 5b). Not for student training, evaluation, export or parity. All of these must be true first:

1. The generation prompts are frozen and piloted locally, and the judge is validated (POST-E6).
2. The rented-box kit exists and has survived a kill and resume in WSL (rank 20).
3. The owner approves the specific spend in writing. One shot, sized so it will not need redoing.
4. Token files only leave the machine. Teacher text is regenerated, never uploaded (D23).

For scale: late-2026 on-demand prices were about 3 to 5 US dollars per H100-hour, so 50 dollars is 10 to 17 hours (pre 5c).

## 6. Experiment queue

From the repository root on the training machine, use one queue directory outside the checkout. For example:

```sh
tokens4snes-train queue --dir E:/ML/queue add -- check --backend cuda
tokens4snes-train queue --dir E:/ML/queue add -- smoke --backend cuda
tokens4snes-train queue --dir E:/ML/queue list
tokens4snes-train queue --dir E:/ML/queue run
```

Each job runs from the directory where it was added. The worker keeps `worker.lock` if the coordinator exits, blocking any new `queue run` or `queue retry` until the surviving worker exits. Once the lock is free, the next `queue run` marks an abandoned `running` row as `interrupted` without duplicating work. Inspect its log and run directory, then call `queue --dir "$QUEUE" retry ID` explicitly to transition an `interrupted` or `failed` job back to `pending` (for `train`, `retry` also confirms `train.lock` is free and reports any pending evaluation journal that will reconcile on restart). Use `cancel ID` for a pending job. Set `--min-ram-mib`, `--min-commit-mib`, `--min-vram-mib`, `--gpu` and `--require-idle-server` on heavy jobs so preflight stops the drain if memory or a local server is busy.

IDs keep their page numbers with a prefix: PRE is pre 7, POST is post 7, QA is quant 8, X is agent 10, P is the packing pair from [capacity-math.md](capacity-math.md) section 1.4. Cost is GPU-hours for all arms and seeds, derived at the measured 1.1M or 3.5M rate; rates for recurrent and routed models are unmeasured, so those rows are estimates. "Today" says whether the current trainer can run it and names any other tool it waits on. Order is value per GPU-hour.

| # | ID | Question | Arms | Metric and threshold | GPU-h | Unlocks | Today? |
| ---: | --- | --- | --- | --- | ---: | --- | --- |
| 1 | POST-E6 | Can the local judge be trusted? | Judge against 300 owner-labeled replies; swap, dummy and self-preference probes | Keep if kappa at least 0.6, swap consistency at least 90%, dummy acceptance under 5%, self-preference under 5 points | 0 (about 1 h of judge server) | Every judged row in stages 5 to 8 | No: needs owner labels and a judge harness for student replies |
| 2 | POST-E4 | Does a hashed, quantized ROM index find the right card? | Float BM25 against the 8-bit index, with and without query expansion, on 30K to 40K facts | Under 1.5 MiB; top-1 within 1 point of float; expansion adds at least 5 points; top-1 at least 60% on owner-written questions; at most 1,500 postings per query. Rejected below 40% | 0 (CPU; teacher expansion overnight) | The fact-card design | No: needs `cards` |
| 3 | X8 part 1 | Does word-level input keep reading at typing pace? | Cost model: pieces, words, READ-lite at 6 and 12 words per minute | Word-level halves the median wait at 6 words per minute | 0 (CPU) | Whether to price a second input vocabulary (part 2: two student runs) | No: needs the cost simulator |
| 4 | POST-E1 | Does a small loss weight on prompt tokens help? | Weight 0, 0.1, 0.3; `Result:` unscored | Adopt nonzero only if judge pass rate rises at least 3 points, interval excluding 0 on both seeds, format validity down at most 1 point | 1 to 2 | The SFT loss default | Partly: weights 0 and 1 only |
| 5 | X3 | Does the compact wire format cut steps without hurting chat? | Same verified traces as text and as wire format v2, equal steps | Median steps per solved tool turn down at least 60%, zero numeral copy errors, task success within 1 point. Falsified if chat bits per byte worsens over 0.02 or rules mis-slot over 2% of real turns | 1 to 2 | The turn format and the reserved token IDs | Trainer yes; needs the wire codec |
| 6 | POST-E3 | Does counterfactual result training make replies follow the result? | True results only, against plus 20% counterfactual, 10% distractor, 5% empty; at 1.1M and 3.5M | Memorization ratio at most 0.10, true-result copy at least 90%, at most 2 points lost | about 2 | The SFT data mix for grounding | Yes, once the generator exists |
| 7 | X4 | Rules, model or both for the action decision? | Rule router; model first-token decision; hybrid with a calibrated margin | Hybrid at least 95% action accuracy with at most 2% wrong actions; model adds at least 5 points where rules do not cover | under 1 | Which tools ship rule-only | Trainer yes; needs the turn-machine reference |
| 8 | PRE-E5 | Does a high-quality cooldown mix help chat? | Uniform cooldown against chat and top-quality text upsampled 4x, from one checkpoint | Chat dev better by at least 0.03 with general dev worse by at most 0.01. Falsified under 0.01 | about 6 | Stage 5 step 1 | No: needs rank 8 |
| 9 | QA-E1 | Is the static integer contract exact, and what does it cost? | Float-scale int8 activations against the full contract, 100M tokens | 0 mismatches, cost at most 0.02 bits per byte. Any mismatch blocks every other QA experiment | about 1 [estimate] | All quantized training | No: needs ranks 1, 2, 11 |
| 10 | PRE-E1 | WSD with decay to zero against cosine; does `L(D)` extrapolate? | Cosine to 10%; WSD with 20% linear decay and three branches; 2B tokens | WSD better by at least 0.01; extrapolation error at most 0.01. Falsified if worse by 0.005 or error above 0.03 | about 17 | The schedule default and the stopping rule | No: needs rank 8 |
| 11 | PRE-E3 | Does a same-vocabulary teacher pay, and how big? | No KD; 10M teacher; 30M teacher; 1B student tokens | 30M teacher gains at least 0.04. Falsified if neither gains over 0.02 | 25 to 40 [estimate, teacher rate unmeasured] | Stage 4 and whether to build 100M | Teachers yes; KD no |
| 12 | QA-E2 | Where does precision matter at equal clocks? | All ternary; 2-bit gate; 2-bit gate and head; all 2-bit; float | Adopt the cheapest arm within 0.01 of the best. Reject the gate hypothesis under 0.02 gain | about 6 [estimate] | Precision map of the core | No |
| 13 | QA-E3 | Float then ternary, and at what share? | Ternary from step 0; switch with 20% or 45% QAT; stage-2 rate 1x, 3x, 10x | Best switch arm beats from-scratch by at least 0.02. Under 0.01: keep from-scratch | about 9 [estimate] | The QAT schedule | No |
| 14 | PRE-E2 | How much repetition is safe at 1.1M? | 2B tokens seen from pools of 2B, 0.5B, 0.125B | 4 passes within 0.01 of 1 pass; 16 passes worse by at least 0.03. If 4 passes lose over 0.02, make more data first | about 23 | The 10B to 14B target | Yes, with sub-corpora from a shuffled export (`corpus --max-docs`) |
| 15 | X1 | Do routed matrix experts beat dense at equal active compute? | Dense; family only; family x hash; family x learned; flat learned; lookup rows instead; READ-lite | Keep experts only if the best routed arm beats dense by at least 0.03 and is not worse than lookup rows. Under 0.015: drop to the last rung of agent 2.7 | about 12 [estimate at 70K tokens per second] | The flagship shape and ROM split | No: needs rank 12 |
| 16 | X2 | Does routing survive the ternary switch? | Router frozen; router trained through; hash members; dense control | At most 2% flips with zero trainer-to-integer flips; routed penalty at most dense plus 0.02 | about 6 [estimate] | Learned against hash members | No |
| 17 | QA-E5 | Which ROM capacity pays per byte at 500M tokens? | None; n-gram tables; STEM; STEM by hashed bigram; lookup experts; tables plus STEM | Keep arms gaining at least 0.02. Drop n-gram tables as default under 0.03 | about 18 [estimate] | How the ROM beyond the core is spent | No |
| 18 | QA-E4 | Which recall layer? | 4 recurrent; plus one gated-delta head; plus one window layer; plus repetition data | Delta head recovers at least 50% of the window layer's recall gain at no more than 25% of its extra clocks | about 7 [estimate] | The recall head | No |
| 19 | PRE-E4 | Does difference sampling help on our data? | Top 50% by teacher minus reference, 2 passes, against uniform, 1 pass | Chat dev better by at least 0.02, uniform dev worse by at most 0.01 | about 10 | Data selection for every student | No: needs rank 17 |
| 20 | POST-E2 | Does removing unknown facts from SFT cut confident errors? | All examples; known kept and unknown rewritten as lookups | Confident-wrong rate down at least 30% relative, known-fact accuracy within 2 points | 1 to 2 | The SFT fact policy | Partly: needs the known-fact scorer |
| 21 | POST-E5 | Which post-SFT method earns its place? | Rejection sampling; KTO; DPO; random-label control | Stage 6 table | 3 to 5 | Stage 6 | No |
| 22 | X7 | Can abstention be calibrated, and is the end marker worth keeping? | Threshold and margin sweeps; marker trained on supported labels | At 80% coverage, confident-wrong at most 3% and at least 90% abstention out of store; marker AUROC at least 0.80 | about 2 | The grounding thresholds | Trainer yes; needs the card pipeline |
| 23 | X6 | Where does exact memory live? | State only; plus slot table; plus state card after re-anchor | Slot arms at least 98% at every distance | 2 to 4 [estimate] | Slots for names or digits only | Trainer yes (window transformer stand-in); needs the slot table |
| 24 | X5 | Can a ROM state replace a system line? | Text prompt; folded state; trained state; folded plus persona token | A state arm within 2 points at turn 1 and 5 at turn 6 | 2 to 4 [estimate] | Anchor design | No |
| 25 | PRE-E6 | Is 512 the right vocabulary? | 384, 512, 768, 1,024; 512 with reclaimed byte slots; 512 with superwords | Adopt only for at least 10% more bytes per second at no more than 0.01 worse bits per byte | about 23 | Stage 1 | No: needs rank 19 |
| 26 | P1, P2 | Can the experts use a five-per-byte format? | Four per byte (control); 8-bit accumulator with activations limited so each group of five has L1 at most 127; two zeros in every five weights, projected during training; equal ROM bytes | Adopt for experts only if at least 0.02 better at equal ROM bytes (25% more experts) and the measured kernel cost adds under about 10% to a step | about 6 [estimate] | Whether 6 MiB holds 22M or 27M weights (#133) | No: needs ranks 2 and 12 |
| 27 | QA-E6 | Do auxiliary losses or exits help? | Next-token; plus multi-token; plus token order; plus distilled exits | Keep only if at least 0.005 better; predicted to fail | about 5 [estimate] | Closes the question | No |

What can run now without new tooling: PRE-E2, the learning-rate sweep, the 13.6M trunk as a first teacher, and chat fine-tuning with both existing loss modes. Everything else is waiting on the ranked list in section 2.3, which is why ranks 1 to 3 come first.

## 7. What a run hands back

A run is finished when it returns all of these ([README.md](README.md)):

- [ ] The run directory: `config.txt`, `log.tsv`, checkpoints (`stepNNNNNNN.bin`) with their SHA-256 in `log.tsv`, and when rank 7 lands `run.json`.
- [ ] Corpus manifest digest, tokenizer digest, and for teacher data the teacher, runner, release and quantization.
- [ ] Backend, GPU, seed, trainer revision.
- [ ] Dev curves for every refinement step, and every result kept, failures included.
- [ ] The named baseline on the same windows or items, seed variance, and intervals once #96 lands.
- [ ] Integer scores beside float scores, with the gap. Float-only results are labeled as such and promote nothing.
- [ ] The single sealed run with its digest, for a candidate only.
- [ ] The two-emulator, two-mapping parity receipt, for a candidate only.
- [ ] Any speed beside its parity tier and setup. Host training rates labeled as host rates.
- [ ] Model card and a #49 rights manifest entry for every dataset, teacher and asset.
- [ ] A reviewer other than the author, or CI, signs off the claim.

## 8. What we do not do

| Not done | Why |
| --- | --- |
| Promote on a float score, or accept parity within a tolerance | The console runs integers, and tolerances hide whole classes of faults (quant F1.2) |
| Apply ternary after training | Over-trained models are the most sensitive to post-hoc quantization (pre 1) |
| Int4 weights; Hadamard activation transforms | Poor clocks per weight on this CPU; a per-vector transform the console cannot afford, and unstable at small scale (quant 1.2, F1.7, F5.4) |
| Multi-token prediction as a training loss; early exit through a shared head | Both hurt small models (quant F5.1, F5.2, F5.4) |
| Tied input and output embeddings | ROM makes the saving worthless and tying forces one matrix into two precisions (pre 4) |
| Gradient accumulation; distributed data-parallel training | Wasteful on one device; the GPU is mostly idle at these sizes (pre 2.8, tools 6a) |
| A hard top-10% data filter; many passes over teacher text | We repeat data, and students overfit a teacher's flaws (pre 1.7, 3.5) |
| Cross-tokenizer logit distillation as a default | Thin evidence below 100M and high cost; research track only (pre 3b) |
| Cached top-k teacher logits when the teacher can run online | Biased and miscalibrating at a 512-way vocabulary (pre 3.4) |
| Teaching unknown facts by fine-tuning | Learned slowly and raises hallucination; route to lookup (post 4.5) |
| Reinforcement steps without a random-reward control, or in bf16 | Gains can be spurious; ratio overflow (post 2.10, 2.11) |
| JSON tool schemas, reasoning traces, model-written queries or summaries | Each costs minutes of steps in 256 positions (agent 5.1, 8) |
| Run-time judges, self-consistency sampling, context-aware decoding, draft-model speculation | Each multiplies forward passes on a scalar CPU (agent 5.6, 8; post 4.18) |
| Renting compute for student training, evaluation or parity | Students are data-bound, not compute-bound (pre 5b) |
| Another framework | Burn is the only Rust option with training, custom kernels, fusion and capture (tools 1) |
| Two heavy jobs at once | Parallel runs were killed for memory, and a benchmark taken beside training measures nothing |
