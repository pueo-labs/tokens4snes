# Make your own model

This page walks through making a custom text model for the cartridge, from teacher data to a ROM that matches the Rust integer reference on two emulators. Every command below ran on the owner's machine (RTX 4090, Windows 11 with WSL Ubuntu for the emulator cores) in December 2026. Use it for one game idea or a whole family of games: the briefs, the teacher, the corpus and the checks are all yours to change.

Start with [README.md](README.md) for the rules (data licensing, teachers, sealed sets) and [decisions.md](../decisions.md) D21 to D23 for why the tools look the way they do.

## What you get, and what each tool does

| Step | Tool | Language | Output |
| --- | --- | --- | --- |
| 1. Teacher server | llama.cpp `llama-server` (D23: external, pinned, loopback only) | C++ | an OpenAI-compatible endpoint on `127.0.0.1` |
| 2. Teacher data | `tokens4snes-train teach` | Rust | `gen.tsv`, `rejects.tsv`, `manifest.tsv` |
| 3. Measure the data | `tokens4snes-train judge`, `judge-report` | Rust | `judge.tsv`, scores per kind |
| 4. Corpus | `tokens4snes-train teach-export`, `corpus` | Rust | token splits and a provenance manifest |
| 5. Train | `tokens4snes-train train` | Rust (Burn, CPU or GPU) | llama2.c checkpoints, one per eval |
| 6. Read it | `tokens4snes-train sample` | Rust | sample text (for reading only) |
| 7. Score it | `tokens4snes-train score`, `tokens4snes-cli eval` | Rust | dev bits per byte on your text; integer bits per byte on the pinned fixture |
| 8. Run it on the console | `tokens4snes-cli console-bench --suite inference --emu` | Rust and 65816 | SlowROM and FastROM images checked on Snes9x and Mesen-S |

Only step 1 is outside Rust and assembly, and only because the best open teachers that fit one GPU ship for llama.cpp (D23). Nothing from it is linked into a ROM or run in CI.

The model this page trains has the stock shape: the same int8 transformer, tokenizer and 65816 kernels as `stories260K`, so it runs on today's cartridges with no new kernels. Other families (picture planner, speech front end, decisions, Harbor-2) use the same data and evidence steps with their own trainers; see the roster in [README.md](README.md).

## Before you start

- Rust stable, cc65 V2.19 (`ca65` and `ld65` on `PATH`, or `CA65` and `LD65` pointing at the executables), and the pinned `models/stories260K.bin` and `models/tok512.bin` (never committed). `tokens4snes-cli doctor` prints the versions and cores it found.
- Authored ROMs build on Linux, macOS, and Windows. `ci fetch` compiles the pinned cc65 and libretro cores with GNU make on Linux. On other hosts, install the assemblers yourself and pass an existing library to a check that needs one.
- A nightly GitHub-hosted job, and the same job by manual dispatch, builds and tests both host crates on `windows-latest` and `macos-latest`. It installs pinned cc65 V2.19 and does not build libretro cores. It does not run on pull requests or pushes. The workflow is `.github/workflows/host-portable.yml`.
- For the emulator step, set `TOKENS4SNES_LIBRETRO` to a path list, or install `snes9x_libretro.so` and `mesen-s_libretro.so` in `/usr/lib/libretro` on Linux or WSL. macOS libraries use `.dylib` and Windows libraries use `.dll`. CI builds the Linux pins.
- For GPU training: build the trainer with `--features cuda` (or `rocm`, `vulkan`, `metal`). CPU works too, slower.
- A teacher model with an Apache-2.0 license at an exact revision. Record the weights file SHA-256.

Keep data, runs, temp files and build directories outside the repository. The owner's machine uses `E:\ML` for training work and `D:\models` for model weights.

```sh
cargo build --release --features cuda --manifest-path tools/tokens4snes-train/Cargo.toml
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
```

## 1. Serve the teacher

Qwen4-35B-A3B is the current teacher. On a 24 GB card, the UD-IQ4_XS quantization fits on the GPU when its 11.5 GB per-layer n-gram table stays in system RAM:

```sh
llama-server -m Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf \
  --host 127.0.0.1 --port 1234 -fa on --reasoning off --no-webui -np 16 -c 32768 \
  -ngl 99 -ot "per_layer_token_embd=CPU" -t 16 -tb 32 --cache-ram 0
```

Measured on the RTX 4090: about 270 completion tokens per second across 16 slots, 1.7 documents per second. More slots or more experts on the CPU were slower. Any model and runner can stand in; `teach` only needs a loopback OpenAI-compatible server and refuses any other address.

## 2. Generate teacher data

`teach` builds deterministic briefs from a committed grammar and seed (stories in 15 voices, game dialogue with stated facts, townsfolk lines, item menu text, signs, quest log entries, picture captions, station logs, paired fact families), sends them to the teacher and keeps what passes the filter.

```sh
tokens4snes-train specs --seed 2 --start 0 --count 10        # preview the briefs
tokens4snes-train teach --out runs/gen-s2 --seed 2 --count 450000 --parallel 16 \
  --teacher Qwen/Qwen4-35B-A3B --teacher-revision "<repo@rev file sha256>" \
  --teacher-license Apache-2.0 --runtime "llama.cpp b13171" --quant UD-IQ4_XS --role train
```

