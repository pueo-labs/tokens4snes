# Model package contract (`t4s-pkg-v1`)

This document specifies the versioned model package contract (`t4s-pkg-v1`, `#104`) shared by the trainer (`tools/tokens4snes-train`) and the cartridge CLI (`tools/tokens4snes-cli`) via [tools/model_pkg.rs](../../tools/model_pkg.rs).

## Model families

Every package declares both `family` and its matching numeric `family_id` (`0..6`):

| `family_id` | `family` | On-cartridge graph (`src/pkg_runtime.s`) | Output fragment per `rt_step` |
| --- | --- | --- | --- |
| `0` | `stock-transformer` | Embedding, RMSNorm, int8 `Wq`/`Wk`/`Wv` + 1-head static-scale KV attention, `Wo`, int8 FFN (`W1`, ReLU^2, `W2`), int8 head, argmax | 2-byte LE token ID |
| `1` | `recurrent-text` | Embedding + hashed bigram/trigram, token shift, RMSNorm, T3 `Wz`/`Wv` + minGRU state update, T3 `Wo`, T3 router + routed expert `Wup`/`Wdown`, T3 head, argmax | 2-byte LE token ID |
| `2` | `picture-planner` | Summed prompt symbol embeddings, RMSNorm, T3 encoder, ReLU^2, T3 scene-plan command head | `d_out` unsigned command bytes (`8` bytes) |
| `3` | `critic` | Summed context+candidate embeddings, RMSNorm, int8 hidden, ReLU^2, scaled scalar head | 3 bytes (`score_i16` LE + accept byte `0`/`1`) |
| `4` | `speech-frontend` | Phone + phrase-end duration table lookup + int8 prosody projection | 4 bytes (`dur_ticks`, `pitch`, `formant`, `energy`) |
| `5` | `decision-policy` | Direct int8 observation vector, T3 hidden, ReLU^2, scaled action head, argmax + top-2 margin | 3 bytes (`action_u8` + `margin_i16` LE) |
| `6` | `song-writer` | Step motif embedding, T3 `Wz`/`Wv` + recurrent bar minGRU state, T3 pattern MLP, T3 event head | 4 bytes (`note`, `instrument`, `velocity`, `duration`) |

Keeping `stock-transformer` as family `0` allows existing llama2.c / `tok512` students and all six custom families to share one manifest format, one checker, one board packer, and one layout receipt.

## Manifest format (`t4s-pkg-v1`)

A manifest is a UTF-8 tab-separated record file (`key<TAB>value` for scalar fields, plus repeatable tagged table rows `sealed`, `corpus_doc`, `layer`, and `tensor`). Unknown scalar keys, duplicate scalar keys, duplicate tensor names, non-contiguous layer indices, and unsafe relative paths (`..` or absolute paths) are rejected fail-closed.

### Required scalar fields

- **Schema & identity:** `format` (`t4s-pkg-v1`), `family`, `family_id`, `name` (`1..=48` ASCII `[A-Za-z0-9._-]`).
- **Integer arithmetic binding (`#94`, `#121`):**
  - `rounding`: `half-up-carry` (`0`, single-rounding carry-out `#94`), `half-even` (`1`), or `floor-shift` (`2`).
  - `act_frac_bits` (`0..=15`), `logit_frac_bits` (`0..=15`), `accum_bits` (`16`, `24`, or `32`).
- **Tokenizer / symbol set:** `symbol_set_name`, `symbol_set_size` (`1..=4096`), `symbol_set_sha256` (64 lowercase hex).
- **Emission mode:** `emit_mode` (`rom-pack` or `asm-table`). `asm-table` is restricted to small packages with total tensor payload `<= 4,096` bytes.
- **Training & data provenance:**
  - `recipe`, `seed`, `trainer_rev`, `backend` (`cpu`, `cuda`, `rocm`, `vulkan`, `metal`, or `synthetic`), `optimizer`, `schedule`, `updates`, `parent_sha256` (`none` or 64-hex).
  - `corpus_source`, `corpus_rev`, `corpus_license`, `corpus_role` (`ship`, `research`, or `synthetic`), `corpus_split_rule`, `corpus_sha256`.
  - `teacher_spec`, `judge_rubric`, `eval_dev_summary`, `eval_sealed_sha256` (`none` or 64-hex).

`pack` refuses any package with `corpus_role=research` unless `--allow-research` is explicitly passed on the command line.

### Repeatable table rows

- **Sealed-set bindings (`#88`, at least 1 required):**
  `sealed<TAB><repo-relative-path><TAB><sha256>`
- **Optional per-document corpus bindings:**
  `corpus_doc<TAB><doc-name><TAB><sha256>`
- **Layer descriptors (contiguous `0..N-1`):**
  `layer<TAB><index><TAB><op><TAB><rows><TAB><cols><TAB><format><TAB><shift><TAB><accum_bound><TAB><tensor_name><TAB><scale_tensor|none>`
- **Tensor files (canonical little-endian, never committed to git):**
  `tensor<TAB><name><TAB><rel_path><TAB><format><TAB><shape><TAB><bytes><TAB><sha256>`

## Tensor formats and bounds

| Format | Layout | Domain & bound check (`model check`) |
| --- | --- | --- |
| `t3_gray` | Row-major `[rows, cols / 3]` bytes, 3 trits per byte | `cols` divisible by `3`; every byte must be an even Gray index in `0..=52`; worst-case dot `cols * 127 <= accum_bound <= 32767` (signed 16-bit T3 accumulator & bias guard). |
| `i8` | Row-major signed 8-bit bytes | Exact byte length; for matvec ops, worst-case dot `cols * 127 * 127 <= accum_bound <= max_signed(accum_bits)`. |
| `u8` | Unsigned 8-bit bytes (LUTs, lookup tables, inputs) | Exact byte length. |
| `i16_le` / `u16_le` | Little-endian 16-bit words (initial states, tables) | Exact `2 * elements` bytes. |
| `row_scale_u16_u8` | `rows` entries of 3 bytes: `num: u16` LE + `shift: u8` | Shape `[rows]`, length `rows * 3`, `num > 0`, `shift <= 24`, and `(accum_bound * num) >> shift <= i32::MAX`. |

## CLI commands

- **Validate package:**
  `tokens4snes-cli model check <manifest.t4s>`
  Checks schema, provenance, sealed-set presence, every tensor file length and SHA-256, every `t3_gray` / `row_scale_u16_u8` domain invariant, and every layer's worst-case accumulator bound before packing.
- **Emit generated ca65 tables (small models `<= 4,096 B`):**
  `tokens4snes-cli model emit-asm <manifest.t4s> --out <tables.inc>`
  Produces deterministic `.segment "RODATA"` `.byte` tables annotated with the manifest SHA-256 and per-tensor digests, matching the existing 32-byte gaze policy and 128-byte duration model conventions.
- **Pack onto a period cartridge board (`#105`):**
  `tokens4snes-cli pack <manifest.t4s> --board lorom256|hirom4m|exhirom6m --out <rom.sfc> [--receipt <layout.tsv>] [--allow-research] [--place-upper]`
  Runs `model check`, links `src/pkg_runtime.s` for the selected board, places all tensors without crossing bank boundaries, writes the 64-byte `PKG_HDR` (`T4SPKG1\0`) + 24 eight-byte descriptors at `$01:8000` (LoROM) or `$81:8000` (HiROM / ExHiROM), fixes the checksum, runs `sfc::preflight` and `BoardProfile::verify`, and writes a `t4s-layout-v1` receipt binding the manifest SHA-256, ROM SHA-256, and every bank/address/file-offset span.
- **Dual-core model-free CI check:**
  `tokens4snes-cli pkg-check --core <libretro.so>`
  Synthesizes a tiny `t4s-pkg-v1` package for each of the 7 families (`0..6`), runs 5 negative tamper checks, verifies `asm-table` emission on small families, packs across `lorom256`, `hirom4m`, and `exhirom6m` (including upper 2 MiB SlowROM far banks `$41`/`$42`), and verifies byte-for-byte parity (fragments, final logits, recurrent state, routes, manifest hash echo, and story-kit `DP=$0800` completion + `DP=$0900` mid-backend cancellation) on both Snes9x and Mesen-S.