- The run is resumable: rerun the same command and it skips finished indices. It refuses to resume under different settings.
- The filter (`t4s-filter-3`) rejects non-ASCII and markdown, wrong formats, captions without their stated count, paired-fact rows whose closing `Q:` or `A:` disagrees with the brief, item text whose exact first line is not the item title, and English dialogue or townsfolk lines that exceed the 30x4 `CHAT_REPLY_BOX` wrap or `chat_font` glyph set. Rejects are kept in `rejects.tsv` with the reason, and reason counts are recorded in `manifest.tsv`. Older `t4s-filter-2` runs require `--revalidate` on `teach-export`.
- To make data for your own game, add word lists and a kind in `tools/tokens4snes-train/src/teach.rs` and bump `GRAMMAR`. A new grammar version keeps old runs reproducible.
- Synthetic data is not stored or published (D21). The manifest's digests identify exactly what a model saw.

## 3. Measure the data before you train on it

```sh
tokens4snes-train judge --run runs/gen-s2 --parallel 16 --judge Qwen/Qwen3.8-27B \
  --judge-revision "<file sha256>" --judge-license Apache-2.0 --runtime "llama.cpp b13171" --quant UD-Q4_K_XL
tokens4snes-train judge-report --runs runs/gen-a runs/gen-b
```

The judge scores each document against its own brief from 1 to 5 on coherence, adherence, consistency and craft. Use a fixed judge to compare teachers or prompt changes on the same seed. On 200 identical briefs Qwen4-35B-A3B scored craft 4.12 against 3.27 for Qwen3.8-27B (stories 3.98 against 2.80). Judge scores choose data; they never replace the sealed evaluation or the parity gates.

## 4. Build the corpus

```sh
tokens4snes-train teach-export --out corpora/qwen4.txt --runs runs/gen-s2 [--revalidate]
tokens4snes-train corpus --input corpora/qwen4.txt --out corpora/qwen4 \
  --source "teach gen-s2" --revision "t4s-scenes-5 t4s-filter-3 seed 2" \
  --license "project-made (teacher Apache-2.0)" --teacher Qwen/Qwen4-35B-A3B \
  --teacher-license Apache-2.0 --role train [--exclude sealed-texts.txt]
```

Splits are by family hash, so the two halves of a paired fact family never straddle train and test. Pass every sealed evaluation text to `--exclude`. The first 5,036 Qwen4 documents gave 1.98 M training tokens, about 400 per document.

## 5. Train

```sh
tokens4snes-train train --backend cuda --corpus corpora/qwen4 --run runs/student-a \
  --init parent --seed 1 --steps 1500 --batch 64 --seq 256 --lr 0.0005 --eval-every 500
```

`--init parent` starts from `stories260K`; `--init scratch` starts from random weights. Each evaluation writes a checkpoint and a line in `log.tsv` with dev nats and bits per byte. A run paused and resumed reproduces the same checkpoints byte for byte. The validation run above took 5.5 minutes on the 4090 while the teacher was also running, and dev bits per byte on the Qwen4 text fell from 1.48 to 1.41.

To train a different size, give scratch runs a shape: `--init scratch --shape DIM,HIDDEN,LAYERS,HEADS,KV_HEADS`, for example `--shape 128,344,6,8,2` for about 1.1 M parameters. Context defaults to 512 (`--context N` changes it) and `--seq` must not exceed it. The vocabulary stays 512 because the pinned tok512 tokenizer is used, and any other vocabulary is refused. `--init parent` always keeps the parent's shape, so `--shape` with `--init parent` is an error. `sample`, `score` and `bench --shape` accept any shape. Non-stock shapes are host-only for now: the cartridge converter still accepts only the stock `stories260K` shape.

## 6. Read what it writes

```sh
tokens4snes-train sample --model runs/student-a/step0001500.bin --count 3 --tokens 160 --prompt "Traveler:"
```

This is a float forward pass on the CPU for reading only. It is not a parity or quality gate.

## 7. Score it

On your own text first. `score` reports float dev bits per byte for any checkpoints on one corpus, with the same windows `train` logs, so the parent and every student compare fairly:

```sh
tokens4snes-train score --corpus corpora/qwen4 --models models/stories260K.bin runs/student-a/step0001500.bin --backend cuda
```

On the first 5,036 Qwen4 documents, `stories260K` scored 2.44 and the 5.5-minute validation student 1.41: the stock model is far from game text. `teach-export --split dev` writes the dev documents as plain text when you need them outside the trainer (the sealed test split is never exported).

Then as the cartridge will run it, on the pinned TinyStories fixture:

```sh
tokens4snes-cli eval --corpus TinyStories-valid.txt                           # stories260K: int BPB 0.823991
tokens4snes-cli eval --corpus TinyStories-valid.txt --model runs/student-a/step0001500.bin --model-sha256 <sha>
```

`eval` quantizes rows exactly as the cartridge does and reports float and integer bits per byte. A model replaces `stories260K` in a feature only after it beats it on a sealed set for that feature and passes the step below.

## 8. Run it on the console

```sh
tokens4snes-cli console-bench --suite inference --emu --model runs/student-a/step0001500.bin --model-sha256 <sha>
```

This converts the checkpoint, builds SlowROM and FastROM cartridges, runs them on Snes9x and Mesen-S and compares the generated token IDs, all 1,360 KV-cache bytes, the final 512 logits and every layer checksum with the Rust integer reference. The validation student matched on both cores and both mappings (2,465 SlowROM frames, 2,056 FastROM frames). Report a speed only beside that parity result.

## What a finished model hands back

See "What a run must hand back" in [README.md](README.md): model card, rights manifest entries, eval receipts, parity on both cores, and speed only beside its parity tier. Weights and ROMs are never committed; name them by SHA-256.
