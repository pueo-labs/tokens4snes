# Reproducing the stock platform checks

Run these commands from the repository root. The host requires Rust and the
project's ca65 and ld65. The executable is under the CLI crate's target
directory. The [lineage verification guide](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/verification.md)
is the starting point for the parity tiers.

## Dependency checks

Dependabot checks GitHub Actions and both Cargo directories daily on weekdays.
[Each entry](../.github/dependabot.yml) groups minor and patch updates,
including the trainer's Burn crates, and leaves major updates separate.
The trainer uses
`burn-tensor` directly and enables standard library support on autodiff,
Flex and CubeCL. This removes the unused LibTorch chain that resolved
[zip 0.6](https://rustsec.org/advisories/RUSTSEC-2026-0369.html) and
[zstd-safe 5](https://rustsec.org/advisories/RUSTSEC-2026-0403.html) into
the lockfile. The previous build did not select that backend.

CI runs the following against one RustSec database snapshot. Maintenance
warnings remain visible. A vulnerability fails the job.

```sh
cargo +stable install cargo-audit --locked
cargo +stable audit --file tools/tokens4snes-cli/Cargo.lock
cargo +stable audit --no-fetch --file tools/tokens4snes-train/Cargo.lock
```

The trainer lockfile advances `llvm-sys` from 231.0.4 to 231.0.5. The next patch hides functions imported by pliron-llvm when CubeCL disables target initialization. Both CUDA and ROCm fail to compile with 231.0.6. [Upstream report](https://github.com/tracel-ai/cubecl/issues/2522) and [follow-up #259](https://github.com/pueo-labs/tokens4snes/issues/259). Recheck by 2027-01-07, sooner if fixed. No manifest ceiling or advisory suppression. RustSec also reports maintenance warnings for transitive `chrono` and `paste` with no fixed upgrade listed.

## Stock checks

**Attention revision.** [#194](https://github.com/pueo-labs/tokens4snes/pull/194)
corrects rounding of wide right shifts in the 65816 attention kernel.
Earlier hashes and frame counts for ROMs containing that kernel describe
the original builds, including the [18-run study](https://github.com/pueo-labs/tokens4snes/issues/142).
Rebuild before comparing timing. Keep token, KV, residual and logit checks
enabled. The [tool-call replay](https://github.com/pueo-labs/tokens4snes/issues/121)
exercises a trained checkpoint that exposed the difference.

**Single-rounding activation quantization (#94).** `src/rms64.inc` and
`src/bench_math.s` now perform one `round(v / t)` with ties away from zero via
the 5A22 hardware divider (`$00:4204-$00:4206`), matching the updated integer
reference in `tools/tokens4snes-cli/src/ref_model.rs`. `luts.bin` is unchanged.
Earlier checkpoint ROM digests below precede this revision. Rebuilt T0, T1 and
T2 checks on pinned `stories260K` matched on both Snes9x and Mesen-S in both
stock LoROM mappings:

| Check (#94 single round) | Mapping | Parity tier | Frames (Snes9x / Mesen-S) | Cartridge SHA256 |
| --- | --- | --- | ---: | --- |
| `first-token --emu` (BOS, 5 layers, 512 logits, ID 403) | SlowROM | T1 | 489 / 489 | `6a19f1e56aa8151d34c46177ebdeffa6c92b29efcff0c79aa83fd7ad8c98fa44` |
| `first-token --emu` (BOS, 5 layers, 512 logits, ID 403) | FastROM | T1 | 408 / 408 | `acec845f9c15c6f1a8778d5f204e6f8845c7512a86847cb761fb1dc2cb3f4e22` |
| `sequence --emu --count 8` (8 IDs, 2,720 KV B, CRC `9D4C`) | SlowROM | T1/T2 | 4,808 / 4,808 | `eda320d038d0351f3ffc178d73368e9e7899eaad349ae47e3f850a2f243302a4` |
| `sequence --emu --count 8` (8 IDs, 2,720 KV B, CRC `9D4C`) | FastROM | T1/T2 | 4,000 / 4,000 | `b2b22de1222e30e4707e0687bb07a06dc546b1892850c0d87195b54b561bec6d` |
| `probe-cart --tokens 4` (14 pos, 4,760 KV B, CRC `5B86`) | SlowROM | T1/T2 | 8,992 / 8,992 | `2bf238fdc08f4dd0c203b3700652b745e3440253701074e2f6fbb785e08a6d44` |
| `probe-cart --tokens 4` (14 pos, 4,760 KV B, CRC `5B86`) | FastROM | T1/T2 | 7,474 / 7,474 | `60756129709175e23200762aabf4b82645accba5a0e5627308393e2510269623` |
| `terminal-decode-check` (4 modes + B-cancel retry) | SlowROM | T1/T2 | 6,797 / 6,797 | `e3ea1a320d6440789c4726836452a3111965b3e6d66dea03a9f5280e89dcb544` |
| `terminal-decode-check --fastrom` (4 modes + B-cancel retry) | FastROM | T1/T2 | 5,671 / 5,671 | `f6af9f0c4b1a239df815aace5bc8087b3294dfe4b221c9057ee97d06dd8d22cd` |

See [docs/math.md](math.md#float-to-cartridge-stage-ablation-and-single-rounding-receipt-94-96) for the matching T3 and 300-excerpt stage ablation with 95% confidence intervals.

```sh
cargo test --manifest-path tools/tokens4snes-cli/Cargo.toml
cargo clippy --manifest-path tools/tokens4snes-cli/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" all
"$cli" rom-check build/blank.sfc
```

Run `"$cli" audit --native-names --core "$core"` to compare the 65816 filename classifier with the Rust R5 rule. The verifier packs the visible repository basenames and directed cases into a diagnostic LoROM. The native code locates the extension, handles trailing padding, folds ASCII case and reports each verdict in WRAM. Each run checks the completion byte, processed count and every verdict. Non-ASCII names and names over 255 bytes are counted separately and retain the host scanner's coverage. The regular `audit` command still checks all six repository rules. See [Extended SNES preflight and 3-way 65816 cross-check](#extended-snes-preflight-and-3-way-65816-cross-check-16-17) for the Wave 20A `cpu-audit-check` 3-way instruction, multiplier/divider, and parent-escape byte scanner cross-check (`#17`).

The public CI job runs the model-free cases, logs its Rust host triple,
assembler and linker hashes, and hashes the exact checked blank image.
Both GitHub workflows (`CI` and `Mesen-S cartridge verification`) invoke the Rust `ci` verb (`ci fetch`, `ci host`, `ci snes9x`, `ci mesen-s`) so contributors can run the exact same sequence locally with per-check timings, bounded concurrent workers (`--jobs N`), isolated scratch directories, and first-byte plus `(x, y)` first-pixel diffs on PNG mismatches:

```sh
"$cli" ci local --snes9x /path/to/snes9x_libretro.so --mesen-s /path/to/mesen-s_libretro.so --jobs 4
```

Use `ci fetch --cc65-dir <dir> --snes9x <path> --mesen-s <path>` to build or verify pinned binaries and print their SHA-256 digests. A green job covers the synthetic inputs in that revision. Checkpoint tests
require local pinned files in `models/`. The full emulator checks also
require locally installed libretro cores.

| Question | Run after building | Evidence |
| --- | --- | --- |
| Does the integer host stay close to float? | `"$cli" t3` | T3 top-1 agreement, KL and saturation counts on the pinned checkpoint. |
| Do the packed data fit? | `"$cli" layout` | Logical range readback, bank addresses and image capacity. |
| Does the full tokenizer run on cartridge? | `"$cli" tokenize --text "Once upon a time" --emu` | Exact ID sequence from the independent cores that expose WRAM. Only the pinned tokenizer is needed. |
| Do the banked Wq and W2 rows match the integer forward pass? | `"$cli" projection --scaled --kernel chain --position 50 --emu` | Both stock mappings, every raw and scaled row, saturation count. Repeat at positions 0 and 255. Host supplies the two input activations. |
| Does the token ID produce the correct attention inputs? | `"$cli" projection --from-token --kernel chain --position 50 --emu` | All normalized bytes, query/key/value projections, rotated query and key, and the packed query and 68-byte KV record match Rust. W2 still uses a supplied activation. |
| Does BOS produce the checkpoint's first greedy choice? | `"$cli" first-token --emu` | Both stock mappings match the Rust model on 340 cache bytes, 512 signed logits and token 403. Model-free CI repeats the comparison on synthetic weights. |
| Can the agent rank its five actions with a compact classifier? | `"$cli" first-token --tools-only --emu` | At BOS both cores match the full Rust classifier on all five logits, the winning tool, the gap and the decision to accept or request phrase scoring. |
| Can all eight query heads use the resident KV block? | `"$cli" attention-replay --emu` | All 64 layer-zero mixed lanes at positions 1, 50 and 255. Rust supplies the packed checkpoint operands. |
| Does the cartridge continue a prompt from its own cache? | `"$cli" sequence --prompt "By the lamp, Tom" --count 16 --emu` | Compare each greedy prediction, each tool ranking and margin, every cache record and the final 512 logits in both mappings. Count includes prompt positions. |
| Does the controller sample belong to the current frame? | `"$cli" pad-live` | Sixteen consecutive port-one button masks under a visible display, checked against the exact frames sent. A second ROM reads one poll early and must fail. |
| Does the rendered screen or an arithmetic control regress? | `"$cli" emu` | Cold title and pad pixels, result windows, planted checks and labeled timing spans. A core with no exported WRAM contributes framebuffer evidence only. |

At position zero the token-driven path also matches the complete layer-zero residual. The five-layer diagnostic checks every layer's KV record and the classifier at BOS. The separate sequence diagnostic exercises multi-position attention and next-token feedback. The stock
hardware receipt also needs board and region, cartridge and memory setup,
image digest, input sequence and output IDs. See the [wave plan](../ROADMAP.md)
and [measured projection and attention bounds](math.md).

## Sixteen-position layer and token receipts

Build the release CLI and run `sequence --count 16 --emu` once with
each text below passed as `--prompt`. All five cases passed on both
stock mappings in Mesen-S and Snes9x. The Rust core ran each image first.
The 16 positions include the prompt. The CRC starts at FFFF and includes
each generated ID as a little-endian word, beginning with the prediction
after the final prompt ID.

| Prompt | Generated IDs | Final CRC-16 |
| --- | ---: | --- |
| Empty (BOS only) | 16 | E998 |
| Once upon a time | 12 | 3826 |
| One day, a little | 11 | 8DC0 |
| Lily had a | 13 | B429 |
| Tim went to the | 11 | A8B5 |

The layer check compares 64 residual words after every feed-forward
addition, across five layers and all 16 positions. The token check compares
each ID and each intermediate CRC. A synthetic two-position CI case changes
a residual word, an earlier cache byte, a token and a CRC independently and
requires each corruption to fail. Longer runs, live pad input, MesenCE or
ares CI, and whole-token timing remain open.

### Effective bank for the FastROM enable

The reset preflight walks at most 96 bytes of the linked reset routine. To count an absolute `STA $420D` as enabling FastROM, the immediately preceding accumulator load must set bit zero and the known data bank must map the system registers. The 65816 starts with DBR zero. The check also recognizes adjacent bank pushes and pulls, an immediate accumulator push and pull into DBR, and the destination bank of a block move. A pull from an unknown stack location cannot establish the bank. A store at the same address in WRAM leaves MEMSEL alone. A 16-bit accumulator or index store beginning at the adjacent `$420C` can overwrite MEMSEL with its second byte. The reset check conservatively removes its earlier proof on such a write to a register mirror. The hot-path bus trace remains a separate check. [65816 bank register](https://www.sneslab.net/wiki/Bank_Address_Register) · [Block move operands](https://snes.nesdev.org/wiki/MVN)

### Display registers before the first picture

A console powers on with the window, color-math, mosaic and SETINI registers undefined. Emulators clear them, so a cartridge that never writes them looks correct in every emulator and can show a windowed, tinted or interlaced screen on a console. Every reset path now writes MOSAIC, W12SEL, W34SEL, WOBJSEL, WH0 to WH3, WBGLOG, WOBJLOG, TMW, TSW, CGWSEL, CGADSUB, COLDATA and SETINI while the screen is blanked. The shared `src/ppu_init.inc` macro holds that list.

`rom-check` enforces it for every image. From the reset vector it walks calls, returns, jumps and both sides of every branch, tracking M/X width, the data bank, direct page and immediate loads. A store to INIDISP whose known value clears bit 7 is a display-on store. If any path reaches one before all sixteen registers are written, the check fails and names the address and the missing registers. A path it cannot finish, such as an indirect jump or a call deeper than twelve levels, is reported as not checked. Before this change all 37 playtest images failed the rule. After it all 37 pass with no not-checked note. Diagnostic benches that never turn the display on are left to the forced blank of a hardware reset.

### Random power-on memory

`--power-on zero|ones|random:SEED` sets the memory every emulator run in that process starts from. The default is `zero`, the harness behavior before this option. With Snes9x the harness writes WRAM and VRAM through the libretro pointers before the first frame, and writes ARAM through the first 64 KiB of the `SND` block of a save state taken before the first frame. It reads all three back and fails if the core did not take the bytes. Each memory gets its own SplitMix64 stream from SEED. Snes9x exposes no CGRAM, OAM or DSP register state, so those keep the core's reset contents. Mesen-S cannot be touched before its first frame, so the harness selects its `All 1s` or `Random Values` option instead. That option covers WRAM, VRAM, CGRAM, OAM and ARAM, but its random values come from the core's own unseeded generator.

Snes9x CI runs the published picture, pulse, afterimage, intermission, turtle, gatehouse, stage, museum, comet, measure, notice, layout, bus, lifecycle, row-cost, native-name and kana replays three times: zeroed, `random:1` and `random:2`. Every replay and every published PNG and WAV must match byte for byte on all three starts. In CI the three passes together took 4 minutes 26 seconds. The title and scalar kernel checks below keep explicitly cleared WRAM, because their unwritten guard bytes are part of the compare, so they are not part of the random loop. The Mesen-S random option found one real fault: Pulse Deck glass echo played one sample of the power-on echo ring, because FLG unmuted the DSP before EVOL was zeroed. Every driver now zeroes EVOL and EDL while reset keeps FLG muted, and only then unmutes. A local Mesen-S pass of its workflow under its random option matched after that fix.

## Independent cold boot and scalar kernel CI

The workflow builds the libretro core from [Snes9x 1.63](https://github.com/snes9xgit/snes9x/releases/tag/1.63), commit `921f9f7b83660eb44ad263022a57a4a029057c37`. This is a host test tool. To repeat with the core built by `make -C libretro` in that checkout, run:

```sh
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- snes9x-check --core /absolute/path/to/snes9x_libretro.so
```

The Rust frontend gives each boot an isolated directory and uses the core defaults. On frame eight it checks every active pixel against the eleven title glyphs, their shadows and the field. A second valid-checksum ROM swaps the first two glyphs. It must reach the pixel mismatch. These two boots preserve ordinary power-on WRAM. The eight kernel images use explicitly cleared WRAM so the unwritten tail guards have defined values. Receipts include core and ROM SHA-256, frames, WRAM offsets and the exact bytes matched against the Rust runner. This job uses model-free vectors. The packed-model sequence receipts and D14 emulator pair have separate evidence.

The following jobs run on each core. Rust compares the result at the listed WRAM address against the host proof. A cursor check also requires a clear fault byte at `$0011` and the exact byte count at `$0018`. The unit suite compares every row with the jobs used by the emulator harness.

| Both-core kernel | WRAM start | Zero tail bytes | Check fault and cursor |
| --- | --- | ---: | --- |
| t0 | `$0400` | 2 | no |
| math | `$0400` | 2 | no |
| tok | `$0400` | 0 | yes |
| scan | `$0400` | 0 | yes |
| rescale | `$0400` | 0 | yes |
| attn | `$1200` | 0 | yes |
| av-mix | `$1200` | 0 | yes |
| ternary | `$0400` | 0 | yes |

A second GitHub-hosted job builds the Mesen-S libretro port at commit `9e4fdeb9b336470bc96beb8765b2e79c86a2da1e` and runs the same title, eight kernel images and live controller checks. Both jobs reject an incorrect CRC in the first result word and a ROM that finishes its arithmetic but never signals completion. The Mesen-S title uses its ordinary random power-on RAM option. The scalar and controller cases select `All 0s` at boot so the unwritten result guards have defined bytes. The command checks the loaded library identity and requires exported WRAM for every kernel. Each run logs the actual built library's SHA-256. The Mesen-S job also compares the Notice Board, both Cape Orion gallery captures and the speaking portrait byte for byte. Wave 20A (`#17`, `cpu-audit-check`) additionally runs a 3-way 65816 hardware/instruction cross-check against Snes9x and Mesen-S (see [below](#extended-snes-preflight-and-3-way-65816-cross-check-16-17)). [Mesen-S build instructions](https://github.com/libretro/Mesen-S/blob/9e4fdeb9b336470bc96beb8765b2e79c86a2da1e/COMPILING.md) and [pinned workflow](../.github/workflows/mesen-s.yml).

```sh
git clone https://github.com/libretro/Mesen-S.git /tmp/tokens4snes-mesen-s
git -C /tmp/tokens4snes-mesen-s checkout --detach 9e4fdeb9b336470bc96beb8765b2e79c86a2da1e
make -C /tmp/tokens4snes-mesen-s/Libretro -j2
"$cli" mesen-s-check --core /tmp/tokens4snes-mesen-s/Libretro/mesen-s_libretro.so
```

The controller case starts from the scripted keyboard, then polls 16 consecutive JOY1 values and reuses the 65816 keyboard composer for fresh button edges. Right, left, down and A enter `AS` from this replay. The early-read control must return stale input, even though the busy-edge witnesses were recorded. Rust independently derives the expected events from the injected controller sequence, verifies the prompt bytes, CRC and complete nametable, then checks every active framebuffer pixel including the new cursor. Both local cores finish polling at frame 20 and display the checked picture at frame 64. This is a keyboard receipt. The packed integration below uses the same composer.

## Cape Orion regional replay

Run `"$cli" region-check --core "$core"` once per core. The host builds the ordinary English and Japanese authored SlowROM images and runs stock preflight first. It changes only the [destination byte](https://snes.nesdev.org/wiki/ROM_header) and checksum in memory for the probes. Production preflight continues to reject PAL headers. The probe never exports a ROM.

The title must survive A held through boot. Each loaded core must report the requested region and a matching field rate through libretro. The same timed pad script then reaches the old tape, files both endings and opens the logbook after a fresh boot. The checks read localized text from the 256 by 224 display and compare the entire 32 KiB battery before and after viewing the log. At nominal 60 Hz the clue and ending checks sample fields 48 and 145. At 50 Hz they sample fields 40 and 121. These are scheduled observations, not latency measurements.

Snes9x 1.63 (`921f9f7`) and Mesen-S 0.4.0 returned these results locally. All twelve runs matched SRAM SHA-256 `0e10e998e363baedace37a7c50b9cdce95e27109c6b43109bd217bb11c40a405`. The region and rate checks reject a 60 Hz PAL run. See [libretro's Snes9x timing reference](https://docs.libretro.com/library/snes9x/).

| UI | Profile | Destination | Core region | Fields/s | Diagnostic ROM SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| en | JP | 0 | 0 | 60.099 | `def6e828a3bb97a6eb1fca105d316f993b43b06f556f4886fec0ea101d1de4ec` |
| en | US | 1 | 0 | 60.099 | `57656cdca0da8e8dd64cc3d83de98a2dfcdd5db79ab0b1b22e8d81664e8009df` |
| en | EU | 2 | 1 | 50.007 | `71f6626fbd70e52288dcbc05f4ff1bc719262b17cad1a0a66a2948897d2a41cb` |
| ja | JP | 0 | 0 | 60.099 | `14e06fdec96f61cfc5f78c334fc767c20458ffd55f723ac9688176bc32346fc1` |
| ja | US | 1 | 0 | 60.099 | `0adc85a698c49fbe501242d6a75dcb2265a3d4fa658ee0267c99d999e4b7226c` |
| ja | EU | 2 | 1 | 50.007 | `37658154297ecf0e8826fb7793163526e7bbebbd2b531780eaf0a37a3c7edf35` |

This covers the authored archive only. Other titles and live modes remain unqualified across regions. [Issue #68](https://github.com/pueo-labs/tokens4snes/issues/68) also requires active inference, video and audio budgets, overscan, language support and physical board, shell, controller and lockout records.

## Native ternary projections

`ternary-bench` assembles 20 small LoROM images and checks all 5,120 rows on each of Snes9x and Mesen-S. Each CI core job also runs these images after the eight kernel checks above. The Rust 65816 core checks the same images in `t0`, including the bank, MEMSEL and every code read address. On each emulator the proof checks the program bank, completion, fault, stack sentinel, vector bias, every table word and every signed output. The matrix at each width is identical across layouts. It covers zero, both signed extrema, the last lane, every pattern in each full group and seeded irregular rows. A partial group pads with zeros. See the [layout and timing bounds](math.md#22-packed-ternary-row-diagnostic).

**T0 matched on both cores.** The table shows the larger of the two nominal H/V master-clock costs per real weight, rounded to three decimals. Setup is the larger nominal total for all builds across the full 256-row run. Each column includes only the builds through that row count. The three- and four-weight packings are called T3 and T4 here. These labels count lanes, independent of parity tier.

| Width | Layout | Table bytes | Code bytes per row | FastROM setup | FastROM 64 rows | FastROM 128 | FastROM 192 | FastROM 256 | SlowROM 256 |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 64 | T3 | 1,188 | 22 | 74,048 | 42.705 | 33.630 | 30.601 | 29.086 | 35.623 |
| 64 | T4 | 2,592 | 16 | 129,768 | 50.922 | 35.177 | 29.882 | 27.235 | 32.921 |
| 64 | T3 strided | 1,408 | 22 | 74,048 | 42.562 | 33.482 | 30.452 | 28.937 | 35.473 |
| 64 | T4 strided | 4,096 | 16 | 129,768 | 50.562 | 34.680 | 29.383 | 26.737 | 32.423 |
| 192 | T3 | 3,456 | 64 | 215,520 | 38.960 | 30.197 | 27.271 | 25.806 | 31.626 |
| 192 | T3 strided | 4,096 | 64 | 215,520 | 38.804 | 30.017 | 27.088 | 25.624 | 31.443 |
| 192 | Mixed | 5,886 | 55 | 313,712 | 44.277 | 31.573 | 27.312 | 25.179 | 30.619 |
| 192 | T4 tight | 7,776 | 48 | 389,144 | 48.309 | 32.579 | 27.299 | 24.654 | 29.807 |
| 192 | T3 strided, rebuild every 64 | 4,096 | 64 | 862,084 | 38.804 | 38.788 | 38.783 | 38.781 | 46.785 |
| 192 | Mixed, rebuild every 64 | 5,886 | 55 | 1,254,856 | 44.277 | 44.339 | 44.333 | 44.328 | 52.846 |

**Sharing the input.** Four 64-row projections can share a table if they read the same quantized vector. The paired FastROM mixed control rebuilds four times on the same matrix. T0 matched on both cores at 2,178,812 nominal clocks with rebuilds and 1,237,576 with reuse, a 43.2% reduction. The strided T3 control falls from 1,906,124 on Mesen-S and 1,906,164 on Snes9x to 1,259,464 on both, about 33.9%. For routed experts, group the up projections by input. Charge separately for each distinct down input. Requantization scales may differ. Test whether sharing the input bytes affects task quality.

**Measurement limits.** Each image runs one reset phase with the display blank and interrupts off. The input is already in WRAM. The input signs affect construction branches and the packed codes affect indexed page crossings. This is a single deterministic code stream per layout. The H/V spans include native table construction, code loads, bias removal, result stores, tile transitions, refresh and the intervening latches. The empty pair is shown separately and never subtracted. Each receipt reports the ROM digest, tile spans and field crossings. Totals use 1,364 clocks per scanline and four per dot, without correcting sub-dot phase, long dots or the short line on alternate fields. Small differences of a few clocks are inconclusive. Row counts are nested prefixes of one matrix and are not independent samples. Costs exclude routing, activation quantization, recurrent updates, requantization, real bank transitions, NMI, audio and display work. The tight layout leaves just 416 bytes outside its tables in the low mirror. No live game, full token, physical timing or model accuracy follows from this kernel test alone; [#87](https://github.com/pueo-labs/tokens4snes/issues/87) subsequently closed with a GO verdict on the complete 2-layer interruptible recurrent token measured [below](#native-ternary-recurrent-token-go-no-go-87).

## Four-level activation lookup

`ternary-bench` also checks 20 Q2 images per core. Four run the existing T4 kernel with prequantized input, four use ROM lookup on the same two matrices from raw WRAM bytes and twelve exercise all 256 four-lane keys in two mappings. Together with the 20 images above, that gives 10,240 checked row results per core. [The derivation](math.md#22-packed-ternary-row-diagnostic) includes the accumulator and error bounds.

**T0 matched on Snes9x and Mesen-S.** These are the larger nominal H/V master clocks per real weight, including setup once, on the same measurement protocol as the native projections above. The rebuild control uses strided tables at width 64 and tight tables at width 192. Both implementations must reproduce the same signed dots after rounding. The control receives rounded bytes before the clock starts. ROM lookup pays to select the activation levels and pointers and restore the output scale. At width 192 the tight control stores outside the low WRAM mirror while ROM lookup stores inside it. Compare whole layouts here. The time saved cannot all be attributed to the lookup instruction.

| Width | Implementation | FastROM setup clocks | FastROM 64 rows | FastROM 128 | FastROM 192 | FastROM 256 | SlowROM 256 |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 64 | Rebuild | 129,768 | 50.562 | 34.680 | 29.383 | 26.737 | 32.423 |
| 64 | ROM | 6,292 | 24.924 | 24.112 | 23.841 | 23.706 | 28.984 |
| 192 | Rebuild | 389,144 | 48.309 | 32.579 | 27.299 | 24.654 | 29.807 |
| 192 | ROM | 18,804 | 21.719 | 20.938 | 20.678 | 20.549 | 25.129 |

At width 192, FastROM T0 matched on both cores. At 64 rows the larger total falls from 593,620 to 266,884 nominal clocks (55.0%). At 256 rows it falls from 1,211,788 to 1,010,008 (16.7%). On Snes9x the row tiles alone take 822,644 clocks with rebuild and 991,204 with ROM. The advantage comes from cheaper setup. Measure again before extrapolating to taller shared projections. Charge the 43,264 bytes of ROM tables and maps to each board budget once and reserve room for instructions.

**Cost in precision.** Against the original signed-byte inputs, the mean absolute raw dot errors across the 256 rows were 84.723 at width 64 and 129.625 at width 192. Peak errors were 351 and 692. Even an input of zero maps to +32. The matrices exercise arithmetic and addressing. A trained model could behave differently. Before selecting this path, compare matched ternary students on integer dev loss and task success, check activation outliers and repeated zeroes, then replay complete tokens with routing, display and audio. No full-token timing or model quality result follows from T0.

[T-MAC](https://arxiv.org/abs/2407.00088) studies lookup-based low-bit inference on CPUs. [BitNet a4.8](https://arxiv.org/abs/2411.04965) studies mixed activation precision including four-bit layer inputs. Neither establishes that four activation levels preserve assistant quality on a 65816.

## Controller to packed inference

Run `sequence --live-pad` with the pinned checkpoint and tokenizer. Each stock mapping boots one 512 KiB image twice. The two runs receive different pad states. Bank 14 composes three letters at most and passes their ASCII bytes in WRAM to the pinned 512-piece encoder in bank 15. The encoder admits at most five IDs including BOS and the space prefix. Layer zero reads those IDs from WRAM, then feeds each greedy choice back after the prefix. The host computes its expectation separately.

| Entered | Cartridge IDs | Three generated IDs | Legal tool proposal and Q9 gap |
| --- | --- | --- | --- |
| AS | 1, 410, 447, 437 | 295, 412, 415 | SEE, 363 |
| QQ | 1, 410, 473, 473 | 425, 412, 340 | SAY, 348 |

Both Mesen-S and Snes9x matched all five layer residuals, the resident KV records, generated IDs and CRCs, final logits, and per-position tool decisions in both mappings. The QQ replay holds A across successive frames. The composer commits once per press. At six positions the SlowROM SHA-256 was `3d01edd76f0baa35bbac81f5758e05a174b145e0815c58282a4fcb0ee0e51208` and FastROM was `ec03de23003c0b411ab9b7dec15f3824232fffc5638fd4055d7f835ab5c028db`. Both input schedules used the same image for their mapping. These are local emulation receipts.

### Visible generated text

After each generated piece, the 65816 looks up each generated ID in a display table derived from the pinned tokenizer. It writes the prompt and result into a 2 KiB WRAM tilemap at `$7E2800`. At the next VBlank, DMA channel 0 transfers the complete map to BG1. The diagnostic uses 30 columns and up to 16 output rows, uppercase A through Z, space, comma, period and apostrophe, and a question-mark glyph for other characters. The first piece is visible while later model positions are still running. The scroll and context gauge have separate full-turn receipts below.

The AS replay displays `ARAH` and the QQ replay displays `UACK`. The decoded strings from the reference are `arah` and `uack`. Every active pixel matched the reference on Mesen-S and Snes9x in both mappings. The first six-position display experiment used `dc5c4926a048ad919ec1b3b369156f8c2d7b777fb031e3276b3682c1bff5f962` (SlowROM) and `6d1a0b662554e3130d230b829c8d076b7473106b8c04e562c7c641097a50de41` (FastROM). The short fragments test the data path. A useful writing experience needs longer, player-paced turns.

CI also assembles a complete cartridge from deterministic synthetic matrices and a 512-piece test vocabulary. It enters AS in pinned Snes9x, checks all five layers, cache records, logits, generated CRCs and tool rankings against Rust, renders the generated pieces across a line break, and rejects a stale prompt. The synthetic check runs without either checkpoint file.

### Player-paced editing

The compact six-position build waits indefinitely for Start, accepts up to three letters and acknowledges each edit with a VBlank tilemap transfer. The AS replay types A and S, erases S with B, retypes it and submits. QQ holds A twice with a release between presses. The two schedules submit at different frames. The synthetic terminal CI case uses ordinary emulator power-on WRAM. `build --target terminal` runs header preflight before publishing the finished file. The default output remains local in `build/terminal.sfc`. The current default has eleven positions and the eight-cell editor described below.

### Streaming receipts

The first generated piece now publishes the complete result map. Subsequent pieces update the shadow at its saved cursor and DMA only the newly occupied words, including row-wrap padding when needed. The transfers start at VBlank, with HDMA disabled. A separate replay stops at the first visible piece and checks the whole framebuffer before the terminal can signal completion. The full run checks the final framebuffer, all layers, cache records, token CRCs and tool decisions. The Rust frontend borrows emulator WRAM to poll a completion byte and copies the snapshot only when the byte matches.

| Input | Start supplied before frame (zero based) | First visible piece | SlowROM frames from supplied Start | FastROM frames from supplied Start |
| --- | ---: | --- | ---: | ---: |
| AS | 110 | AR | 2514 | 2097 |
| QQ | 80 | U | 2519 | 2102 |

T1/T2 matched on the six-position runs. Both Mesen-S and Snes9x returned the same frame counts per mapping. Counts end at the first checked framebuffer, including polling, prefill, inference and display. SlowROM SHA-256 is `94cdbb762fd5065aa44df9f347da07849bba266047147f7d294ca3d540c5351e`. FastROM is `a2df33bf21de6f3275e5e48cc580c21fa4075ef5ad28f92d2d39098e2c302f63`. These emulator frame counts leave a substantial wait after Start. Avoiding prompt-only classifier work and improving the measured matrix kernel are relevant next experiments.

The position-zero rotary identity shortcut preserved the AS and QQ T1/T2 runs and both framebuffer checks. On AS, Start to first fragment fell from 2514 to 2497 emulated frames for SlowROM and from 2097 to 2083 for FastROM. Both local emulators agreed. The compared images, with only the identity shortcut on this six-position path, are SlowROM `08a7437db9e52b86616739c31685eadf029d3aaa3736964930272fe6c6055138` and FastROM `7ec0f4b89ef014dae53afc3e4a928d2044af31dd91ba11449a50ac58c7db3d4c`.

### Long-sequence diagnostic

For more than 16 positions the ROM stores one CRC-16 over all 128 raw residual bytes for each layer at each position. It additionally retains exact residual words at positions 0 through 15, 84, 255 and the final requested position. Every KV record, greedy ID, running generated-token CRC, tool decision and final logit still has an exact comparison. The stage counter is 16-bit. A test changes an intermediate layer CRC, milestone residual words and the last token CRC and requires each change to fail. The first 17-position BOS run on the Rust CPU matched 5,780 KV bytes and ended with token 401 and CRC 9360 in both mappings. The keyboard accepts 6 through 256 positions. Long keyboard builds use a separate ID buffer at $7e3000 and keep the display cursor above it. The independent Snes9x fixture drives 17 positions through the controller path and checks the scrolled text, prompt, cache, logits, tool results and CRC B78C.

The response pane occupies rows 6 through 21. A character beyond the
sixteenth line shifts the fifteen retained rows and clears the bottom
line in WRAM. The next VBlank uploads 1,024 bytes for the scrolled pane.
An ordinary append sends only its changed span. A separate 60-byte
tilemap span updates the context gauge even when the generated piece is
empty. Its sixteen cells represent sixteen positions apiece, with two
independent ink rows per pixel column. FULL appears beside the gauge once
the used count reaches the cartridge's compiled position count, eleven on
the default build and 256 on the long build. The Snes9x fixture compares every
pixel at four and seventeen used positions. The first draw uploads the
whole tilemap. See [VRAM access](https://snes.nesdev.org/wiki/Reading_and_writing_PPU_memory)
and [tilemap entry size](https://wiki.superfamicom.org/backgrounds).

### Fixed scene prefix replay

`sequence --scene-prefix cold --prompt "Lily had a" --count 35 --mapping fast`
and the same command with `--scene-prefix dma` use the same integer weights
and greedy rule. Both skip prompt-only classifiers. The cold cartridge
computes all four prefix positions. The DMA cartridge reads a canonical
RKV1 blob from LoROM bank 14, transfers each 68-byte layer record through
the WRAM data port, and recomputes the last token before generating.
The build checks blob version, length, checksum, model identity and prompt
CRC. The on-cart reader takes its bounds from the assembled scene.

| Fixed prompt | Prefix positions | ROM bytes | Cold first decision | DMA first decision | Token CRC after 32 decisions |
| --- | ---: | ---: | ---: | ---: | --- |
| Once upon a time | 5 | 1,746 | 2,471 frames | 578 frames | CB67 |
| One day, a little | 6 | 2,086 | 3,023 frames | 598 frames | FC67 |
| Lily had a | 4 | 1,406 | 1,937 frames | 557 frames | 2162 |

Frame counts cover reset through the first classifier decision on the
FastROM diagnostic. Mesen-S and Snes9x agree. T1/T2 compare the computed
layers, every generated ID, the entire active KV and all final logits
against Rust. Interactive scene changes and physical setup have separate
receipts. Each image above includes one blob. CI also checks 1,360
synthetic bytes immediately after DMA and before layer zero can rewrite the
last slot. Changing its final V exponent and recomputing the ROM checksum
must fail at the fourth position, fifth layer.

### What a scene prefix saves during actual play

`console-bench --suite radio-prefix --fastrom --core <core>` plays the Cape Orion voice-stamp route twice. The two 512 KiB cartridges have identical game and prefix banks. The cold control feeds each of the six prompt IDs through all five layers. The shipped cartridge loads the versioned 2,086-byte RKV1 blob from bank 14, then computes its last prompt position. The listening screen, eight-token budget, weights, audio and controller trace are the same. A synthetic replay poisons the entire saved KV payload to prove the cold branch rebuilds its own cache.

| T1/T2 FastROM route | Fields from accepted request to first visible piece | Fields to first complete word and following word onset | Completion field from boot |
| --- | ---: | ---: | ---: |
| Cold scene prefix | 3016 | 4825 | 7435 |
| DMA scene prefix | 592 | 2401 | 5011 |

Mesen-S and Snes9x both observed the accepted request at field 56. Two fields after the caption-length change the verifier checked the actual screen for `LIVE  L` and `LIVE  LOUD N`. The 2,424-field saving applies to both visible milestones. Both routes reproduced all eight IDs, CRC F8AC, all 4,420 active KV bytes and the final 512 logits. The cold ROM SHA-256 was `5ab17e9ff8026f105dcaa089b3159c91536c890a646ec359715a474c3f48823b` and the shipped DMA ROM was `99623cdf90ce066556eb2f5feabc00c87472c458ea8884d2c98357cdfe36b375`. These are NTSC emulator playback measurements.

### Interrupting a live turn

`sequence --cancel-pad` types AS, presses Start at frame 110, holds B at
150 through 163, releases it, erases S, types Q and submits AQ at frame
250. The VBlank handler reads the controller without changing D, DBR, X, Y
or the PPU multiplier ports. Ordinary return restores the full accumulator
and interrupt flags. The handler sets a cancel flag. A matrix-row or attention-key boundary
then disables NMI, discards the work stack and reopens the saved draft. Starting again resets
the sequence position and cache write cursor. The new turn only reads slots
it has populated. B also reopens the draft after the final result.

The independent Snes9x fixture checks WRITING, the writing footer and the
original draft at frame 118, then the restored editor, both letters and
the note STOPPED  DRAFT KEPT under the draft at frame 180. Reset clears
the cancel flag, so a cold boot and a return after a finished turn show no
note. The next edit removes it. On the
real checkpoint FastROM, Mesen-S and Snes9x both encoded AQ as
`[1, 410, 447, 473]`, generated `[425, 412, 340]` and displayed
`uack`. All five layers and the final cache and logits matched a clean
Rust forward pass for AQ. Its SAY proposal had a 30 Q9 margin and
requested phrase scoring. This is a measured low-confidence route.

### Cape Orion authored route

`midnight-check --core <libretro.so>` builds the 32 KiB cart, cold-boots
each replay with normal WRAM and compares the visible clue and ending to
the actual controller route. Both Mesen-S and Snes9x checked the voice
stamp, three-pulse clue, both endings, return to title and Back. The
reference also compares all 32,768 landscape pixels against the source
palette after native rendering. The converter deduplicates original
four-plane tiles. BG1 displays the shore. BG2 selects one of four resident lighthouse beam maps
with one register write per field. High-priority BG3 displays
the five-by-seven lettering. Snes9x runs the routes in CI. The authored
route supplies the model-off control. During model inference the NMI selects
the next beam phase without touching the multiplier or starting DMA. The
framebuffer oracle compares the full landscape at two different beam phases
while the radio is busy.

### Full 256-position BOS replay

FastROM image `8e53651acb601b5a163a5c5770dba326eac2b1e20cf52c3e6d2f165c595c050d`
completed at frame 456,003 on Mesen-S and Snes9x. T1/T2 passed against Rust
through position 255. Both cores retained the same 256 greedy decisions,
87,040 cache bytes, 512 final logits and generated-token CRC 74F4. Each
of the 1,280 layer results has a CRC, with full raw residual comparisons
at positions 0 through 15, 84 and 255. This receipt predates the exact
softmax division cutoff. Its frame count covers reset through completion.

The SlowROM counterpart completed at frame 553,524 on both independent
cores, ROM `3dd35bdb2ec90b50bdc0f78c1a2ab6463887bd9893abcf3ec73f24e29a06188e`.
Both mappings yielded CRC 74F4. After the exact attention cutoff, all
the same T1/T2 checks passed, with the following reset-to-final-decision
emulator counts. Each row matched independently in Mesen-S and Snes9x.

| Stock mapping | Frames for 256 BOS decisions | ROM SHA-256 |
| --- | ---: | --- |
| SlowROM | 418,472 | `fb9e9b06652e63ee395e894af74c7951cc4f433bcc5149ed807cadd9509cf823` |
| FastROM | 345,951 | `6c3899a48ef50b6c16e07b9297d3d200664e7248dddebd2bc12fe37211e5ac48` |

### Live Cape Orion relay

The optional 512 KiB SlowROM shares the authored night watch. At the
entry screen X tunes in, B skips the reply and the two filing choices
always belong to the player. A fixed RKV1 scene prefix loads from bank
14. The five stock layers then generate eight IDs before control returns
to the game in bank 15. The text and the fixed clue occupy separate rows.

For the scene prefix `Lily heard a`, both Mesen-S and Snes9x produced
`278 277 418 297 414 293 411 426`, CRC F8AC, displaying ` loud noise.`
on the LIVE row. Before enabling filing during inference, the completed
frame appeared at 6,021 from reset in
the T1/T2 replay, with X supplied at zero-based frame 55. This is a wait
of about 99 seconds at NTSC pace. The radio is optional. B during the
model run discarded the fragment and the same authored raw-entry ending
remained available. The four-token, model-free CI fixture tests the
same bank transition and silent fallback with a synthetic checkpoint.

### Cape Orion battery log

Select at the title reads up to four recent filings, newest first. Each
records the inspected clue and the player's filing decision. The standalone
and model-enabled boards declare 32 KiB battery SRAM. Only the first 32
bytes are reserved for the log. Each 16-byte slot holds a commit marker,
a wrapping generation, a count and four packed two-bit choices. Each
payload word has a stored complement. Filing invalidates the destination
marker and writes it last after the new contents. The previous slot stays
valid throughout.

The replay copies the cartridge battery bytes between fresh core instances,
checks the actual logbook lettering, files five nights, and exercises
generation wrap. It cold-boots every byte prefix of the first filing, the
first append to the other slot and the first overwrite of an occupied slot.
Every read checks all four display rows and preserves the complete battery
image. Changing any one of the 14 marker, payload or complement bytes in
the newest slot restores the preceding filing.
These are emulator power-loss simulations. No battery data is committed.

### Filing while the relay is receiving

A scripted press at frame 80 switches to the raw filing during compute. A
framebuffer check at frame 95 requires the cursor on the new choice and
the receiving label still visible. A at frame 105 files it. At frame 118
the ending is on screen, SRAM contains the chosen clue and raw filing,
and the pending text length is zero. The VBlank handler changes only the
two BG3 cursor cells on a selection edge. It samples the joypad after
observing auto-read start and finish. A confirmation or cancellation
transfers control after the current compute boundary.

With no intervention, the stock T1/T2 replay still produces CRC F8AC.
Both Mesen-S and Snes9x completed at frame 6,030 from reset. The native NMI preflight
follows direct branches across a 256-byte window and rejects a reachable
instruction that would fall through or straddle its end. The reset
trampoline keeps its separate 96-byte inspection bound.

The standalone title explicitly marks the model off. X on its watch log
reveals an authored archive transcript on the same row used for the live
relay. The pulse route reads "THREE BELLS THEN HOME" and the stamp route
reads "I KEPT THE LAMP LIT". The model-free replay checks both transcripts
and both endings after reading them.

### Full controller turn after cancellation

The 256-position FastROM terminal at SHA-256
`3be22146cb74c9b1cd7c0b31b8ba0876700c88ea7c3974aa71c209d9815a84aa`
passed the AS-cancel, edit, AQ-resubmit replay in Mesen-S and Snes9x.
The cartridge encoded AQ as `1 410 447 473`. T1/T2 matched all 253
continuation IDs, the 87,040-byte final cache, 512 logits and layer
receipts. Both cores displayed the first piece at frame 2,217 after Start
at frame 250, and matched the final scrolled transcript and FULL gauge.
The model repeated several sentences during this turn.

### Greedy DRY on the stock cartridge

The fixed prefix "She said she said she said" produces 18 generated IDs
in a 24-position FastROM replay. The Rust CPU, Mesen-S and Snes9x match
all adjusted and original final logits, all 8,160 KV bytes and T1/T2
layer receipts. Token CRC is C63A. Both external cores finish at frame
15,531 with ROM SHA-256
`c0b8de9cc900104d2b60a18267a6ba725577cf04133314faa8a9bbe85fd81e1a`.
The independent fixture checks the maximum DRY penalty on token 401.
The AQ cancellation and resubmission replay also passes with the switch
enabled at 24 positions.

### Notice Board active display budget

The 32 KiB authored archive initializes the full 2048-byte BG1 tilemap. On later input the 65816 compares the old and new text for rows 19, 21 and 23 in WRAM, stages up to three complete transfer descriptors, then waits for VBlank. Each changed row transfers just its first through last changed word. The room tiles, palette, title and controller legend stay resident. The scratch allocation is 320 bytes for the old HUD rows, 18 bytes for descriptors, eight bytes for H/V samples and 14 bytes of direct-page counters. The scene has no OBJ or audio transfers.

Run `notice-check --core <library>`. The route checks every room pixel, the key text rows, clue ownership, refusal of a bogus source and the exact transferred byte count calculated independently from the expected captions. For ROM `2e91648554934b901a856783d88fbfc1350d6d25a8d760a0af99404ab0775c9e`, the six active updates transfer 50, 74, 50, 78, 80 and 44 bytes. The largest update is the return to Mira, previously a full 2048-byte transfer. Its latched interval is scanline 225 dot 25 through 226 dot 254 in Snes9x and scanline 225 dot 26 through 226 dot 256 in Mesen-S. Every sampled transfer finished in NTSC VBlank on both cores. These are emulator counters spanning setup, DMA and loop work. Production of the queue occurs before the opening latch.

For a proposed row schedule, use `tile-spans --setup 48 --cell 16 --dirty 1,2,6,7,8,20,21,30`. With those illustrative clock costs, the optimal spans are 1 through 8, 20 through 21 and 30 alone. They cost 320 units versus 512 for isolated cells and 560 for the full row. The offline tool only combines cells in one legal row. The native game uses the simpler one-span-per-changed-row rule measured above.

The stage replay presses Right with Y or A, then Left with B. It checks the cue on the right and a single swap on the left while the buttons stay down.

The Vanishing Act also keeps the stage map resident. Replaying the same wing uploads zero bytes, moving the hand uploads ten, and changing the message alone uploads 64. In the three-act emulator replay the gaze and message together used 1344 bytes. The largest act transition used 1728 bytes, down from the previous full 2048-byte map. The stage now reads the controller during the VBlank reserved for each live upload and dispatches its fresh edges immediately afterwards. All eight sampled transfers started on NTSC scanline 228, after auto-read. The largest finished on line 239 on both Mesen-S and Snes9x. A regression alternates silk, swap and encore on adjacent fields. It checks a caught swap held for four fields, the omitted-cue control, a fresh reveal, an immediate encore and the visible response to a swap on the next field. The earlier cartridge missed that last input. The stage suite also checks the volunteer, sound and interrupted saves.

The stage also keeps the 2048-byte tilemap in WRAM between controller fields. Changing wings rewrites five tile words. A message change writes the new text and clears the rest of its 30-word caption area, so shorter messages erase their predecessors. Either edit previously rebuilt the entire shadow map and all its labels. A diagnostic seeds two untouched tile words after boot. Both survive the message and hand edits, then the next gaze change replaces them. The VRAM transfer sizes above are unchanged. Before and after this change, the curtain-call PNG matched byte for byte on each core and the eight interrupted-save checks passed.

X alternates between the last caught swap and the successful reveal on the same trick. The cartridge keeps the cue for each catch in three temporary words. A catch looks at the prop and a reveal looks away, so the two poses differ in one gaze bit. The replay checks both wings, a held X, a clean act, advancing from a catch and the unchanged best record.

At curtain call the stage suite now holds A to open the trick with the most catches, cycles through every successful cue and pose, checks that B restores the scores and resets from inside the replay. A spotless run opens on the finale and leaves the same clean battery record as a show without a replay. Each snapshot uses the gaze and cue saved at the successful swap, so replay never asks the volunteer to decide again.

A second rehearsal sends one-field Right, bell, Left, reveal and encore inputs at boundaries 12, 24, 36, 48 and 60. The test reads all three caption rows on every completed field through five fields after each edge, and captures stereo PCM on the same run. Both cores first showed each complete change two fields after its input boundary (maximum and nearest-rank p95 both two across these five moves). Every sampled screen matched the old or new captions in full. The bell was active on both channels through the reveal and encore. These counts describe the emulator input and framebuffer callbacks on this route. Controller polling, television output and other games have separate timing.

### Postcard Harbor, Vanishing Act and Museum battery profiles

Use the profile for the cartridge being checked. Each builder runs the same check before writing its image.

```sh
"$cli" build --target picture --prompt "a little sailboat at dusk" --out build/postcard.sfc
"$cli" rom-check build/postcard.sfc --postcard-harbor
"$cli" build --target vanishing-act --volunteer learned --out build/stage.sfc
"$cli" rom-check build/stage.sfc --vanishing-act
"$cli" build --target museum --out build/ferry-chest.sfc
"$cli" rom-check build/ferry-chest.sfc --museum
```

All three profiles check the exact game title, battery-backed board type, North American destination and zero maker code. Postcard Harbor and The Vanishing Act require 32 KiB SlowROM and release zero. The general ROM inspector trims trailing spaces and zero padding from titles and rejects non-printable bytes in the remaining text. Postcard Harbor declares 2 KiB of SRAM. Its two 1024-byte pages occupy the entire window at `$70:0000..07FF`. Each page uses 781 bytes for the commit marker, body and CRC. The stage declares 8 KiB of SRAM. Each volunteer reserves two 8-byte slots and uses six bytes in each. The learned, attentive and distracted builds reserve `$70:0000..000F`, `$70:0010..001F` and `$70:0020..002F` respectively.

The Ferry Chest profile accepts the 32 KiB SlowROM authored build and the 512 KiB FastROM live build. Both reserve two 8-byte case files at `$70:0000..000F` on its 2 KiB battery board. Each legacy slot holds a commit marker, format version, generation, evidence and note bytes, and the three complements. The live release-1 profile additionally requires two 49-byte records with stride 64 at $70:0010, carrying the verified live IDs and model identity. Release 0 remains readable.

Add `--museum-hdma` to `rom-check` in place of `--museum` for the turntable editions. It inspects the linked chart bank and verifies channel 1's direct-mode destination, bank-local table address, split and terminator, and VBlank enable sequence. The two writes of 7 cover the upper 128 lines and the final 1 selects Mode 1. A changed target at $211B or $210D, an unsupported channel setup, a pointer below the ROM window or a missing terminator fails with bank/address evidence, even with a valid cartridge checksum. This check is specific to the Museum routine. Other HDMA owners need their own evidence.

The linker places a 14-byte versioned layout declaration at `$00:FF90`. It identifies the game, SRAM base, slot stride, used bytes per slot and slot count. The verifier checks record overlap, the end of the entire reservation and the selected game's expected allocation. The declaration shares its address and size constants with the native save routines. The gallery and stage controller replays separately exercise writes, interrupted saves and cold boot recovery. Ordinary `rom-check` still accepts legacy images that pass its checks. An explicit game profile reports a missing or unsupported declaration. Regression tests rebuild valid checksums after changing header or layout fields.

### Playable scene captures

The [published screen inventory](screenshot-sha256.txt) records the exact PNG bytes for the diagnostic and game captures. `hygiene` checks every visible file under `docs/screens/` against that inventory, including files awaiting commit. When adding or replacing a capture, review its source art and emulator frame, then run `LC_ALL=C sha256sum docs/screens/*.png > docs/screenshot-sha256.txt`. The Museum and speaking portrait each have a separate guide with their art sources, controls and replay. [Museum](ferry-chest.md) · [Voice and portrait](voice-and-portrait.md)

**Reading the screenshots on GitHub**

The [display copies](previews/) repeat each pixel of a 256 by 224 frame in a 3 by 3 square. This makes the lettering readable at 768 by 672 without smoothing edges or changing colors. The diagnostic detail uses 6x. Wider diagnostic captures retain their original dimensions. The [native captures](screens/) remain the inputs to replay verification.

After updating a capture, run `cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- previews --write` from the repository root. The Rust tool uses `flate2` to compress the larger RGB rows. Omit `--write` to check the inventory and every decoded pixel. The CLI test suite runs the same check.

The [recording inventory](audio-sha256.txt) covers every published WAV under `docs/audio/`. Snes9x CI regenerates a chorus from A Good Measure's first song, both bass-edit comparisons, the two pond calls and an English workshop phrase from controller input and compares each complete file. After a reviewed change to the instruments, score or route, regenerate the recordings with the guide commands and run `LC_ALL=C sha256sum docs/audio/*.wav > docs/audio-sha256.txt`. The guides identify the native instrument sources and controls. [Guitar recordings](good-measure.md) · [Pond recording](turtle.md)

The README shows three games and one [chat transcript](models/chat-v1.md#controller-replays). The [story transcript](#story-terminal-transcript) remains a separate reference. Mesen-S supplies the two watch logs and Notice Board at frame 48. Snes9x supplies the remaining CI routes, including the audio-only Glass Echo replay. The CLI removes overscan and writes native 256 by 224 RGB. The cores expand five-bit colors differently, so use the indicated core for byte comparisons. Each stage checks the ROM digest from the replay as well as the published file bytes. The CI routes need no external model. The original chat and story captures use local checkpoints. The README shows the recorded HELLO text replayed on the new chat screen. CI also drives the [keyboard](screens/rune-keys.png) and checks the scrolling transcript. CI checks their pixels against the recorded text and context meter.

The [Quick calculator screen](models/chat-v1.md#quick-mode) uses local chat weights. Run `quick-check --core "$core" --request "SEVEN DIVIDED BY TWO" --capture division.png` with Snes9x. CI also checks the saved draft, labels and division result against font pixels without a checkpoint.

For [Mara's calculator](models/chat-cast.md), run `cast-check --core "$core" --capture mara.png` with Snes9x and checkpoint D. This includes an interrupted turn, an independent draft per editor, calculator follow-ups and a separate full neural replay. The synthetic cartridge runs the controller tests in CI. An offline check covers the stored portrait, keyboard, question, tool label and result.

The terminal gallery ROM uses the source-only fixture to reproduce [the editor](#playable-terminal-decoding-settings) before inference. It checks the FOG starter and all four decoding modes, capturing field 59. A second run captures [Rune](rune.md) at field 120 and checks his poses against prompt progress. Postcard Harbor captures his caption view at field 24. The stock-model reply checks still require the pinned files. Voice Workshop also runs in the separate pronunciation and listening checks.

| Capture | Core | Cartridge SHA256 |
| --- | --- | --- |
| [cape-orion](screens/cape-orion.png) | Mesen-S | `57656cdca0da8e8dd64cc3d83de98a2dfcdd5db79ab0b1b22e8d81664e8009df` |
| [cape-orion-ja](screens/cape-orion-ja.png) | Mesen-S | `0adc85a698c49fbe501242d6a75dcb2265a3d4fa658ee0267c99d999e4b7226c` |
| [notices](screens/notices.png) | Mesen-S | `0ed17bd38a6063113b6b975004673395c948c5465bf83634cffb62af951a7a88` |
| [terminal-reply](screens/terminal-reply.png) | Snes9x (local checkpoint) | `ac96375d340f446579ebac4141791a0280a5c5bcaac10c4be8aabfa60e3530e9` |
| [chat-cast](screens/chat-cast.png) | Snes9x (local checkpoint) | `caee3fd7c8e91faf2e27db9e5b4e63bdbe7191b892aad3854ee14c06f20f7eff` |
| [chat-quick](screens/chat-quick.png) | Snes9x (local checkpoint) | `2c36bdc0467cbaafeebdaf8670ae311456486c4dd607bf295028e48d0d44e3ad` |
| [chat-v1](screens/chat-v1.png) | Snes9x (local checkpoint) | `fcaabc0390a3409349d02638d243d5ebd166b6fd83eb1965256afdd46fdfa6cc` |
| [terminal-decoding](screens/terminal-decoding.png) | Snes9x | `c37791f938a5e6654efed98b4a9564df57c323193756850b7f0a223642d1ce3e` |
| [rune-chat](screens/rune-chat.png) | Snes9x | `75750ed5274163e974aa8b9c623b85ffa73017e0e18011187e7f4adc84b321ea` |
| [voice-workshop](screens/voice-workshop.png) | Snes9x | `f7675787956e9c4f0865eaba1655ec38c3f4e07ea5ff17c2e1146c29917f2de7` |
| [postcard-harbor](screens/postcard-harbor.png) | Snes9x | `06737087023a992be8d8c059e18f29c6e158b140ae079e2153d7a8d62fa9dbb9` |
| [picture-pair](screens/picture-pair.png) | Snes9x | `698999285577e64b97dae30703bb86f7e2d4422bdb59a8dee059fa916e42c329` |
| [vanishing-act](screens/vanishing-act.png) | Snes9x | `1050716cf5dcd01910ca7e7ed9df64d1149a7033d2b140a2ccc3f49c1a8aab8c` |
| [intermission-matinee](screens/intermission-matinee.png) | Snes9x | `7e095c6ada518db3a6d98028d94a7bccf0f55b16fb957dfa2ba787200174935d` |
| [turtle-dive](screens/turtle-dive.png) | Snes9x | `585fe8073c59fd9415c20719a393e1dabd83008768c97812df5a5fb6e7eae674` |
| [comet-dispatch](screens/comet-dispatch.png) | Snes9x | `234b1aee86473196b59f34e3a1dbc5f1b759feb47a55c4c52b8aeaec9a107050` |
| [measure-yard](screens/measure-yard.png) | Snes9x | `7b4d67e9f56c07f1d8d31e2b63386d8330b892839b328c0128f0a6306ac83e92` |
| [pulse-deck](screens/pulse-deck.png) | Snes9x | `4cb7ba0a8f28bf087e574fbe0cb9390b05bbc729261c307efa27b13fc2e9bbcb` |
| [pulse-jam](screens/pulse-jam.png) | Snes9x | `c89e71763d8d90f7811de4a86991260576232409f38db08a511183a3d71faa9a` |
| [pulse-glass-echo](audio/pulse-glass-echo.wav) | Snes9x | `47bf2fecc6f50afb6fe946171314d8702d91fbc1ce1cca46587e5364ebd9c8f5` |
| [night-bus](screens/night-bus.png) | Snes9x | `60a7814b69a3cea353bd580073763463cabf364636e2158cd396676a4d7b7365` |
| [afterimage-sessions](screens/afterimage-sessions.png) | Snes9x | `9354d56b519bb03c6e86de3bdf67254ffff1b0e8e430c1d0f8b359f14c057770` |
| [last-waltz](screens/last-waltz.png) | Snes9x | `26e261b4d6d1ecd8c02620b1c02dc5c9b2de3aa92ee8ca0b785a41c852695a88` |
| [ferry-chest](screens/ferry-chest.png) | Snes9x | `7748db2b12f689a8bf882766b26842c1fa6bcc7d56158f4f3f7ef6fb4b554f17` |
| [measure-cadence](screens/measure-cadence.png) | Snes9x | `9035f63d443c016f66f4f414309e18e379f6f8f3fb16184bc8c44334298ed4ea` |
| [picture-turntable](screens/picture-turntable.png) | Snes9x | `4706943a3c19b44de2a526845e68386158a5bda3589c8d2f488976ac9c19ec9b` |
| [wharf-lantern](screens/wharf-lantern.png) | Snes9x | `04baad3e6521d5941558cbac84d0e87989207a5f0511ae3ab2d08b540283a859` |
| [signal-flags](screens/signal-flags.png) | Snes9x | `174544075d5a3c11f78aa201651e7f3233287d8a780643eaefc9ef4a34a924ff` |
| [gatehouse](screens/gatehouse.png) | Snes9x | `19404f34d73ab6a0e086059220921f296540ef90c1beb01424c82da5da2f8173` |

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" ci gallery-mesen --core /usr/lib/libretro/mesen-s_libretro.so
for power in zero random:1 random:2; do
  "$cli" --power-on "$power" ci gallery-snes9x --core /usr/lib/libretro/snes9x_libretro.so || exit 1
done
```

The Mesen-S gallery also checks the four boot and pad diagnostics byte for byte. Add `--diagnostic-dir build/new-diagnostics` to keep the four PNGs in a new directory, even if a comparison fails. They come from the same title and pad replays as `TOKENS4SNES_SHOT_DIR="$shots" "$cli" emu`. The inventory test accounts for each screenshot through a gallery replay, a separate workflow comparison or one of nineteen local checkpoint captures. The [terminal inspector](#terminal-cache-inspector) uses the real model and a separate cancel-and-edit replay.

### Local checkpoint receipt provenance

The nine rows below started with Snes9x replays of the local checkpoints at `638d94d`. The three chat ROMs were rebuilt at `479b41d` after adding the separate authored control. Cast and Quick retained their hashes. The default 64-position build at both `32bc062` and `479b41d` produced the same bytes on a fresh build. The earlier `54ea67712e10` entry did not reproduce for the listed command. The chat watch lists include the shared pad, output and font sources. The earlier single-rounding change in `src/rms64.inc` affected seven images whose watch lists omitted that shared input. The two terminal hashes stayed the same. The gallery above and earlier capture notes retain the hashes of the images used for those captures.

For the Japanese counterpart of `midnight-live`, append `--language ja`. The Snes9x replay at the same revision produced `be59a05e611e31b095f3c9e1381a2ec9732df08ff7bf39aba41a090a309d0152`. Both locales matched all eight live radio IDs at T1/T2 with CRC `F8AC`.

`tokens4snes-cli ci receipts` checks the guide and screenshot bindings and verifies every watched path exists. In a full clone it also checks the revision of each current entry against the game sources below and the shared projection, embedding, normalization, rotary, attention and feed-forward sources listed in `PROJECTION_SOURCES`. A planted change to `rms64.inc` must invalidate an otherwise unchanged receipt. For the six public stock `stories260K` rows below, `tokens4snes-cli ci models` fetches `stories260K.bin` and `tok512.bin` from pinned commit `0bd21da7698eaf29a0d7de3992de8a46ef624add` with exact size and SHA-256 checks; public `CI` runs `TOKENS4SNES_REQUIRE_STOCK_MODEL=1 cargo test`, `convert`, `t3`, and five Snes9x stock checks, and the scheduled `stock-receipts.yml` workflow runs all six stock rows on both Snes9x and Mesen-S plus the 256-position FastROM replay (#282). The three chat rows remain local.

`tokens4snes-cli rom-digests --check-docs` covers the shorter ROM digests quoted in the notes below, the ones written as 12 or more hex digits followed by `...` or as exactly 12 hex digits. It rebuilds the cartridges of 39 check verbs without an emulator core and fails when a digest quoted beside one of those verbs is not a prefix of a cartridge that verb builds today. It needs `ca65` and `ld65`, fails without them, and runs as the last step of `ci host`. `rom-digests [--verb <name>]` prints the current values. A line is bound to the registered verbs it names in backticks. A table row or bullet that names no check verb is bound to the registered verbs named in its `###` section. The check leaves four kinds of digest alone and counts each kind in its report: package and manifest digests (a span that starts with `pkg` or `manifest_sha256 =`), table, sealed-file and CRC values (the words before the span end in `SHA`, `SHA-256`, `SHA-256 prefix` or `CRC` without `ROM` in front), a digest with the words `historical ROM` in front of it, and a digest on a line that names only check verbs with no registered builder. It also allows one unmatched digest for each cartridge that needs a weight file, which today means the two stock replays of the board check, and lists those as not built. Full 64-digit digests are outside this check. The guide and provenance bindings above cover the ones they name.

| Receipt | Status | Revision | Cartridge SHA256 | Watched sources | Replay command |
| --- | --- | --- | --- | --- | --- |
| chat-cast | current | `479b41d43dad01a2013c2e52e92c7c6a812c4f47` | `9352ec959b437560889127ddb12140df0c0117f756cf1d19bb3adefbcfac403e` | `src/chat_cast.s`, `src/chat_cast_score.inc`, `src/chat_desk.inc`, `src/terminal_editor.inc`, `src/first_position.inc`, `src/quick_math.inc`, `src/quick_search.inc`, `src/quick_prefix.inc`, `tools/tokens4snes-cli/src/chat_v1.rs`, `tools/tokens4snes-cli/src/chat_cast.rs`, `src/bench_pad.s`, `src/terminal_output.inc`, `tools/tokens4snes-cli/src/chat_font.rs`, `tools/tokens4snes-cli/src/padbench.rs` | `cast-check --core "$core"` |
| chat-quick | current | `479b41d43dad01a2013c2e52e92c7c6a812c4f47` | `c3004a8edb44c75b953f6b07490eaca7d141969d75479f735263b40b2763055b` | `src/chat_desk.inc`, `src/terminal_editor.inc`, `src/first_position.inc`, `src/quick_math.inc`, `src/quick_search.inc`, `src/quick_prefix.inc`, `tools/tokens4snes-cli/src/chat_v1.rs`, `tools/tokens4snes-cli/src/quick_chat.rs`, `src/bench_pad.s`, `src/terminal_output.inc`, `tools/tokens4snes-cli/src/chat_font.rs`, `tools/tokens4snes-cli/src/padbench.rs` | `quick-check --core "$core"` |
| chat-v1-display | current | `479b41d43dad01a2013c2e52e92c7c6a812c4f47` | `e175f1c704a98c183d7f3f8de4dc718efccc70c482ffab5a02dfcf14e4328f3d` | `src/chat_desk.inc`, `src/terminal_editor.inc`, `src/first_position.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc`, `tools/tokens4snes-cli/src/chat_v1.rs`, `src/bench_pad.s`, `src/terminal_output.inc`, `tools/tokens4snes-cli/src/chat_font.rs`, `tools/tokens4snes-cli/src/padbench.rs` | `chat-check --core "$core"` |
| terminal-fastrom | current | `638d94d1e053f6632e1f1aec30cfd883c82654bc` | `f6af9f0c4b1a239df815aace5bc8087b3294dfe4b221c9057ee97d06dd8d22cd` | `src/terminal_opening.inc`, `src/terminal_layout.inc`, `src/terminal_editor.inc`, `src/first_position.inc`, `src/bench_projection.s`, `src/rms64.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc` | `terminal-decode-check --fastrom --core "$core"` |
| terminal-slowrom | current | `638d94d1e053f6632e1f1aec30cfd883c82654bc` | `e3ea1a320d6440789c4726836452a3111965b3e6d66dea03a9f5280e89dcb544` | `src/terminal_opening.inc`, `src/terminal_layout.inc`, `src/terminal_editor.inc`, `src/first_position.inc`, `src/bench_projection.s`, `src/rms64.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc` | `terminal-decode-check --core "$core"` |
| turtle-live | current | `638d94d1e053f6632e1f1aec30cfd883c82654bc` | `db4449acf1571236c05232b20ae73defa0fbc41391fb55f530148bbdad08d5a2` | `examples/turtle/turtle.s`, `examples/turtle/step.inc`, `examples/turtle/dive.inc`, `examples/turtle/wildlife.inc`, `examples/turtle/thought.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc` | `console-bench --suite turtle --model-on --core "$core"` |
| comet-live | current | `638d94d1e053f6632e1f1aec30cfd883c82654bc` | `68fb0950eea7b3969dc57796948365221af2cfea4c439284e032b5e3fca05daf` | `examples/comet_dispatch/dispatch.s`, `examples/comet_dispatch/convoy.inc`, `examples/comet_dispatch/signoff.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc` | `console-bench --suite comet --model-on --core "$core"` |
| museum-live | current | `638d94d1e053f6632e1f1aec30cfd883c82654bc` | `1614bb8d1efbad46815c4be168d233a95fcb1a99a3962d508a838008d9729ccb` | `examples/museum/museum.s`, `examples/museum/live_curator.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc` | `museum-check --model-on --core "$core"` |
| midnight-live | current | `638d94d1e053f6632e1f1aec30cfd883c82654bc` | `b0290d509fbddb7cdf041416ddcfa54060b84659d4739f69907973e42f333d35` | `src/midnight.s`, `src/midnight_live.inc`, `src/bos_attention.inc`, `src/sequence_attention.inc` | `midnight-check --model-on --fastrom --core "$core"` |

The full FastROM two-prompt controller replay (`sequence --live-pad --count 256 --mapping fast`) completed on both cores with one ROM, SHA256 `1aa3e6c400d37aa49413a128be56c081dac6f543ff583e8e7dac535b2fc97155`, the same image as playtest-kit image 29. AS encoded as 1,410,447,437 and first displayed “ar” by frame 2070 after Start at 110. QQ encoded as 1,410,473,473 and first displayed “u” by frame 2045 after Start at 80. Both cores matched the full scrolled framebuffer, 253 generated IDs and all 87040 final KV bytes for each prompt. The cancel-and-replace AQ route above has its own cartridge digest.

### Station action desk

Build with `build --target action-desk`. Run `action-desk-check --core <library>` with the pinned inputs to check the two controller routes. The first single-turn 512 KiB FastROM SHA256 was `513c34b3220760e72aae7f596f045a5fe62514cfb7fe03f7a386b6074c9f7deb`. The native keyboard, tokenizer, five transformer layers, constrained scorer and confirmation screen all execute on the cartridge. The options and observations come from an authored five-entry table. Accepting a proposal writes a bounded session value in WRAM. The next draft clears it.

AS accepts Start at frame 110 and offers SEE at frame 2066. On the second route B interrupts AS, restores the draft and lets the player replace S with Q. Start submits AQ at frame 250. HOLD appears at frame 14943 on Snes9x and 14944 on Mesen-S. The interval of about 14693 frames includes tokenizer, inference, the close-call branches and rendering. The check compares the actual framebuffer before commitment, then holds A and verifies only the expected confirmation and observation. A at frame 3000 accepts ON for SEE; A at frame 16500 accepts SET for HOLD. A framebuffer capture of the accepted HOLD is available with `--capture <new.png>`. CI uses synthetic weights to exercise the real keyboard-to-confirmation path with Snes9x.

The first two-turn FastROM was `4237750b3871df53fedc9950185f79f6cbe9f5d8a96b9b5787c337cef0d516e6`. Once the player accepts a nonfinal action, X appends its authored observation IDs to the original keyboard prefix and submits one follow-up. The source table carries at most six IDs per observation. A five-ID draft and six-ID observation leave five positions for the close-call scorer in the 16-slot budget. B returns to the original editable draft. A final WANT action ends the exchange. On AS the accepted ON produced the seven-ID prefix `1 410 447 437 410 321 426`. Its 2,380 KV bytes and the next SEE proposal matched the Rust oracle. The first acceptance and the follow-up each require a separate controller edge. The current cartridge reuses the resident prompt. AQ followed by SET offers SEE with a margin of 343, and all 2720 retained KV bytes match a cold Rust forward pass. [Cold and resident replay measurements](math.md#reusing-the-action-desks-accepted-prefix).

### Held-out station orders on the host

Run `tools --station-holdout` with the stock checkpoint. Repeat with `--model build/student-fit-1.bin --model-sha256 bc618a20d4f661a19c820c845ebe9e9f86aafed7bf181c6e20ef7687c4042a19` for the [first stock-shaped student](model-lab.md#fit-64-independent-gains-on-paired-scenes). Each run calibrates the first-token gap on the original 200 prefixes before it reads the reserved orders. The five choices are SEE, SAY, HOLD, PLAY and WANT. The game supplies the inventory and the order revision. A changed order rejects a proposal at commitment.

The fixture crosses ten orders with five names and four board states. The tools are all ready, one unrelated tool is unavailable, the requested tool is unavailable, or the order changes after scoring. A stale order intentionally has the same visible prompt as its current counterpart. Two orders have no matching tool. Of 200 decisions, 80 require an action and 120 require no action. Authored routing reads the order's structured intent. The model sees the prompt and the visible inventory. These scripted cases measure adherence to station orders. [Order fixture](../test/dialogue/station-actions.tsv)

| Routing policy | Stock correct action / 80 | Student correct action / 80 | Correct final outcome / 200, stock / student | Forward positions per 200 | Host seconds per decision, stock / student |
| --- | ---: | ---: | ---: | ---: | ---: |
| Authored | 80 | 80 | 200 / 200 | 0 | <0.000001 / <0.000001 |
| Full phrase | 13 | 11 | 63 / 61 | 10605 | 0.01125 / 0.01430 |
| First token with phrase fallback | 13 | 11 | 63 / 61 | 10515 | 0.01112 / 0.01428 |
| Closed IDs, full classifier then mask | 12 | 12 | 62 / 62 | 6105 | 0.00599 / 0.00764 |
| Closed IDs, indexed classifier | 12 | 12 | 62 / 62 | 6105 | 0.00598 / 0.00733 |

Both calibrations reached 190/200 phrase agreement, at Q9 gaps 1129 for stock and 972 for the student. On the held-out decisions the raw first token agreed on 98/200 and 93/200 respectively. Each checkpoint accepted four shortcuts, two wrong, and sent the other 196 cases to the phrase scorer. Routed agreement was 198/200 for both. The closed classifier could abstain with EOS but proposed an action on every case. Game-state checks rejected all 50 stale model proposals and 40 stale authored proposals. No stale or unavailable action committed. A legal action could still be unhelpful: the stock phrase route missed the required outcome 137 times and the closed route missed it 138 times.

The closed classifier reads rows 394, 336, 381, 337 and 391 when their actions are available, plus abstain row 2. Equal scores prefer abstention, then tool-table order. All 1,100 selected Q9 logits per checkpoint matched the full classifier followed by the same mask. Equal scores and both signed saturation limits have separate synthetic controls. The 200 final classifier calls cover 70,400 indexed weight products against 6,553,600 full-head products. The stock native Action Desk above still uses its original scorer.

Times are the median of three release runs on a Ryzen 7 7840U, using the Rust integer reference and identical decisions. The timer includes cold prompt forwarding, scorer and host state checks. Tokenization and model loading precede it. The indexed comparison verifies its logits as part of the receipt. These host samples give no console speed result. Retain authored controls for the game. A scored controller replay comparing both routing modes on the same native challenges remains open.

### Indexed station classifier on the 65816

Run `station-head-check --core /usr/lib/libretro/snes9x_libretro.so` and repeat with `mesen-s_libretro.so`. Both FastROM diagnostics execute the same five layers on the actual AS and AQ Action Desk prefixes. After final RMSNorm, one ROM scores all 512 vocabulary rows and applies the inventory mask. The other addresses the authorized 64-byte rows and their two scale bytes directly in the original packed banks. Both consume the same short ROM inventory, pick the first tied maximum with abstention first, and publish only a proposal.

The six-row indexed AS ROM SHA-256 was `9ac5d163cf152e7025521c189960c9aae98bd2c08fc4d765c70f6fd317f4d1b0`. Both cores passed T1 for all 1,280 layer residual words and all 1,360 KV bytes per prompt. All 512 dense logits, every indexed Q9 value and the closed-choice result matched the integer reference in each fixture. The timer includes copying the IDs, projection, rescaling, masking or indexing, and selecting the winner. It begins after final RMSNorm. Each frame number comes from sampling WRAM once per emulated video field.

| Draft and authorized actions | Closed winner | Full / indexed head, observed field boundaries | Full / indexed completion field from reset |
| --- | --- | ---: | ---: |
| AS, all five actions plus abstain | SEE (394) | 42 / 1 | 1924 / 1883 |
| AQ, SAY unavailable, four actions plus abstain | HOLD (381) | 42 / 1 | 1926 / 1885 |
| AS, no authorized action | Abstain (2) | 42 / 0 | 1924 / 1882 |

The single-row head started and completed between the same two samples. A zero boundary count still includes 64 weight products and final rescaling. With all six rows, the indexed head covers 384 products versus 32,768 for the full head. Most of the four-position wait precedes the classifier. These are fixed-prompt station diagnostics. The player-confirmed Action Desk and its full-phrase fallback use their existing classifiers; there is no measured gameplay speed change. The model-free unit test also exercises nonadjacent IDs including vocabulary rows zero and 511.

### Playable Station Shift

Build the opt-in two-order cartridge with `build --target action-desk --station-policy indexed --out build/station-shift.sfc`. Choose `full` for the same closed policy using all 512 classifier rows, or `authored` for the station guide. Omitting the option opens the original phrase-scoring desk. All three Station Shift ROMs use the same keyboard, player controls, order checks and scoring.

![Station Shift offering SEE for the call-sign order with a score of zero](previews/station-shift.png)

Snes9x captured the indexed cartridge at field 2450, after SEE appeared at field 2144 and before the player tried to file it. ROM SHA-256 is `79992431794962032a84b4382c2a05f351c1a12842485938bc131ed240e56a71`. The stock Snes9x replay compares this published frame pixel for pixel.

Type **AS** and press Start to answer the call-sign order. Left and Right move through legal actions, A files the selected action, and B returns to the draft or interrupts inference. The first order requires SAY. Filing it awards one point and takes SAY off duty. Type **AQ** for the dial order and file HOLD to finish with two points. The editor names the open order without its action, for example TYPE AS  FOR THE CALL SIGN. The panel shows its initial proposal separately from the player's selection. An incorrect legal choice displays “CHECK THE ORDER” and leaves the ledger alone. A direction pressed with A only moves the cursor. A filing clears the proposal and selection and shows FILED. A draft that is not the open order shows NOT THE OPEN ORDER in their place. After the shift the classifier still answers WAIT, which ends the replay, and the board shows ALL ORDERS FILED and permits no more filings.

| Policy | AS proposal | AQ proposal after SAY leaves service | AS / AQ fields from Start to visible proposal | Correct proposals | Player score |
| --- | --- | --- | ---: | ---: | ---: |
| Full model head | SEE | HOLD | 1955 / 1958 | 1/2 | 2/2 |
| Indexed model head | SEE | HOLD | 1914 / 1916 | 1/2 | 2/2 |
| Authored guide | SAY | HOLD | 3 / 3 | 2/2 | 2/2 |

Run `action-desk-check --station-policy indexed --core <libretro.so>` and repeat with `full` and `authored`. Add `--capture build/shift-proposal.png` to save the first verified proposal. Mesen-S and Snes9x each matched the two proposal screens, the cleared screen after the first filing, both filed actions, the score, final abstention and the ALL ORDERS FILED screen. The controller first cancels AS and resubmits at field 230. It tries to file SEE, selects SAY with a simultaneous direction and A, confirms with a fresh A and holds it. On AQ, submitted at 2780, the cursor and classifier both exclude SAY. A fresh A files HOLD. The guide executes neither tokenizer nor inference on this route.

For each completed model decision, both cores matched the Rust integer reference at T1 on all 1,280 layer residual words, all 1,360 KV bytes, every authorized Q9 logit and the resulting action ID. The indexed AS and AQ proposals appeared 41 and 42 emulator fields before their full-head counterparts, about 0.7 seconds at 60 fields per second. The first model proposal still required player correction. These two authored orders demonstrate score parity and an actual controller-visible timing difference. The broader [held-out station evaluation](#held-out-station-orders-on-the-host) remains the usefulness test.

### Native stereo controller diagnostic

Run `sound-check --core <libretro.so>`. Add `--capture build/station-cues.wav` to hear the checked stereo samples at the rate reported by the core. The 65816 uploads 281 bytes starting at audio RAM $0200, including a four-byte sample directory entry at $0300 and a nine-byte looping BRR sample at $0310. The SPC700 consumes a sequence number and a cue identifier. Held buttons produce one event per press. Both independent cores acknowledged three events on ROM `1d243d301e40037dde0168deb55283bebc71ca48a992085bcb30c6c5bf0ea0de`. The screen is a Mode 0 legend in a slate field and cream ink: STATION SOUND CHECK, A LOW TONE, X HIGH TONE and B MUTE, with a gold TONE row. The check reads every legend row and the tone row at fields 20, 70, 120 and 175, which showed OFF, LOW, HIGH and OFF on both cores, and requires the tone row in a different ink from the title. Over 30-frame windows both stereo channels crossed zero in the positive direction 250 times after A and 374 after X. The initial and post-B windows were silent. Peak sample magnitude differed between Snes9x (4782) and Mesen-S (5040). The check allows for this output-level difference and compares pitch, signal presence, silence and acknowledgements.

The diagnostic uses the console's IPL transfer protocol and one DSP voice. Game sequencing and sampled speech have separate acceptance checks. [SPC700 port and upload reference](https://wiki.superfamicom.org/spc700-reference)

### Midnight Signal receiver audio under inference

On the first X press the live radio uploads the resident sound bank. Its timer runs at 64 ticks per second. The station cue keys off after 128 ticks. B sends an immediate key-off while returning the player to the authored route. All IPL acknowledgement loops have a timeout. A sound startup failure leaves the model path available.

On live ROM `58ab8d5c6811a4c472da1c059be7d6b461edd33bdb31360bc13bd6fa9b065679`, Mesen-S and Snes9x each measured 250 positive crossings per channel in the 30-frame listening window. Both channels were silent before X, after B, and in the uninterrupted replay after the cue expired. Both cores returned the eight reference IDs `278 277 418 297 414 293 411 426`, T1/T2 CRC `F8AC`, at frame 6030. Run `midnight-check --model-on --core <libretro.so>` to repeat the battery, beam, clue, cancel, PCM and integer replay checks.

With the three-product rotary kernel, the live radio ROM digest is `6dc905b44ed21832d938b0674514708ceb6e198fd73d09c7405fe26430bb8a1f`. The eight IDs and F8AC CRC are unchanged. [Kernel arithmetic and before/after frames](math.md#three-product-rotary-study-and-the-bos-identity).

### Midnight Signal filing with the receiver on or off

Title-screen Y switches between live reception and the authored tape on the same 512 KiB cartridge. A held Y changes the mode once. On ROM `d8049b4a20097c96ef7a6f40c571f2f9fee509c4fa00f98c934ac1ce504703c1`, Mesen-S and Snes9x returned the eight reference IDs above at frame 6003 (T1/T2, CRC `F8AC`).

The replay first presses X at frame 55. The complete eight-token result arrives about 5,948 frames later, roughly 99 seconds at 60 frames per second. This is the emulated wait for the full line. The player can file either ending during that wait.

The filing replay crosses each clue (operator stamp or pulse cadence) with each ending (correction or raw entry). It runs each route on the standalone tape cartridge and in both modes of the live cartridge. A direction pressed with A moves the cursor and leaves the log blank. A fresh A press files the selected ending. The replay checks the displayed choice and ending, the game state in WRAM, and equality of all 32,768 battery bytes across the three configurations for each route. Run `midnight-check --model-on --core <libretro.so>` for the full checkpoint replay.

#### Checking packed model ranges

After `convert` has produced the local canonical-v1 tables, run `rom-check build/midnight-live-fast.sfc --midnight-fast --packed-tables tables`. The check rebuilds the expected stock allocation from those files and compares every occupied range with the finished cartridge. A mismatched byte reports the tensor or table name, CPU bank and address, file offset and both values. The English SlowROM and FastROM receiver, FastROM terminal and Action Desk each matched 75 ranges totaling 288067 bytes. The builder also runs this check after installing layer code and game data. It checks placement and contents against the supplied files. Checkpoint provenance comes from the converter, and actual fetched addresses require execution evidence.

Run `first-token --bus-audit --emu` to follow the five stock layers and full classifier from reset. The Rust 65816 trace counted 270,188 data bytes read from the nine packed banks in each mapping. For every such read it checked the issuing opcode bank, data bank and current MEMSEL bit. Three independently rechecksummed FastROM controls preserved every logit, all 340 KV bytes and token 403. One read from $09:D601 instead of $89:D601, one executed the load at $00:80B3 instead of $80:80B3, and one left MEMSEL disabled. The audit rejected each at its first incorrect access. Both clean images reproduced the integer outputs on Mesen-S and Snes9x. Bus counts come from the Rust trace of the repository-built diagnostic. The standalone `rom-check` only reads the supplied file.

Before flashing a local build, run `rom-check build/midnight-live.sfc --midnight-live` or `rom-check build/midnight.sfc --midnight-tape`. The builder checks the same board declarations. The live image uses 512 KiB of ROM and the standalone tape image uses 32 KiB. Both declare SlowROM, North American destination and 32 KiB of battery SRAM. The header check reports the address of a mismatched field. The controller and battery replays above exercise the actual game save.


### Midnight Signal on FastROM

Use `build --target midnight --model-on --fastrom` for a local FastROM board and `rom-check build/midnight-live-fast.sfc --midnight-fast` to verify its declaration. The SlowROM build remains the default. Both use 512 KiB ROM and 32 KiB battery SRAM. Reset enables MEMSEL before jumping to the upper-bank copy of the scene. For the stock linker profile, preflight requires the last direct reset transfer to land at $8000 through $FFFF in banks $80 through $FF, with MEMSEL already enabled. The bounded reset scan stops before the header. It maps the transfer through the declared power-of-two image and rejects a destination in the header or vectors, including a bank alias. A later enable after a returned call cannot qualify that earlier fetch. Assets or code using board-specific lower-half mirrors would need their own mapping evidence. [LoROM memory map](https://snes.nesdev.org/wiki/Memory_map) The model uses the FastROM instruction and weight mappings. A physical FastROM board needs ROM rated for 120 ns access or faster. [SNES memory access timing](https://github.com/RigleGit/snes-specs/blob/main/snesmemory.md)

Mesen-S and Snes9x each ran the FastROM image `57a12a901f0b4d302436b7a47c1d0bb51d0b90620519c0eaf408ea1009a0be9c`. Both produced the same eight token IDs and T1/T2 CRC `F8AC` at frame 5005. With X first pressed at frame 55, the FastROM wait was 4950 frames versus 5948 for SlowROM, a 16.8 percent reduction. All four filing routes, the battery reboots, beam, audio and cancellation checks passed on both cores. Repeat with `midnight-check --model-on --fastrom --core <libretro.so>`.


### Streaming the radio line during play

The receiver publishes each nonempty piece to one BG3 row at VBlank. Text after the `LIVE` label comes from the cartridge tokenizer and is capped at 23 tiles so the row ends at safe column 29. The authored clue and cursor occupy separate rows. A whitespace-only result leaves the tuning hint in place during inference and displays `NO LINE RECEIVED` at completion. The synthetic CI cartridges exercise a line longer than the tile budget and a spaces-only broadcast.

| Stock NTSC board | ROM SHA-256 | First visible piece | First word followed by a space | All eight tokens |
| --- | --- | ---: | ---: | ---: |
| SlowROM | `59fbdb5f8ce563f82352808519fa88fd7619e0e58bcade878c46f01e98deb8e4` | 766 | 2939 | 6009 |
| FastROM | `42b2ceb4272056bdc5a365c6d7ebd3f6abf6fc39c6e67e2d62f88144cbb1a125` | 648 | 2457 | 5011 |

Numbers are emulator frames from reset, with X first pressed at frame 55. For the two intermediate captures the test waits for publication, advances two frames, compares the actual lettering and checks that inference is still running. These are upper bounds on first visibility. The decoded line is ` loud noise.` on both boards (T1/T2, CRC `F8AC`). The partial captures show `LIVE  L` and `LIVE  LOUD N`. A separate replay presses B immediately after the first capture and verifies the skipped caption and cleared text buffer. The full FastROM replay now takes six more frames than the earlier single-update build.

The channel-one DMA version transfers the live row from WRAM at $7E3336 to VRAM during VBlank. The current receiver sends 28 words to VRAM word $0662, row 19, so the label and up to 23 tiles end at safe column 29. The tuning hint sits on row 20 and the receiving legend on row 26 reads PAD PICK, A FILE and B SKIP. The measurements in this section used the earlier 29-word row at $0682. Channel zero remains available for the prefix restore and scene repaint. FastROM `4f1476848b1f083090b434180a76478a687c29bc1dd637ea84c437d8cbcae72a` reproduced the first piece at frame 648, the word boundary at 2457 and all eight tokens at 5011 in the Snes9x replay (T1/T2, CRC `F8AC`). The corresponding SlowROM image `15f3d593040235d239b1402e630508544fc241b236fae79b98089985f091bb89` reached those points at frames 766, 2939 and 6009 (Snes9x, T1/T2, CRC `F8AC`). On each board the optional lighthouse challenge completed at the same final frame as its idle run. The transfer uses pattern 1 to alternate the low and high VRAM ports and increments the VRAM word address after the high byte. [SNESdev DMA registers](https://snes.nesdev.org/wiki/DMA) and [VRAM access](https://snes.nesdev.org/wiki/Reading_and_writing_PPU_memory).

### Japanese Midnight Signal

Add `--language ja` to the Midnight Signal build and replay commands. The title, both clues, both endings, tape dialogue, receiver status and four-entry logbook use original katakana tiles. The live title identifies the English model. Its generated pieces retain the LIVE label. The cartridge stores clue and ending IDs independently of the display language.

| Japanese cartridge | ROM bytes | SHA-256 |
| --- | ---: | --- |
| Tape | 32,768 | `96c364f864e5ea5b7e915b02c70ea964be3fcf78d453897c0e33b049f67d5447` |
| Live SlowROM | 524,288 | `466fce14cac71f373e2b5a700cd07007a0be3345de7ab6d22ee7c9b5ab05d953` |
| Live FastROM | 524,288 | `4acb017e960e143caf5c13b85dd34eb292bff5304c6791f3090d2307ce6d1595` |

Both Mesen-S and Snes9x replayed the routes. The eight-token T1/T2 CRC is `F8AC` for both live images. The SlowROM line finishes at frame 6009 and the FastROM line at 5011. The replay checks kana shapes in the framebuffer, clue and ending in WRAM, and equality of all 32 KiB of battery data for each filing across receiver modes and languages. The physical-console run remains a separate follow-up.

[Japanese watch log at frame 48](screens/cape-orion-ja.png) matches the current tape image in the [capture table](#playable-scene-captures) on Mesen-S. Reproduce with `midnight-check --language ja --core /usr/lib/libretro/mesen-s_libretro.so --capture build/cape-orion-ja.png`.

### Interrupting the logbook writer

The authored cartridge replay now checks 96 interrupted writes per language and emulator. Six filings cover first use, the second slot, reuse of the first slot, reaching four nights, eviction of the oldest night, and the generation counter rolling from 65535 to zero. At each of the 16 byte boundaries, the diagnostic edition stops the 65816 inside the save routine. The test verifies the stop index and compares all 32,768 SRAM bytes with the expected interrupted image. It then reboots the ordinary edition with the observed bytes and reads every logbook row using Select. The new filing becomes visible only after the second byte of the final commit marker.

The diagnostic expands each 16-bit store into low and high byte stores so the core can stop between them. Release cartridges use the original native word stores. This exercises save recovery in emulation. Physical battery retention and electrical behavior during power loss remain unmeasured.

### Playing the lighthouse sweep during inference

Start the live receiver with X. The animated beam passes through four angles and lingers at each end. Press Y at the bottom, top, bottom and top to light the signal lamp. The hint row ends with LAMP, and the mark beside it keeps count with short bars. A cross marks a miss and the next bottom sweep starts a fresh attempt. The player can leave the controller alone, file either ending, or skip reception.

`midnight-check --model-on` checks the bilingual hint and every pixel of the five feedback tiles. Its controller replay misses once, holds Y across multiple fields, then completes the sequence while the model works. A separate run leaves Y untouched. Both replays compare layer residuals, logits, generated IDs and cached keys and values with the integer reference.

| Stock image | SHA-256 | T1/T2 final video frame, idle / playing |
| --- | --- | ---: |
| EN SlowROM, Snes9x | `ba12e51ca521f1c5c8a6c1a62b890d25230d0f819cb879964d2968e13b7ad09c` | 6009 / 6009 |
| EN FastROM, Snes9x | `72a09a4a3a6f059786c54c009b66122993836865dc55b8b81cf687396be8b79e` | 5011 / 5011 |
| JA FastROM, Snes9x | `420b04a963377495356e9e5683923f3a5a32b2ae0079099aa173647f6363c8b5` | 5011 / 5011 |
| JA SlowROM, Mesen-S | `b3ac4f08105009759fb8f5f3804c9a1450f7c87c9f8a83ea2bc1e738ff3a4595` | 6009 / 6009 |

These eight-token replays end at CRC-16 `F8AC`. The comparison resolves whole video frames. A flash costs CPU instructions even when both replays finish on the same frame.

The gull animation changes only the scene graphics. The beam and birds share 97 four-plane tiles in the existing 4 KiB reservation. A replay compares the bird silhouettes in the native framebuffer at two fields during reception. On the updated English FastROM (`9da83aaf1ac88548f890124eb2234b1fb59ee7591dba6e3f1d32d3dd6d1b4c39`), Snes9x again finished both playing and idle T1/T2 at frame 5011 with CRC `F8AC`. Combined-button replays check that A files and B skips when Y is pressed on the same edge.

### Reading a filed broadcast after reboot

The [Midnight receipt procedure](playtest.md#offline-midnight-signal-receipt) compares the newest complete save with the stock integer replay. Model-free emulator jobs feed a known eight-ID fixture to the native save writer and check the resulting battery bytes. Only the local live replay with the pinned files checks generated IDs.


On either live board press X, let the reply finish, then press A to file the night. Select at the title opens Past Nights. Each retained filing with a completed, visible reply has a LIVE line underneath. The cartridge decodes the saved IDs with its resident vocabulary and displays up to the same 23 characters as the receiver. The tape cartridge reads the authored entries. Cancelling, filing while reception is pending, and a completed whitespace-only reply each leave an authored entry without a broadcast.

The original two filing records occupy SRAM offsets 0 through 31. Starting at offset 32, eight 32-byte records use the low three bits of the filing generation as their index. A record holds a commit marker, format version, generation, clue and ending, narration seed (zero for the deterministic greedy receiver), token count, eight ID words and a CRC-16/CCITT-FALSE over bytes 2 through 27. Two bytes are reserved. Format 1 identifies the stock checkpoint and tok512 vocabulary. The reader bounds the count and IDs, checks format, seed, generation and filing identity, and verifies the CRC before indexing the display table. Older saves still show their authored entries.

The writer invalidates a reused destination, stages the new broadcast and publishes its marker before committing the filing. Four generations are visible, and the ring has eight positions, so a staged line cannot replace a visible one. A retry that files the same night without a reply retires the staged line. The regression compares the exact SRAM bytes from a real completed generation, then reboots, reads the line and follows it through four newer filings. Corrupt records with a valid CRC but a bad ID, count, seed, version, clue or generation are also exercised.

The separate interrupted-writer diagnostic supplies the completed token buffer at the normal filing boundary. It stops after each of the 48 byte stores needed to reuse a broadcast record and commit the second filing. Each cut compares the whole 32 KiB battery image to an independent expectation and reboots the ordinary live cartridge. Both visible rows must match the last committed filing. This diagnostic isolates the publication sequence from model latency.

### Terminal cache inspector

After a controller-generated turn finishes, press Y on the transcript. The inspector shows how many positions each of the five layers has committed to its key/value cache. Each cell holds sixteen positions. The three digits beside a row give the exact count. B returns to the transcript and a second B returns to the draft.

Each layer publishes its count at the end of its own computation, after the current position's cache writes. The five counters occupy ten WRAM bytes. The transcript stays in the BG1 map at VRAM word $0000. Opening the inspector for the first time in a turn loads its digits and the second map at $0400 during VBlank. Returning to the transcript or reopening the inspector selects the resident map through BG1SC.

Run `sequence --live-pad --count 6 --mapping fast` with the pinned model and both local cores. The short replay holds Y, checks every pixel of each layer label, meter and numeric count, releases Y, presses B and compares the restored transcript and cache with the completed run. A separate B press must return to the same draft. Public CI drives the same inspector through its synthetic terminal replay.

![Terminal cache inspector showing six positions in each of five layers](previews/terminal-inspector.png)

This Mesen-S capture follows cancellation, replacement of AS with AQ, a completed six-position FastROM turn and one Y press. Both Mesen-S and Snes9x matched the integer reference and the returned draft for ROM `0a9307bc15e6160532ef1d1cb1e9288ae6d6ba6402a197c10754d24299973419`, and both displayed the first piece "u" at field 2208 after Start at 250. To reproduce the image, set `TOKENS4SNES_SHOT_DIR` to a fresh directory and run `sequence --cancel-pad --count 6 --mapping fast`. The replay saves the native 256 by 224 frame after checking the navigation.

### Terminal starter prompts

The terminal opens with an empty draft and FOG selected. L and R cycle through FOG, OWL and KEY in either direction. Browsing preserves the draft. Y copies the displayed seed, B erases a letter, A types the selected key and Start submits. Each starter fills the first three cells of the editable draft and uses the cartridge's 512-piece tokenizer. The Action Desk retains its own editor controls.

![Terminal editor with FOG in the draft and OWL selected](previews/terminal-starters.png)

Run `sequence --starter-pad --mapping fast` with the pinned checkpoint. The controller replay submits each seed, checks its token IDs and compares all five layers, the cache, 512 logits, first decoded piece and completed transcript with the host integer reference. Separate frame checks hold each shoulder, wrap in both directions, browse OWL while retaining FOG, and edit KEY to KEQ with B and A. The image shows frame 40 of that browsing script on Mesen-S. To reproduce it, point `TOKENS4SNES_SHOT_DIR` at a fresh directory before running the command.

On the six-position stock FastROM, Start was supplied on zero-based input frame 65. Both emulator lineages matched T1/T2. FOG first showed "l" on field 2547, OWL showed "ily" on field 2020 and KEY showed "e" on field 2546. The same replay with `--mapping slow` matched T1/T2 on both cores and showed the first pieces on fields 3039, 2405 and 3038, respectively. These fields include one progress mark per prompt position. Both mappings completed the short continuations "lu", "ily and B" and "ear".

### Story Terminal transcript
![Rune and the OWL dialogue with its supplied opening and generated lines](previews/terminal-reply.png)

With the pinned checkpoint and tokenizer, run `sequence --dialogue-pad --mapping fast --count 47 --capture build/desk.png` with both cores. The controller presses R, Y, both shoulders and Start. The editable topic is OWL. The Dialogue opening is `The owl said, "`. The first generated piece is `H`. The stock model writes both sides of the exchange, including the repeated attribution to the owl. This is text completion, with no claim that the model can follow instructions or track two speakers.

On [Rune's Desk](rune.md), Mesen-S and Snes9x matched the integer reference for eight input IDs including BOS, 40 predictions, layer receipts, cache and logits (T1/T2). The final prediction does not occupy a 48th cache slot. Both the first piece and final page are checked against the decoded text. The renderer moves a partial word across a line break even if it spans several model pieces. Short replies use alternate rows. Longer replies use all 16 rows and scroll.


CI checks the captured pixels against the recorded text and context meter and compares the enlarged copy to the original. Repeating inference requires the local checkpoint.

### Eight-cell terminal editor

The default terminal build has eleven positions. Builds with 11 to 256 positions accept eight editable cells. A types a letter, Select inserts one space, B erases the last cell and Start submits. Spaces count toward the limit. L/R browse the three seeds and Y replaces the draft with the selected seed. Builds with 6 to 10 positions and the Action Desk keep the three-letter editor.

![Eight-cell editor showing FOG WALL after cancelling a live turn](previews/terminal-phrase.png)

The live editor uses eight glyph bytes at $0440. Submission writes the length at $1F70 and at most eight ASCII bytes at $1F72-$1F79. The native tokenizer can produce up to ten input IDs, including BOS and its synthetic leading space. Its twenty-byte ID slot at $7E3240-$7E3253 lies above the inspector counters. Keeping the IDs outside low WRAM preserves the raw draft across inference, the short generated-ID history below $1F70 and the embedding vector at $1F80. Eleven positions guarantee at least two classifier predictions even for the longest unmerged prompt. The compact editor keeps its original five-ID slot at $1F76.

Run `sequence --phrase-pad --mapping fast` or select `slow`. The controller copies FOG, types a space and WALL, tries an extra space and an extra letter, submits, cancels during prefill, erases and replaces the final L, then resubmits. Mesen-S and Snes9x matched T1/T2 in both mappings. Both read the ten prompt IDs `1 410 453 441 463 410 448 447 438 438` and generated `310 269`, displayed as "ily and". The second Start was supplied on zero-based input frame 492. The first piece "ily" appeared on field 5846 in FastROM and on field 6918 in SlowROM on both cores. These fields include the writing footer's progress marks, which wait for one VBlank at each prompt position. The inspector showed eleven cached positions per layer and the editor reopened with the complete draft. The editor at field 338, after the cancel, shows STOPPED  DRAFT KEPT under the draft. The next edit at field 348 removes the note.

The earlier eleven-position ROMs, before the decoding control, had digests `5340eef686763762f9b9c506a0e60a816023c0b86ed95e007f9792544000a7eb` (FastROM) and `9f39832fb62649c2354d5744629811cea8e08924a2a0ee53d97a5e958ac02e39` (SlowROM). Set `TOKENS4SNES_SHOT_DIR` to a fresh directory during the FastROM replay to reproduce the Mesen-S field 338 image above.

### Kit cancellation and prompt banks

Run `lifecycle` on the Rust CPU, then with `--core` for Mesen-S and Snes9x. Each runs the shared cases and the same two cancellation races at D=$0600 and D=$1200. A backend requests cancellation before returning either a valid final fragment or an oversized count. Both leave the controller cancelled with zero generated positions and zero pending bytes. Diagnostic ROM hashes are `6a748c11ced602df62a4611bbe446ece3bc3ec1ff1e4b748e2264819836bbf22` at $0600 and `ee0b6af11d30e818d8aac05d9aaac4c5f07d89d9ddbcc015c1fa0b626cfdee04` at $1200.

On both cores, `notice-check` verified the ordinary cartridge `cecbaa730f00da08d15baeab0be9e085ff4c6c743ec0a40ab81a5d5f49a0fe50` through filing and folding the last posting, with a peak HUD transfer of 80 bytes. A diagnostic build placed a valid source byte at $7F1780 and an invalid byte at $001780. The frame 48 posting had to match the ordinary cartridge pixel for pixel. The standalone maker verifier also replayed the scaffold from revision `8741e99`. [Integration guide](kit-guide.md)

### Live model through the game kit

The pinned English FastROM `0d22e34737accbd321eacb5d2e15b6b409593971f39dd0622cb1c49ea13781fd` produced eight two-byte IDs through the shared controller. Snes9x matched all five layers, final logits and KV against the Rust reference, with T1/T2 CRC `F8AC`. The first visible lettering was frame 648 and completion was frame 5011, whether the replay watched the shore or completed the flash challenge. The Japanese FastROM `816edac728fdf67e5f996dc662ad4bfcf6ad3b65c3a990785e25fa0c9076efa3` matched on the same route. English SlowROM `79cc1f18432d8646207126735a2efdaf6ef253b98deb878bd97a3f528b353aee` reached those milestones at frames 766 and 6009 with the same tokens and CRC.

Run `midnight-check --model-on --fastrom --core <libretro.so>` with the pinned files. The replay reads the live ABI state at completion and checks the admitted prompt length, output limit, epoch, generated count and empty fragment. Pressing B after a partial line must leave the ABI cancelled, clear the queued fragment and erase the text from the screen and WRAM. CI repeats the interface checks with a smaller synthetic job, including output that has no visible ink.

### How much the pulse receiver varies

Take the night watch, investigate the service pulses and press X when the lighthouse sweeps. The cartridge generates eight tokens from the same prompt as the voice-stamp route, `Lily heard a`. The timing of X chooses the sampling seed. The game chooses the clue and the player decides what to file.

Run `radio-study` with the pinned checkpoint and tokenizer for the full host integer survey. The current host survey across all 128 timing phases produced 10 token sequences and 10 distinct displayed lines after folding case and trimming trailing spaces. The three most frequent were `LOUD NOISE.` (55), `VOICE. SHE LI` (31) and `VOICE. HE LI` (18). Some replies end mid-sentence with this eight-token budget. These counts describe all possible tuning phases for this scene and prompt. They do not measure story quality or the distribution of player timing.

The ordinary `midnight-check --model-on` replay uses controller input to select the pulse route. It compares the sampled IDs, every traced layer, complete KV, final logits, LFSR state and the rendered line with the independent reference. It files each visible line, reboots and checks the displayed text and unchanged SRAM. A format-2 record carries the initial nonzero seed. Existing format-1 greedy broadcasts retain their zero seed. [Sampler arithmetic](math.md#two-token-sampling-on-the-live-receiver)

The current English FastROM `b0290d509fbddb7cdf041416ddcfa54060b84659d4739f69907973e42f333d35` passed `midnight-check --model-on --fastrom` on Snes9x and Mesen-S. Both cores matched the integer reference at T1/T2, filed the expected token IDs and reopened the saved broadcasts without changing SRAM. The greedy route produced `278 277 418 297 414 293 411 426` (CRC F8AC). For the sampled route the two cores agreed on these results.

| Tuning frame | Initial seed | T1/T2 CRC | Displayed line |
| --- | --- | --- | --- |
| 55 | 9ED3 | F175 | VOICE. SHE LI |
| 78 | E5A8 | F8AC | LOUD NOISE. |
| 107 | CA87 | F175 | VOICE. SHE LI |
| 114 | C18C | F8AC | LOUD NOISE. |
| 4662 (retune) | 81CC | 8EE9 | LOUD SOUND. HE |

The frame 55 receipt contains `410 435 414 417 331 426 338 397`. The local pinned-model test uses this sequence as a control independent of the host replay. These are emulator results. No physical capture is recorded.

The following historical controller results apply to the listed earlier images. The English FastROM for the controller comparison is `2caa0db92ffb01e9137de85c3c8f556ab95b6a452e0599302ee78052669e793c`. On Mesen-S and Snes9x, tuning at frames 55, 78, 107 and 114 produced `VOICE. SHE`, `LOUD NOISE.`, `REAL BIRD.` and `LOUD NOISE.` with T1/T2 CRCs 6B91, F8AC, 5AED and F8AC. Frame 107 was chosen from the phase survey to exercise a rare line. The English SlowROM `bf7cc2c0eda61c3f0b67e0284d19807852acc901ae90d1e80a0c2c5a862b5034` and Japanese FastROM `61bd596882a57a41d8fcc7d97def0672a69afa37c1705d164c8490ced1b2b9ad` reproduced these four draws in Snes9x.

A separate Snes9x replay stayed on the same pulse clue after `VOICE. SHE` and pressed X again at frame 5101. The second job used epoch 2 and seed C984 and displayed `LOUD NOISE.` (T1/T2 CRC F8AC). After A filed the second job a cold boot read its seed and token IDs. Both jobs used the same cartridge and the same starting prompt.

### Prompt and caption budget comparison

The host integer study holds the checkpoint, temperature, top two candidates, 23-tile row and 128 phases constant. Run `radio-study --prompt "Lily heard a" --tokens 8`, substituting each row below. The final-period column counts phases whose displayed text ends with a period after trailing spaces are removed. Clipping counts phases whose decoded text exceeds the row. Neither measure evaluates meaning.

| Prompt | Output tokens | Distinct visible lines | Final period, out of 128 | Clipped, out of 128 |
| --- | ---: | ---: | ---: | ---: |
| Lily heard a | 8 | 10 | 57 | 0 |
| Lily heard a | 12 | 23 | 0 | 22 |
| Lily heard a | 16 | 33 | 3 | 128 |
| Lily heard the | 8 | 53 | 10 | 0 |
| The bell rang | 8 | 38 | 13 | 0 |

The most frequent continuations of the two alternative prompts were `CORNER. SHE WAS VERY` and `ERS WERE TWINS`. They illustrate why counting distinct replies alone is a poor selection rule for the lighthouse scene. The playable cartridge retains the eight-token budget and its original prompt. The longer budgets and other prompts are host experiments.

### Returning the day watch's call

On a later night, press X at the clue selection screen to answer the day watch. Which call arrives depends on the clue and ending of the newest valid filing. A corrected voice stamp moves the date on the chart. Keeping the same voice raw gives Mira a chance to identify the watchkeeper. The pulse endings return different reports about the cleared channel and the breath on the tape. B leaves the call, and either investigation remains available.

The English and Japanese Snes9x controller replays filed all four clue and ending combinations, cold-booted the same battery, checked the two rendered lines and backed out. They compared all 32768 battery bytes before and after the call. The standalone tape, the live build and its switchable archive route use the same journal fields as earlier cartridges. A separate replay corrupted the newest slot and got the preceding call, then corrupted both and found no call. Run `midnight-check --model-on --fastrom --core <libretro.so>` or add `--language ja`. English FastROM SHA-256 is `8db3dbf7aff0139e26533aec1e78cf01fe636c2782f272431a2cef75cc547d02`. Japanese FastROM is `b7acef2e28c88ddb70f14d7df8e744c051a2704520c96be92cac814517775494`. On these images the reply occupies rows 19 and 20 below the relay line on row 17, with blank rows on both sides, and every line ends by safe column 29.

### Cold continuation from cartridge SRAM

Run `saved-replay-check --core <libretro.so>` with the pinned stock checkpoint and tokenizer. This opt-in 512 KiB FastROM diagnostic gives a 2 KiB battery-backed board the fixed prompt `A` (IDs 1, 410, 447). All five layers run on the 65816. The native top-two sampler uses temperature 1 and starts at $ACE1. After processing position 3, the cartridge writes one 48-byte checkpoint and the harness powers off the core at the next captured field. Only the 2 KiB SRAM image crosses into the new core instance.

| SRAM byte offsets (inclusive) | Contents |
| --- | --- |
| 0..1 | Commit word, cleared before writing and installed last |
| 2..33 | SHA-256 binding the model and tokenizer hashes, replay ABI, sampler configuration, prompt, split and run lengths |
| 34..43 | Little-endian IDs 1, 410, 447, 343 (already processed) and 269 (pending) |
| 44..45 | Sampler state $7138 after choosing the pending ID |
| 46..47 | CRC-16/CCITT of bytes 2 through 45, initial value $FFFF |

On a valid save, Start teacher-forces the saved history from position 0 and resumes random draws at position 4. B starts fresh and preserves the filing. The fresh and restored runs both produce 410 and 447 at positions 4 and 5, with sampler states $389C and $1C4E. At completion the harness compares all six input IDs, all 2,040 used KV bytes (five layers, 68 bytes each per position), all 512 final Q9 logits, and subsequent token IDs and draw states with the Rust integer reference. The untouched 2,000 battery bytes retain their erased value. T1/T2 integer parity applies to those six positions.

A separate positive control changes a generated history ID and the saved state, recomputes the CRC and checks the resulting divergent KV and continuation against a new host forward pass. Negative controls cover a partially written uncommitted record, a damaged CRC-covered ID, and correctly checksummed records containing a wrong prompt, an out-of-vocabulary ID or a zero sampler state. Three separate ROM identity controls alter the model, tokenizer or ABI identifier. Each rejected record starts from BOS.

| Emulator fields from boot | Snes9x | Mesen-S |
| --- | ---: | ---: |
| First power-off checkpoint | 2,063 | 2,063 |
| Uninterrupted cold generation through position 5 | 3,211 | 3,211 |
| Second boot, Start then replay and continue | 3,216 | 3,216 |
| Second boot, B then fresh generation | 3,217 | 3,217 |

The controller pulses begin at field 6. These are end-to-end diagnostic fields, including the controller wait. Both cores ran ROM SHA-256 `1a577aa0c26a7dbbc00be2af1d885257a28e8fb0703ad19a7bdff9879b17f088`. This fixture covers one fixed prompt and one checkpoint. General terminal saves, replacement of an existing filing with torn-write recovery, and a same-prompt three-way timing comparison including a live WRAM hit remain open.

### The Last Waltz

Run `ferry-check --night-crossing --core <libretro.so>`. The model-free 32 KiB LoROM (SHA-256 `26e261b4d6d1ecd8c02620b1c02dc5c9b2de3aa92ee8ca0b785a41c852695a88`) shares its stage, input and music with both mail runs. The replay checks the two solo crossings, both leaders of the ensemble, a miss, retry, B during the call, a simultaneous A and X press, distinct harbor scenes, sound and three stamps after reset. It removes each of the six stamp bytes in turn. The other two stamps must remain legible.

Add `--capture pier.png --finale dance.png --wav crossing.wav` for the [pier](screens/last-waltz.png), [ensemble ending](screens/last-waltz-dance.png) and [stereo performance](audio/last-waltz.wav). The short mail run earns its receipt in play. The long check constructs the receipt from a filed card. Both open the story from that receipt, take Nell, compare the battery and cold-boot the original receipt.

**Moon Post.** Add `--moon-capture post.png --moon-wav dance.wav` to the night crossing check. The [finale](screens/moon-post.png) follows a cold replay of a signed parcel. The [recording](audio/moon-post.wav) comes from a separate uninterrupted route with the last B held into the dance. The replay checks for a pose change, checks the score in both channels and checks that it ends. It also covers three wrong recipients, a missed knock, cancellation during playback, every displayed pitch, the two-dot partial answer, three cold signatures and a torn byte at each of the six new stamp positions. The two stock editions open Moon Post from East Pier, deliver the whistle and check the original receipt after powering up again.

### Ferry Post

Build with `ferry-post` and open `build/ferry-post.sfc`. This separate stock-model game uses a 512 KiB FastROM board with 2 KiB of battery SRAM. A takes the mail bag for West Pier. The harbor sends a correction while the ferry receives a radio phrase. Press A to file the East Pier order. When the screen says **SAFE TO POWER OFF**, the cartridge has committed the corrected destination, processed and pending token IDs, and sampler state.

Start sails on. After a power cycle, Start reopens the route and rebuilds the six-position radio context from the saved IDs. B leaves the card on file. B while receiving returns to the desk and drops the unfinished transmission. At the dock, X attempts the old West Pier and leaves the bag aboard. B returns from that refusal. A delivers at East Pier, and the receipt screen adds VOYAGE COMPLETE and SAFE TO POWER OFF. Start opens The Last Waltz. Later boots redisplay the one filed receipt.

While the model runs at sea, zero to three dots after RECEIVING HARBOR RADIO advance one step every 16 fields. Only the sea pages enable NMI. The bank-zero handler acknowledges it, counts fields in WRAM and writes three tilemap cells with long addressing. It uses no direct page, data bank, kernel register or PPU multiply latch. Every other page turns NMI off before it draws.

![Ferry Post at the dock, with East and West pier controls and radio copy](previews/ferry-post.png)

The Snes9x capture is field 3,275 after power-on. The controller pressed Start at field 12. The four radio pieces, 343, 269, 410 and 447, display as **MY AND A** under RADIO COPY. The dock wraps the copy at word breaks over rows 20, 22, 24 and 26. The last two were generated after restoring sampler state $7138. The game reads its destination from the validated route card. The model supplies the radio text and has no delivery authority.

Run `ferry-check --core <libretro.so>` with the pinned checkpoint and tokenizer. Add `--capture <new.png>` to capture the dock. Both emulators used ROM SHA-256 `8eaffb03c4b509f552d43dc43a6f395351c067b2679b93a21d90d2850398ce9d`. The check also reads the sea dots at fields 1,200 and 1,216 of the restored trip and requires one step between them, and reads all five rows of the receipt screen before and after a reset.

| T1/T2 six-position check | Native result |
| --- | --- |
| Fresh trip and trip resumed from SRAM | All 2,040 used KV bytes, four generated IDs and the final sampler match the integer reference. Both dock framebuffers match pixel for pixel. |
| Dock ready from power-on | Snes9x and Mesen-S reach the dock at field 3,423 uninterrupted and field 3,262 on the second boot. The uninterrupted script waits until field 2,260 to sail. The restored script presses Start at field 12. These absolute fields include the scripted waits. |
| Cancel during a restored forward | A B press during fields 640 through 659 returns to the resume desk by field 700 with the battery unchanged. |
| Stale destination | X at the dock displays the closed-pier refusal. The corrected destination and the saved record remain intact. A structurally paired West Pier state in the battery fails validation even with a previous delivery receipt present. |
| Delivery ownership | After B returns to the dock, A files the East delivery. Another A and a reboot with A held leave all battery bytes unchanged. The next boot shows the receipt without starting another model turn. |
| Power cut and corrupt battery | A power cut after each of the 56 byte stores of the route card commit boots a fresh route. A cut during the four receipt bytes boots the sealed card. Each of the first 64 SRAM bytes inverted alone, and three random 2 KiB batteries, boot a fresh route, the sealed card or the receipt, never a damaged resume. |

The game extends the [48-byte ID and sampler checkpoint](#cold-continuation-from-cartridge-sram) with a two-byte versioned route state, its two-byte complement and a four-byte delivery receipt tied to the checkpoint CRC. The route record occupies 56 bytes and stores zero KV bytes in SRAM. [Pier souvenirs](save-format.md#east-pier-souvenirs) use bytes 64 through 75. The default six-position radio turn covers one correction and delivery. The [long radio route](#sixteen-tokens-after-power-off) checks sixteen post-reset draws, and the [stock attention ring](#stock-four-sink-attention-ring) exercises a separate overflowing three-turn script. This route uses its state card in game code. It does not test whether the model remembers the pier.

### Sixteen tokens after power-off

Build `ferry-post --long-reply` and open `build/ferry-long.sfc`. File the corrected East Pier order as in the short game. After a power cycle, select Start on the sealed route card. The first new radio draw opens a choice. A sends the sampled piece. X sends the other piece from the same top-two classifier result. One LFSR draw is consumed on either choice. The new token becomes the input for the remaining fifteen draws. B can interrupt reception between pieces. The pier and delivery receipt remain game-owned.

![Snes9x on the first controllable radio reply, offering a space or the quoted piece B](previews/ferry-radio.png)

Run `ferry-check --long-reply --core <libretro.so>` (ROM SHA-256 `053979b0e635d4e1948570b55cbc306ae7dce247e5d22bad0cf5a2dc5ffef075`). The capture is the actual reply menu five fields after it first became controllable. It shows sampled ID 410 as SPACE and alternative ID 368 as " B" in quotes, each on its own row under its action. The screenshot can be reproduced with `--capture <new.png>`.

| Choice at the first post-reset draw | Subsequent native token IDs, including the choice |
| --- | --- |
| A, keep the sample | 410, 447, 343, 382, 276, 259, 424, 271, 419, 426, 342, 397, 355, 267, 337, 335 |
| X, send the other piece | 368, 302, 261, 276, 337, 299, 322, 265, 282, 295, 433, 426, 342, 391, 267, 337 |

The filing contains processed IDs 1, 410, 447 and 343, pending ID 269 and sampler state $7138. Four replayed positions and sixteen new draws produce 20 positions, all 6,800 canonical KV bytes, and 512 final Q9 logits. The harness checks each against the Rust integer reference, including all sixteen intermediate LFSR states. The uninterrupted A route and cold A route match. The cold X route changes the subsequent IDs and KV, matches its own reference, and preserves the filed battery bytes.

On Snes9x after the atomic-commit cancellation change, Start is pressed at field 12 of the second boot, the first controllable reply appears at field 2,681, A reaches the dock at field 12,608, X at 12,626, and the uninterrupted A control at 12,765 (before that change, both Snes9x and Mesen-S matched the same IDs, KV and logits at fields 2,658, 12,527, 12,544 and 12,707). Five fields after each restored route docks, the check reads the whole radio copy. A shows MY AND AMY WERE TWINS THEY / LIKED TO PLAY WITH on two rows. X shows MY AND BEN ARE PLAYING IN / THE PARK THEY WANT TO PLAY. Punctuation pieces print as spaces.

The long game has its own replay identity. Both editions reserve the same route and souvenir offsets, with separate save files.

Both Ferry Post images run SEI, CLC, XCE and CLD before restoring bank zero with PHK and PLB, and restate bank zero after the save check, so `rom-check` proves their FastROM enable. The earlier images, `eab01645...` and `42d398c5...`, put PHK and PLB before CLD and failed that preflight. Their token IDs, fields and screenshots were unchanged by the fix on both cores.

### Stock four-sink attention ring

Run `context-ring-check --core <libretro.so>` with the pinned stock inputs. The Rust builder tokenizes the three authored messages with the stock tokenizer. The cartridge processes the following route on the 65816, consuming each of the first two generated replies as the next input before the next message.

| Turn | Last original position | Native next ID |
| --- | ---: | ---: |
| Take the mail bag to West Pier | 28 | 346 |
| West Pier is closed. Carry the bag to East Pier | 73 | 346 |
| Which pier takes the bag? | 107 | 436 |

The first two replies occupy positions 29 and 74 in the 108-position stream. The four sinks survive. At the end, positions 44 through 107 fill the 64 recent slots. Original positions 4 through 43 have been physically overwritten in each layer. The verifier compares all 108 native decisions, 23,120 resident KV bytes and all 512 final Q9 logits with the Rust W64+4 forward pass. Full attention over the same input IDs differs in all 512 final logits. These checks establish integer parity for the window policy. The test does not score the semantic correctness of the proposed pier.

Snes9x and Mesen-S each completed the three-turn T1/T2 run in 97,406 emulator fields. The cartridge uses ROM SHA-256 `7e829fb3d518adaa98966ab80af97a8f8a9f2597489dad1709d53485aff8945e`. The check starts from normal core power-on WRAM. The source-only `first_overflow_replaces_slot_four_and_preserves_the_sinks` test seeds 68 synthetic positions, executes the first overwriting position on the Rust 65816 core, and compares all retained bytes and final logits. [Ring layout and bounds](math.md#stock-four-sink-attention-ring)

Together, the long Ferry and ring cartridges cover #26's sixteen-token save criterion on stock and the stock half of the three-turn window-overflow criterion. The two-model sweep at windows 64, 112, 144, 206 and 256, with and without sinks, and the larger model's three-turn native overflow remain outside these receipts. The sixteen-draw game and the 108-position study use separate cartridges.

### Playable terminal decoding settings

Build the standard terminal with `build --target terminal`. In the editor, X cycles **GREEDY**, **TOP TWO TEMP HALF**, **TOP TWO TEMP ONE** and **TOP TWO TEMP TWO**. The next X returns to greedy. L/R browse starter cards, Y copies a starter, Select inserts a space, and Start submits the current draft. The first boot selects greedy. Each sampled submission starts from $ACE1 so the same draft and setting can be repeated. B during generation returns to the editor with both intact.

![Terminal editor showing FOG and top-two sampling at temperature two](previews/terminal-decoding.png)

The Snes9x FastROM image is field 59 of the editor replay, after Y copies FOG and three separate presses of X. Run `terminal-decode-check --core <libretro.so> --fastrom` to reproduce the four selections and complete turns. Omit `--fastrom` for SlowROM or add `--capture <new.png>` for the editor image. Snes9x and Mesen-S matched these seven generated IDs for FOG, whose four prompt pieces follow BOS.

| Player setting | Native continuation IDs | Decoded continuation |
| --- | --- | --- |
| Greedy | 421, 425, 411, 286, 261, 376, 268 | `lue was a little b` |
| Top two, temperature 0.5 | 420, 412, 264, 423, 412, 286, 261 | `randma was a` |
| Top two, temperature 1 | 420, 412, 264, 423, 412, 269, 410 | `randma and ` (trailing space) |
| Top two, temperature 2 | 420, 412, 264, 423, 412, 269, 311 | `randma and her` |

T1/T2 covers all eleven input positions, 3,740 KV bytes across the five layers, all 512 final Q9 logits, the generated IDs, final sampler and rendered transcript. Seven draws leave the LFSR at $ED89. Greedy consumes zero draws. With temperature two selected, B pressed during generation at field 2,567 on Snes9x FastROM restored the draft and selection at field 2,572. On SlowROM the corresponding fields were 3,059 and 3,064. The restored editor matches the editor before the first submission pixel for pixel except row 4, which reads STOPPED  DRAFT KEPT. Both cores then resubmitted the same FOG draft, reproduced all seven IDs and matched the entire displayed answer.

The default eleven-position ROMs are 524,288 bytes: FastROM `760006705edeef931be01491d23fb10455f6c88b210dbe384c470e253703a505` and SlowROM `61676c3a935b210910076671e158805a1aa62b1ddb97520a667cc44a28f30f39`. The earlier FastROM build with `--count 256` passed stock preflight at 524,288 bytes, SHA-256 `1aa3e6c400d37aa49413a128be56c081dac6f543ff583e8e7dac535b2fc97155`. Its 256-position limit remains a separate run from the eleven-position interactive proof. Wave 18B (`#1`, `terminal512-check`, PR `#240`) separately verifies the 64 KiB SRAM 512-position KV lane on 4 MiB HiROM; arbitrary top-k and an independent player-controlled repetition multiplier remain open.

### Terminal and desk legibility

The short terminal and Action Desk share an editor font and keyboard. At 32 positions and up the terminal uses five by seven capitals for the keys. Most letters stay three by five pixels. M and W are five pixels wide and N is four, so START RUN, Y USE and the keyboard no longer show W, M and N as H, or U as V. A gold arrow in the cell left of the selected key marks the cursor as well as its gold color. `all` checks the font, the mark and its cell in the scripted pad screen, and the pad, cursor and Station Shift screenshots above use them.

On the short editions, Start replaces the terminal's starter, space and decoding hints with B STOPS AND KEEPS THE DRAFT for the whole wait. Before the first piece, the last layer calls a fixed bank-14 entry after each prompt position. That foreground routine waits for the next VBlank, with NMI still enabled, and writes one tile on row 17. The kernels and the NMI handler are unchanged. The Action Desk calls a matching entry after each prompt position and each scored phrase position. Its mark sweeps 28 cells and then erases them, so a four-minute close call keeps changing. Each mark costs at most one field, which is included in the fields reported in this guide. Commas, periods and apostrophes in generated text have their own tiles, 55 to 57, uploaded with the editor in forced blank. FULL appears at the compiled position count. A B during inference returns to the draft with STOPPED  DRAFT KEPT on row 4. Reset clears the cancel flag first, so a cold boot shows no note.

The desk editor shows STATION ACTION DESK and ORDER  TWO OR THREE LETTERS. Start on a shorter draft shows ORDER NEEDS TWO LETTERS and stays in the editor. The proposal names its route CLEAR CHOICE for an accepted first token or CLOSE CALL for full phrase scoring. Replies read REPLY  ON. X replaces both hints with SCORING     B  EDIT until the next proposal. The synthetic CI desk checks the title, goal, refusal, labels and the follow-up wait at field 3090. `action-desk-check` checks the labels and the wait 30 fields after each X on the stock model.

On the stock model, `action-desk-check` saw AS offer SEE at field 2061 on both cores and AQ offer HOLD at field 14894 on both cores. Both cores matched every desk screen and token score. The ROM was `908767fe6974507480bd4074bf7d6d6ad26677ae764a90b81e454c7ec232a1aa`.

### Scene Composer on the cartridge

Build with `build --target scene-composer`. The 256 KiB LoROM cartridge composes one of eight captions with no language model. A keyword planner turns the caption into a kit, subjects, relations and a time of day. The 65816 then blocks out zones, fills BG2 (far) and BG1 (near) with a seeded metatile solver that undoes at most two neighbors per contradiction, places the subjects, scatters details and runs a critic for up to ten revisions. Every step stops on a work count, never on a frame count. The kits, palettes and the HDMA sky are ROM tables written by Rust. [Tables and bounds](math.md#scene-composer-tables-and-bounds)

The screen plays the build as a painting show hosted by Wren, an original painter character. The solver runs out of sight. Wren talks the plan over a pencil sketch while the solver fills both layers, then reveals the result big to small: a sky wash through a WRAM copy of the HDMA sky, the far layer and the near layer in band-wide strokes, the subjects carried in one at a time, the details as the brush passes, the critic's findings and verdicts, and a signature in the lower right corner. The painter walks at a capped speed and never jumps. The solver and the show run as two cooperative threads with separate stacks and direct pages. The solver yields at fixed points in its loops whenever a new field has started, and the show takes one presentation step per field, so the painter keeps walking and painting while the solver works. The solver hands its results over as numbered WRAM snapshots, and the show reveals each one as strokes, including a critic revision that lands mid-show. Narration types into two panel rows from ROM tables keyed by the plan's time of day, kit, subjects and critic findings, and the TIME and SCORE row never holds narration. While the critic works, Wren says up to two short lines about the change. The narration code counts any row that would run past 28 characters or past the second row, `composer-check` fails if that count is not zero, and a unit test checks every line table against the font and the row width. The timer and the painter sprite are driven only by the NMI handler, which uploads the text, the plan notes, both map shadows and OAM from WRAM, BG1 on even fields and BG2 with the notes on odd fields. It never touches the PPU multiplier, and `sfc::preflight` checks it. The timer adds 10905/65536 of a tenth per field, so it counts emulator fields, not wall time.

Run `composer-check --core <libretro.so>`. For each caption the check presses Down and A on the menu, waits for the done flag and compares the cartridge with the integer reference in `composer_ref.rs`. It compares the sixteen-byte log of every step, including its state hash, the final 3776-byte state, the BG1, BG2 and BG3 maps and CGRAM read back from the PPU, and OAM. The reference BG3 map includes the signature, and the reference CGRAM includes the pencil colours. The presentation writes nothing the step log or the state hash reads, so every step record is the same as before the show was added. The report prints the panel's step count: every log record except the closing FINAL summary record, which it also lists. Add `--frames <dir>` for the final frames and `--sequence <dir>` for a frame every half second of one build.

Both cores matched the reference byte for byte on all eight captions with ROM SHA-256 `005debbcfe39ca12c23a80ed6312fa30ff1fa4ef7d9f67ccda28d6a45234878a`, and neither core counted a narration overflow. The solver and the show run as two threads, so the field count depends on when each frame boundary falls inside the solver's work, and the two cores differ by up to 180 fields. The step records, the final state and the PPU state do not depend on that timing and match on both cores. The steps column is the panel's DONE IN count. The last column is the same build with no show, ROM `f6914ea8`, whose step records are identical.

| Caption | Score | Steps | Snes9x fields (s) | Mesen-S fields (s) | Solve alone, fields (s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| A LIGHTHOUSE AT DUSK | 85 | 12 | 2,779 (46.24) | 2,716 (45.19) | 1,999 (33.26) |
| A FERRY BY THE PIER AT NIGHT | 93 | 11 | 2,463 (40.98) | 2,450 (40.77) | 1,856 (30.88) |
| A TURTLE ON A LOG IN THE MORNING | 77 | 10 | 2,498 (41.56) | 2,340 (38.94) | 949 (15.79) |
| TWO BOATS AND A PINE ON THE COAST | 84 | 13 | 3,116 (51.85) | 2,936 (48.85) | 1,961 (32.63) |
| A KETTLE AND LAMP ON A TABLE | 86 | 10 | 2,154 (35.84) | 2,048 (34.08) | 700 (11.65) |
| A BELL IN A MUSEUM CASE | 81 | 9 | 1,707 (28.40) | 1,609 (26.77) | 608 (10.12) |
| A SAILBOAT UNDER THE MOON | 89 | 11 | 2,428 (40.40) | 2,428 (40.40) | 1,866 (31.05) |
| A FOX BY THE POND AT DUSK | 77 | 10 | 2,388 (39.73) | 2,233 (37.16) | 947 (15.76) |

Three of the four coast captions finish at or under about 45 seconds on Mesen-S, and A FERRY BY THE PIER AT NIGHT and A SAILBOAT UNDER THE MOON finish in about 41 seconds on both cores. A LIGHTHOUSE AT DUSK takes 45.2 to 46.2 seconds, and TWO BOATS AND A PINE ON THE COAST takes 48.9 to 51.9 seconds. Their hidden solve alone takes about 33 seconds. With the show sharing every frame, the rest is the work slowed by the show's per-field share plus the closing pages after the solver ends. Getting TWO BOATS under 45 seconds would take about 6 seconds less solver work, for example fewer critic passes on coast scenes or a cheaper horizon re-solve, which would change the step records and the reference.

### Colour math experiment on the finished scene (#263)

Run `color-math-check --core <libretro.so>`, with `--all` for all eight captions and `--frames <dir>` to save the frames. It assembles the stock Scene Composer and four variants. Three differ only in PPU registers written once in the vertical blank that turns the scene layers on. Glow adds the fixed colour `(5, 3, 0)` to the far layer and the backdrop. Far-glow adds it to the far layer alone. Mist puts the far layer on the subscreen and averages the near layer with it, adding the fixed colour `(2, 3, 4)` where the far layer is empty. The banded glow is the glow with a colour window that switches the math off inside it. HDMA channel 6 moves window 1 by scanline from a 13-byte table: empty over the scene, a 31 by 9 pixel box around the signature, then the full width from the first panel row down. The default build assembles none of this, and its ROM SHA-256 is unchanged.

For each caption the check requires the stock frame to equal the Rust reference render on all 57,344 pixels at five bits per channel, and each variant frame to equal the S-PPU colour math rule applied to that render. Text and sprite pixels are therefore unchanged in every variant. The step log, the composer state, the map and OAM shadows, the PPU read-back (maps, CGRAM, OAM) and the field count must match the stock build. The banded glow is held to the same steps, state and shadows, but not to the same field count: its second HDMA channel takes processor time on every scanline while the scene is composed, and the panel prints the elapsed time.

Results on all eight captions (parity tier: emulator frame, not hardware):

| Variant | Register writes | Pixels changed, 8 frames | Worst text edge contrast | Captions with a worse text edge than stock |
| --- | ---: | ---: | ---: | ---: |
| Stock | 0 | 0 | 1.79 | |
| Glow | 5 | 390,780 (Snes9x), 390,788 (Mesen-S) | 1.62 | 6 of 8 |
| Far-glow | 5 | 148,927 | 1.62 | 6 of 8 |
| Mist | 6 | 47,094 | 2.16 | 1 of 8 |
| Banded glow | 11, and one HDMA channel | 256,134 | 1.79 | 0 of 8 |

Mesen-S matched the model on every pixel of every frame. Snes9x 1.63 matched except for 475 near-layer pixels of the mist frames whose green channel is one step off. That is consistent with a renderer that keeps six bits of green and halves there, but the cause was not traced. The check allows only that deviation, only in the halving variant, and fails on any other difference. The glow pixel counts differ between cores because the panel prints the elapsed time, which differs by core.

The text edge figure is the lowest WCAG contrast ratio between a text pixel and a non-text pixel beside it. Both glows lower it on six captions because the caption panel is drawn in the backdrop colour and the signature sits over the far layer, so the added colour lightens what the text stands on. Mist leaves the panel alone but lets the far layer show through solid foreground shapes. The stock frame's own worst edge, 1.79 on TWO BOATS AND A PINE ON THE COAST, is the signature over bright water.

The banded glow keeps every text edge at its stock contrast on all eight captions and both cores, and both cores match the model on every pixel. Its eight runs took 55 more fields than the stock build's 19,533 on Snes9x and 53 more than 18,760 on Mesen-S, with the same steps (parity tier: emulator frame count, both cores passed, not a hardware time). It leaves the 131 non-text pixels of the signature box without the glow.

The separate [interactive comparison](games.md#scene-composer) starts in the original colours. After composition, painting and PPU readback finish, a fresh A press changes the colour registers in vertical blank. Ink subtracts (1, 2, 2) from both painted layers outside the signature and panel. The build rejects any affected component that would reach zero. The coastal sheen adds (4, 3, 2) on BG2 inside six narrow reflections. A 40-byte window table selects rows 114 through 146 with gaps. The build checks each exposed background pixel against the water palette. Switching either effect on uses 11 store instructions (12 register bytes) and HDMA channel 6. Returning to the original takes four stores and leaves only the sky channel active.

The default replay includes coast, pond and interior scenes. In the kettle scene the ink reaches the top row. A first replay on Mesen-S misread black padding there because it searched for the original row colour after the change. The checker now locates the picture on the original frame and holds that offset fixed. A padded-frame regression also rejects a later frame that loses part of the picture. The replay holds A across multiple reads, returns to the original and activates the effect again before pressing B to exercise menu cleanup.

No variant is the default. A blind preference test and a comparison during active inference remain open.

### Commit-frame cancellation and controller regressions

Run `controls-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, with synthetic weights and no checkpoint required). Every live token-commit routine now pauses VBlank NMI before checking the latched cancel flag and keeps NMI paused across the WRAM token/CRC commit and VRAM display update so a B press can never split transcript text, KV cache count, sequence IDs or battery SRAM.

1. **Exact commit-frame cancellation brackets (#101).** Using `retro_serialize` snapshots before each commit, the suite injects a two-field B press at `commit - 2`, `commit - 1`, `commit`, `commit + 1` and `commit + 2` across all five live cartridge families. Both Snes9x and Mesen-S hit identical synthetic commit fields: Terminal first token (field 1,977) and final token (3,040), Super Midnight Signal live relay (2,199), Station Action Desk proposal (1,980), Super Notice Board live rumor (1,568), and Ferry Post leg 1 (2,016) and leg 2 (3,083). Every branch must land in one of two atomic states: a clean cancel with zero new token/SRAM bytes committed and the editor/desk restored, or a clean commit with matching sequence IDs, KV count, visible transcript/caption and SRAM, while a held B across commit does not immediately discard the freshly displayed result and a subsequent fresh B edge dismisses it cleanly.
2. **Held-button and chord regressions (#102).** Across both cores (and `--power-on random:1`), held A and Start from boot are ignored on the Terminal editor (`$0010` cleared at reset), held X across Midnight Signal completion does not re-trigger tuning, held A across Action Desk proposal arrival does not auto-confirm, held Right across Notice Board rumor completion does not advance focus, and held B across Scene Composer readback keeps the final panel until a fresh B edge returns to the menu. Destructive and tool chords accept both key orders and simultaneous presses: `Y + Start` (tool route) and `L + R` (draft clear) in T4S Chat's free writer, and `L + R` in Rune's Desk, while solo `Y` and `Start` release cleanly without firing the chord.

### Cold-boot first-visible-picture fields and 416 KiB model CRC

Run `boot-check --core <libretro.so>` (or add `--all-editions` to time all 42 playtest editions). The diagnostic `src/bench_boot_crc.s` verifies all 13 stock model banks (banks 1 through 13, 425,984 bytes = 416 KiB) with CRC-16/CCITT-FALSE using five build modes. Both Snes9x and Mesen-S agree to the single video field on both the CI synthetic payload (`CRC 926A`) and the local `stories260K` checkpoint (`CRC 8F27`):

| Cold-boot CRC mode (13 banks, 416 KiB) | First visible field | Verify done field | Live NMIs during check | Speedup vs bitwise-slow |
| --- | ---: | ---: | ---: | ---: |
| Blocking bitwise CRC, SlowROM | 1,141 | 1,141 | 0 | 1.00x |
| Blocking 256-entry table CRC, SlowROM | 315 | 315 | 0 | 3.62x |
| Blocking 256-entry table CRC, FastROM | 253 | 253 | 0 | 4.51x |
| Title-first table CRC, SlowROM | 1 | 319 | 318 | 3.58x (1,140 fields saved to visible) |
| Title-first table CRC, FastROM | 1 | 257 | 256 | 4.44x (1,140 fields saved to visible) |

In title-first mode, the period blue-and-cream title is visible on field 1 while NMI and auto-joypad stay live (`PAD_SEEN` records a Start press during bank verification). Planted one-byte corruptions in banks 1, 7 and 13 fail closed with `FAULT = 1` on both cores.

Separating reset-to-visible across all 42 playtest editions (`boot-check --all-editions`), Snes9x and Mesen-S again agree to the single field on every cartridge. All live model cartridges reach their first visible picture in 1 to 6 fields (Ferry Post and Ferry Chest live: 1; Notice Board live and TURTLE live: 2; Midnight Signal live Slow/Fast/JA and Station Shift: 3; Comet live, Terminal Slow/Fast/256, Rune's Desk and Action Desk: 4; Intermission live/long and T4S Chat: 6). The longest authored cold boot is `25-good-measure.sfc` at field 88 (uploading the 40 KiB SPC700 guitar sample bank before enabling the screen), followed by `23-pulse-deck-echo.sfc` (18), `41-night-bus.sfc` (16), `40-pulse-deck-jam.sfc` (12), and `22-pulse-deck.sfc` / `24-afterimage-sessions.sfc` (10); all remaining editions appear in 1 to 5 fields. Rebase note: the atomic-commit NMI guard introduced zero cold-boot field shift across the 42 editions and moved Action Desk's stock AQ close-call completion from 14,943/14,944 to 14,894 fields on both Snes9x and Mesen-S while preserving exact token IDs, KV bytes and logits.

### Scene packing and worst-frame VBlank budgets

Run `scene-budget-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs) and `tile-spans --audit` on the host. The offline suite verifies the exact DP dirty-span planner against greedy merges, separate cell writes and full-row transfers, and fails closed on every planted hazard (forbidden register/page/state boundary crossing, shared text/lamp palette index, mismatched palette/priority tile flip, 33-sprite and 36-sliver OAM scanline overflows, 64 KiB VRAM region overlap, stale scene epoch and 239-line mandatory deadline miss).

On live NTSC 224-line transitions (1,364 master clocks per scanline, 4 clocks per H-dot, deadline scanline 262 = 50,468 clocks from line 225), both independent cores are reported separately below:

| Busy transition (NTSC 224-line) | Snes9x V,H span (master clocks / margin) | Mesen-S V,H span (master clocks / margin) | Key guarantee |
| --- | --- | --- | --- |
| The Vanishing Act 1,728 B act-change + bell + adjacent pad (`1050716cf5dc`) | `228,124..239,159` (15,144 mc / 30,736 mc) | `228,124..239,161` (15,152 mc / 30,728 mc) | 2-field visible ack; zero missed adjacent pad edges; pixel-exact final frame |
| The Vanishing Act planted oversized cosmetic queue (`STAGE_OVERLOAD_QUEUE`) | `228,123..232,175` (5,664 mc / 40,220 mc) | `228,123..232,176` (5,668 mc / 40,216 mc) | Heavy act change defers oversized 5,632 B cosmetic (`deferred=2`); next scene runs fresh 256 B cosmetic (`runs=1`) |
| Cape Orion live NMI + beam + flash `Y` + 58 B caption DMA (`CAPE_HV_TRACE`) | `225,0..229,318` (6,728 mc / 43,740 mc); DMA `229,85..229,318` (932 mc) | `225,0..229,313` (6,708 mc / 43,760 mc); DMA `229,80..229,313` (932 mc) | Combined VBlank NMI + flash lamp + 58 B caption DMA finishes on line 229 with 0 overruns and exact T1/T2 IDs |
| A Good Measure studio-to-yard full room + panel + OAM (`7b4d67e9f56c`, `MEASURE_HV_TRACE`) | `225,51..244,168` (26,384 mc / 23,880 mc; 2,153 VBlanks, 0 overruns) | `225,52..244,169` (26,384 mc / 23,876 mc; 2,153 VBlanks, 0 overruns) | VRAM 33,760/65,536 B, OAM <= 12 sprites / 24 slivers, SRAM 0 B; all 3,328 WRAM session bytes match `zero` under `random:1` and `random:2` |

### Playtest routes, Mode 7 guard and spoiler-free observation contract

Run `playtest-routes --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs):

1. **Join-and-leave during active unattended events (#19, #40, #43).** On **Super TURTLE** (`12-turtle.sfc`), joining mid-wildlife cycle at fields 460 through 523 (slow Right step, directional `L` Listen, `A` dive) and leaving the pad released diverges from the zero-input event digest (`base_changes=3 pos=24` vs `visitor_changes=4 pos=26`, `post_leave=2` calm transitions after leaving), and a cold reset restores the opening position identically on both cores. On **A Good Measure** (`25-good-measure.sfc`), joining mid-notebook with `X`, `Right`, `A` hands over a topic word (`source=0` -> `source=1`, score `50fbe21b8c` vs baseline `d4655b29f8`), enters the backyard with audible band output (`159,343` audible pairs on Snes9x and `159,352` on Mesen-S across fields 2,600 through 2,900), and wipes the volatile session cleanly on a dirty-WRAM (`random:1`) cold reset.
2. **Real-game Mode 7 + live inference guard (#19).** On **The Ferry Chest** live cartridge, inspecting exhibits through the Mode 7 turntable and pressing `X` directly from Mode 7 restores Mode 1 before executing all 5 transformer layers (`TURN_ACTIVE=0`, `TURN_CONFLICT=0`, exact T1/T2 parity at field 1,593 on both cores). Planting a Mode 7 / PPU-multiplier write (`$211B`/`$211C`) inside live NMI (`MUSEUM_PLANT_M7_OVERLAP`) fails closed both statically in `sfc::preflight` and dynamically in emulator integer parity on both cores.
3. **Spoiler-free public-screen observation contract (`t4s-obs-v1`, #19).** Two independent clients (a scripted client and a closed-loop public-screen policy reading only pixel-decoded `scene_tiles::read_caption` text, with zero WRAM reads) drive **The Vanishing Act** through `PadContract` and reach identical Act 1 state on both cores. Negative controls fail closed: omitted-cue swaps remain on Act 0 with `GIVE THE VOLUNTEER A CUE`, contradictory `Left+Right`/`Up+Down` and out-of-range buttons are rejected, stale observation receipts are rejected, disconnect/pause clears held inputs to zero, and any spoiler-bearing payload key (`wram`, `secret`, `rng_seed`, etc.) is rejected.

See also the [comparative showcase slate review](slate-review.md) (#156).

### 4 MiB HiROM, 6 MiB ExHiROM and packed-weight fetch cost

Run `board-check --core <libretro.so>` on Snes9x and Mesen-S (model-free checks are wired into both CI core jobs; add `--stock-replay` with local `models/stories260K.bin` and `models/tok512.bin` for the stock 8-token BOS and terminal replays, or build the stock terminal directly with `build --target terminal --board hirom4m`). `rom-check --hirom-4m` and `rom-check --exhirom-6m` verify headers, weighted 6 MiB checksums, 32 KiB battery SRAM fields, FastROM `MEMSEL` + high-bank transfers, NMI latch safety and full 16-register display-init walks.

1. **4 MiB FastROM HiROM (`$31`, `cfg/hirom4m.cfg`, ROM `a036bdfee49285d2...`):** all 10 ROM bank/mirror probes (`$C0:0000`, `$40:0000`, `$C1:9000`, `$81:9000`, `$01:9000`, `$DF:0000`, `$9F:8000`, `$7D:0000`, `$FF:0000`, `$FF:F000`) and all four non-aliasing 8 KiB battery SRAM banks (`$B0-$B3:6000-$7FFE`, SlowROM mirror `$30-$33:6000`, 32 KiB wrap `$B4:6000`, and libretro 32 KiB battery export) match on both Snes9x and Mesen-S.
2. **6 MiB FastROM ExHiROM (`$35`, D24, `cfg/exhirom6m.cfg`, ROM `51ecc730538adf0c...`):** all 15 ROM probes across the lower 4 MiB FastROM (`$C0-$FF`, `$80-$BF:8000`) and upper 2 MiB SlowROM (`$40-$5F`, `$60-$7D` mirror, `$00-$1F:8000`, confirming inverted `A23` via `$81:9000 != $01:9000`) and all four non-aliasing 8 KiB battery SRAM banks (`$B0-$B3:6000-$7FFE`, `$B4:6000` wrap, battery export) match on both cores.
3. **Kit runtime and model replay on 4 MiB HiROM (`$31`):** `src/bench_lifecycle.s` (`ALT_PAGE`, `BANKED_KIT`, `HIROM4M`, ROM `3ce1545e777a40f2...`) passes all 8 ABI lifecycle cases (`test/abi/lifecycle-v1.txt`) via `JSL` into FastROM HiROM bank `$C1` (`PBR = $C1`) on both cores. The synthetic 5-layer 4-position sequence (`78b202ba5ff6f185...`) matches all 1,360 KV bytes, 512 logits and CRC `22D8` at frame 1,770 on both cores. With local `stories260K`, the stock 8-token BOS replay (`750c894f9466c114...`) matches T1/T2 (IDs `[403, 407, 261, 378, 432, 383, 286, 261]`, 2,720 KV bytes, CRC `9D4C`) at frame 4,000 on both cores, and the stock terminal (`067650d19427edfe...`) matches T1/T2 plus pixel-exact framebuffer for `AS` -> `"arah"` (continuation `[295, 412, 415]`, CRC `FF61`) at frame 2,898 on both cores.
4. **48 KiB (`256 x 192`) transposed packed-weight fetch comparison (`src/bench_boards.s`, T0 exact on all 256 rows):** atomic VBlank-NMI + H/V stamps on both cores (including ~3% DRAM refresh and row-output store):

| Packed-weight fetch layout (48 KiB = 49,152 B, T0 exact) | Snes9x clocks (clk/B) | Mesen-S clocks (clk/B) | Delta vs HiROM linear | DBR switches | ROM SHA-256 |
| --- | ---: | ---: | ---: | ---: | --- |
| HiROM FastROM linear (`$C1:4000`, `abs,X`) | 1,243,468 (25.298) | 1,243,472 (25.299) | 0.000 clk/B | 0 | `4e7137630c8e6315...` |
| LoROM FastROM bank-switched (`$81/$82:8000`, `abs,X`) | 1,286,124 (26.166) | 1,286,124 (26.166) | +0.868 clk/B | 512 | `f39b8803df2b3331...` |
| ExHiROM SlowROM upper 2 MiB (`$41:4000`, `abs,X`, D24) | 1,344,736 (27.359) | 1,344,736 (27.359) | +2.060 clk/B | 0 | `4e9397bb5fa5c889...` |
| LoROM FastROM long-indexed (`$81/$82:8000`, `long,X`) | 1,547,636 (31.487) | 1,547,640 (31.487) | +6.188 clk/B | 0 | `864f3aae195549b3...` |

### Native ternary recurrent token go/no-go (#87)

Run `recurrent-bench --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required). Every variant matches the Rust integer reference in `recurrent_bench.rs` bit-for-bit across all 96 residual words, all persistent recurrent `h`/`x_prev` state words, all expert routes, all 256 signed logits, argmax token and stack canary `$AC35`, while remaining 100% Mode-7 safe.

**Go/no-go cost verdict (`#87`, seeded random weights, cost only; the model is not trained and no output quality is measured; parity tier: emulator, T0 against the Rust integer reference):** **GO (`<= 40` master clocks per active ternary weight with 0 mismatches)** on both Snes9x and Mesen-S for clean FastROM (`38.955 clk/w`, `3.57 tok/s`), live Mode 1 + VBlank NMI + 256 B VRAM DMA + auto-joypad + SPC700 port (`39.302 clk/w`, `3.54 tok/s`, `f_live = 1.0089x`), and the held-out 3-layer token (`39.390 clk/w`).

| Variant (`src/bench_recurrent.s`, 4 MiB HiROM `$31`, T0 exact) | Active weights | Snes9x clocks (clk/w) | Mesen-S clocks (clk/w) | Key finding | ROM SHA-256 |
| --- | ---: | ---: | ---: | --- | --- |
| Clean 2L FastROM token (`REC_MODE=1`) | 154,368 | 6,013,412 (38.955) | 6,013,412 (38.955) | 0.280 s/tok (3.57 tok/s), cost-only GO (`<= 40`), seeded random weights | `389d0c78972b30c0...` |
| Live 2L Mode 1 + NMI + 256 B DMA + joypad + SPC700 (`REC_MODE=2`) | 154,368 | 6,066,908 (39.302) | 6,066,904 (39.302) | `f_live = 1.0089x`, 18 VBlanks, GO; B cancels cleanly at sub-step 1 | `1bcfbe8e5cc91b22...` |
| SlowROM weights (`$01-$0B`) + FastROM code + long WRAM (`REC_MODE=3`) | 154,368 | 6,299,104 (40.806) | 6,299,068 (40.806) | `+1.851 clk/w` over FastROM clean | `284adf0cc136fac1...` |
| Page alignment `128x96`: aligned vs `+$FF` unaligned (`REC_MODE=4`) | 12,288 | 276,540 vs 301,636 | 276,540 vs 301,640 | `+2.042 clk/w` across 4,064 crossings | `66038a186d5d449a...` |
| Held-out 3L FastROM token (`REC_MODE=6`, routes `[1, 3, 0]`) | 219,264 | 8,636,748 (39.390) | 8,636,752 (39.390) | H1 pred `8,565,584` (`-0.82%` residual), GO | `a68957beff743526...` |
| Optional static-scale int8 attention (`REC_MODE=7`, 64 keys x 16 lanes) | 1,024 prod | 1,251,132 (1,221.8/prod) | 1,251,132 (1,221.8/prod) | 19,548.9 clk/key (Mode-7 safe; an earlier revision added "2x-4x faster than stock" from a different workload, and that comparison is withdrawn) | `10103412f9545145...` |

**H1 measured kernel table vs `docs/models/arch-experiments.md` estimates (FastROM HiROM, T0 exact, Snes9x / Mesen-S):**

| Kernel / component | `arch-experiments.md` estimate (opt / pes) | Measured (Snes9x / Mesen-S) | Status |
| --- | ---: | ---: | --- |
| T3 lookup weight (`H2`) | 19.3 / 46.3 clk/weight | 20.324 / 20.325 clk/weight | Confirmed (within 5.3% of opt; no 2.4x inflation) |
| T3 per-row overhead (incl. static shift + store) | 200 / 600 clk/row | 299.0 / 299.0 clk/row | Confirmed (within range) |
| T3 table build per input element | 1,200 / 2,880 clk/elem | 1,118.0 / 1,118.0 clk/elem | Confirmed (beats opt) |
| Embed + hashed bigram + trigram (`d = 96`) | 200..600 + 96 adds | 81,996 / 81,956 clk total | Replaced (1.36% of 2L token) |
| Token shift (`d = 96`, static `1/2` and `3/4`) | 150 / 600 clk/ch | 436.5 / 437.0 clk/ch | Confirmed (within range) |
| Static-scale RMSNorm + int8 quantize (5A22) | 150 / 600 clk/ch | 832.8 / 832.8 clk/ch | Replaced (1.39x pes; Mode-7 safe) |
| minGRU gated recurrent update (5A22, Mode-7 safe) | 300 / 900 clk/ch | 1,581.6 / 1,581.6 clk/ch | Replaced (1.76x pes; 5.0% of 2L token) |
| ReLU^2 + int8 quantize (`ff = 192`, ROM LUT) | 150 / 600 clk/ch | 285.2 / 285.2 clk/ch | Confirmed (within range) |
| 4-expert ternary router (`4 x 96` + argmax) | unmeasured | 10,760 / 10,760 clk | Measured (0.18% of 2L token) |
| Signed 16-bit argmax (`V = 256`) | 30 clk/tok | 249.8 / 249.8 clk/tok | Replaced (1.06% of 2L token) |
| Static-scale attention (`64` keys x `16` lanes, 5A22) | 400..3,000 + 120..300/lane | 19,548.9 clk/key (1,221.8/prod) | Replaced (no like-for-like stock comparison was measured) |

**H1 held-out full-projection residuals (`REC_MODE=5`, independent activation and weight traces, ROM `869aba6173c4f773...`):** `64x96` actual `245,444 / 245,448` vs pred `251,339 / 251,336` (`+2.40%`), `128x96` actual `384,328 / 384,324` vs pred `395,349 / 395,344` (`+2.87%`), `192x192` actual `995,480 / 995,484` vs pred `1,021,304 / 1,021,304` (`+2.59%`).

### Model package contract and 7-family cartridge runtime (#104)

Run `pkg-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required). `pkg-check` first runs five negative contract checks (tampered tensor SHA-256, invalid `t3_gray` byte `53`, overflowing T3 `accum_bound`, research-role `pack` refusal without `--allow-research`, and missing sealed-set digest) and verifies `model emit-asm` deterministic `.byte` emission for small `asm-table` models (`<= 4,096 B`). It then builds a synthetic `t4s-pkg-v1` package for each of the seven families (`0..6`), runs `model check`, packs onto LoROM 256 KiB, HiROM 4 MiB, and ExHiROM 6 MiB (including upper 2 MiB SlowROM far banks `$41`/`$42`), and verifies byte-for-byte parity on both Snes9x 1.63 and Mesen-S across fragment streams, final logits, recurrent state `h`/`x_prev`, expert routes, 8-byte manifest SHA-256 echo, stack canary `$AC35`, and `src/story_runtime.inc` lifecycle completion (`DP=$0800`, `RT_DONE`) plus mid-backend cancellation (`DP=$0900`, `RT_CANCELLED`, `rt_get_fragment = 0`):

| Family (`t4s-pkg-v1`, T0 exact on Snes9x & Mesen-S) | Board / region | Rounding | Verified outputs | Extra checks | ROM SHA-256 |
| --- | --- | --- | --- | --- | --- |
| `0` `stock-transformer` | `lorom256` (`$20`, lower) | `half-up-carry` | 6 frag B (3 tok) + 16 logits | 1-head KV attn, `DP=$0800/$0900` | `168883b5ca237df6...` |
| `1` `recurrent-text` | `hirom4m` (`$31`, lower) | `half-up-carry` | 6 frag B (3 tok) + 16 logits + `h`/`p` + routes | T3 + minGRU + MoE + n-gram | `870eed166e156fb4...` |
| `2` `picture-planner` | `exhirom6m` (`$35`, upper 2 MiB) | `half-even` | 8 frag B + 8 logits | Far-bank `$41` reads, `FASTCODE` | `88103d57145559b1...` |
| `3` `critic` | `hirom4m` (`$31`, lower) | `half-up-carry` | 3 frag B (`i16` + accept) + 1 logit | Scaled `i8` MLP | `70d4d2e8f419779c...` |
| `4` `speech-frontend` | `lorom256` (`$20`, lower) | `floor-shift` | 12 frag B (3 frames) + 3 logits | Duration LUT + `asm-table` (1,427 B) | `af804d9b6354b080...` |
| `5` `decision-policy` | `lorom256` (`$20`, lower) | `half-even` | 3 frag B (action + margin) + 6 logits | `asm-table` (1,317 B) | `a02c7cd4fc728633...` |
| `6` `song-writer` | `exhirom6m` (`$35`, upper 2 MiB) | `half-up-carry` | 12 frag B (3 events) + 4 logits + `h` | Far-bank `$41`/`$42` reads + minGRU | `e5243ba84ae42210...` |

### Native paired query-head shared K/V benchmark (#45)

Run `paired-kv-bench --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required). `src/bench_paired_kv.s` runs both serial 2-head attention and paired shared-K/V 2-head attention over canonical 68-byte packed KV slots in `$7E:4000+` (`1,600 B` paired workspace at `$7F:D600..DC3F` as declared in the source, whose ca65 build asserts the span; Mode-7 safe) across `n = 1, 50, 256` with exact K ties, zero-scale K/V slots, and exponent spread. Serial, paired, and Rust `ref_model` match bit for bit on all variants (`0` mismatches, stack canary `$AC35` intact), halving logical KV reads from `10,240` B to `5,120` B per pair at `n = 256`:

| Variant (`src/bench_paired_kv.s`, `n = 256`, T0 exact) | Serial clocks (Snes9x / Mesen-S) | Paired clocks (Snes9x / Mesen-S) | Delta | Live NMIs | ROM SHA-256 |
| --- | ---: | ---: | ---: | ---: | --- |
| LoROM SlowROM (`$20`) quiet | 20,178,204 / 20,178,204 | 19,227,936 / 19,227,936 | -4.71% | 54 | `a7924b969e7c4bf9...` |
| LoROM FastROM (`$30`) quiet | 17,465,396 / 17,465,396 | 16,672,212 / 16,672,212 | -4.54% | 47 | `c9868782b8044930...` |
| LoROM FastROM (`$30`) live Mode 1 + NMI + joypad | 17,649,980 / 17,649,972 | 16,849,248 / 16,849,248 | -4.54% | 47 | `ea89814ee3d4bec4...` |

Verdict (`#45`): because halving KV byte fetches yields only a 4.54%-4.71% clock gain while doubling simultaneous scratch to `1,600 B` in `$7F`, the stock runtime keeps the simpler serial path as default.

### Low-rank binary projection host screen (#180)

Run `lowrank-screen` (no weights required). On the `192 x 96` FFN matrix (SVD cumulative energy `58.7%` at `r=4`, `70.6%` at `r=8`, `80.8%` at `r=16`, `89.4%` at `r=32`) across 48 ordinary inputs and 32 decision-changing paired clues:

| Candidate (`192 x 96` FFN, host screen) | ROM B (`bits + scales + align`) | WRAM B | H1 clk | Ord RMSE | Clue RMSE | Clue Flip% | Clamps |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `T3 ternary (full)` (`#87` baseline) | 6,720 (`6144+576+0`) | 2,048 | 539,348 | 5.18 | 5.01 | 93.8% | 0 |
| `T3 narrow (half-ff)` | 3,360 (`3072+288+0`) | 2,048 | 323,338 | 8.80 | 8.42 | 65.6% | 0 |
| `i8-lowrank r=8` (same-layer control) | 2,944 (`2304+600+40`) | 16 | 513,542 | 6.20 | 5.97 | 93.8% | 112 |
| `i8-lowrank r=16` (same-layer control) | 5,264 (`4608+624+32`) | 32 | 1,027,085 | 5.13 | 4.82 | 93.8% | 112 |
| `unrot-bin r=16` / `rot-bin r=16` | 1,248 (`576+608+64`) | 928 | 258,381 | 9.71 / 8.83 | 9.12 / 8.49 | 84.4% / 87.5% | 113 / 112 |
| `unrot-bin r=32` / `rot-bin r=32` | 1,856 (`1152+640+64`) | 1,088 | 359,322 | 9.68 / 8.45 | 9.04 / 7.88 | 75.0% / 90.6% | 113 / 117 |

Stop-rule verdict (`#180`): **STOP** (keep measured ternary; do not build a 2-pass low-rank binary 65816 kernel).

### Recurrent ternary trainer, MoE routing, lookup memory, and P1/P2 packing (#130, #131, #132, #133)

Run the CPU verification commands in `tools/tokens4snes-train` (`recurrent-check`, `recurrent-e4`, `moe-bakeoff`, `pack-study`, `rom-capacity-study`; zero weight files required, tested in `Optional GPU trainer (D21, D22)` CI):
- **`recurrent-check` (`#130`, `#104`):** 7-probe central finite-difference gradient check across `emb`, `l0_mu` token-shift, `l0_canon_mix` 3-tap Canon conv, `l0_wz`/`l0_wv` minGRU, `l1_rec_q` gated-delta recall head, and untied `whead` passes with `max_err = 0.000352 <= 0.003`. Fixed-size `T4SRST01` state export/import (`1,044 B`) matches chunked vs unchunked logits and `h` with `max_diff = 0.00e0`. Exact checkpoint resume (`2 + 2 == 4` steps) matches loss `2.707700` and all 6,012 parameters (`max_param_diff = 0.00e0`). Direct `t4s-pkg-v1` export passes `model_pkg::check_package` (`24` tensors, `3,313 B`, `manifest_sha256 = 660c014de3878006...`). The package is a synthetic fixture named `recurrent-synthetic-fixture`; its digests now cover the training sequences and the id table.
- `moe-bakeoff`, `pack-study` and `rom-capacity-study` use packed integer projections and float state on CPU. The scorer now applies the learned mixer, FFN and final RMSNorm gains. Previously it omitted all three and compared the packed router with a float router fed the post-FFN residual. Both routers now use the same pre-FFN input. Each 12-step test uses six training and six separately seeded development streams with vocabulary 24 (uniform 4.5850 BPB). Learned routing changed 13.64% of decisions. The nested pools of 2, 4 and 8 changed 14.29%, 9.74% and 24.68%. The six lookup arms scored 4.7456 to 4.7983 BPB. Across 45,276 rows per packing arm the largest accumulator magnitude was 958 of 32,767. P1 reached the group L1 limit of 127 and P2 reached its floor of two zeros. These are toy controls. The large corpus runs and the 4-vs-5 decision (#171) remain open.

#### Recall at the window boundary

Run `recurrent-e4 --backend cpu --window 16 --steps 15 --cases 4` and repeat with `--window 64`. Each distance has four matched triples with a first binding, a correction and an unseen query. Keys, values and filler use disjoint alphabets. A nearer distractor never answers the query. Only the final one-byte answer contributes to the training loss and dev BPB. Train and dev prompts use seeds 1301 and 1302 with an overlap check. Each model starts from the same shared weights. The attention window holds the query itself. At distance `window - 1` only the value is directly visible. At `window` even the value is gone.

| Window | Distances from value to query | Serialized bytes for recurrence / delta / attention |
| ---: | --- | ---: |
| 16 | 4, 15, 16, 17, 32 | 900 / 1,044 / 2,440 |
| 64 | 4, 63, 64, 65, 128 | 900 / 1,044 / 7,048 |

All three models abstained on every query at each distance. That gives 4/4 correct abstentions but also 8/8 false abstentions per row. This short run cannot rank recall. The state regression exposed a separate defect. Splitting a windowed prompt lost its keys and values, changing logits after even one input. Tests now round-trip the [window state](math.md#recurrent-ternary-trainer-moe-routing-lookup-memory-and-p1p2-packing-bounds-130-131-132-133) across eviction and require exact remaining logits and final state. Fixed-point saturation, native cost, longer training and a game dialogue remain open (#130, #145).

#### Paired lookup cooldowns

`rom-capacity-study --backend cpu --cooldowns 5,20,80` trains one SGD trunk per seed and arm. Each branch takes the last 20% of its updates at a linearly declining rate, with the same absolute example indices. A regression compares the forks against independent continuous training. The no-table and hashed n-gram payload estimates are 1,680 and 2,256 bytes. The arms share 12 training streams. Each of the 24 separate development streams starts with reset state. Reported gains subtract the table score from the control in BPB. Intervals resample whole paired streams 2,000 times.

| Seed | Gain at 5 | Gain at 20 | Gain at 80 (paired 95% interval) | Late / middle |
| ---: | ---: | ---: | --- | --- |
| 132 | 0.021621 | 0.017658 | -0.043309 [-0.109018, 0.027657] | Undefined, middle interval crosses zero |
| 134 | -0.036324 | -0.041986 | 0.025029 [-0.030111, 0.085660] | -0.5961 |

Both late intervals include zero. No table is selected. The two arms have unequal payloads and only 960 training targets per late endpoint. A matched-budget corpus comparison and per-family intervals remain open (#132).

### Fast picture planner pairwise relations and native 65816 replay (#73)

- **Host two-seed and equal-payload relation study (`tools/tokens4snes-train`):** adding the `2,680 B` integer pairwise source-target relation scorer (`planner --relation-study`) at strictly smaller total payload (`8,128` buckets + pairwise = `622,968 B` vs `8,192` control = `623,808 B`, 0 caption overlap with training, no sealed run) raised held-pair paraphrase (`6,804` captions) exact complete plans from `2,488 / 2,442` (`36.6% / 35.9%`) on the `8,192` greedy controls (seeds 1 / 2) to `3,978 / 3,437` (`58.5% / 50.5%`), cutting wrong targets from `1,703 / 1,589` to `368 / 427` and reversals from `124 / 110` to `6 / 4` (100% legal; full tables in [docs/models/planner-relations.md](models/planner-relations.md)). `--export-pkg <dir>` exports a validated `t4s-pkg-v1` family `2` (`picture-planner`) package.
- **Native 65816 dual-core replay (`planner-check --core <libretro.so>`, wired into both Snes9x and Mesen-S CI):** `src/bench_planner.s` (256 KiB SlowROM LoROM, Mode-7 safe, `~16.5 KiB` packed Bank 1 tables, `t4s-pkg-v1` family `2` `manifest_sha256 = f4a2f229cde8...`) matched the Rust integer reference byte for byte (`W_NWORDS`, `W_NFEATS`, `Q0`, `Q1`, all `104` `OUT_LOGITS`, canonical typed `PLAN_OUT`, and 108-byte Scene Composer `COMP_REC_OUT`, stack canary `$AC35` intact) on **both Snes9x 1.63 and Mesen-S** across all 8 built-in Scene Composer captions (`8/8` exact composer records), all 16 held-out compositional paraphrases (`14/16` exact plans vs `0/16` keyword, `16/16` exact relations vs `0/16` keyword, `34/34` subject recall vs `9/34` keyword, `16/16` legal and composed cleanly through `composer_ref::Composer`), and live Mode 1 NMI timing (`max 11 frames = 0.183 s <= 1.0 s` at **T0 parity** on both cores), plus clean B-button cancellation at stage 2 with zero partial plan bytes. Human 2AFC preference testing (`169` judgments) and sealed scoring remain open under `#73`.

### Picture critic planted-defect benchmark and native 65816 replay (#75)

Run `critic-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required). `src/bench_critic.s` (256 KiB SlowROM LoROM, Mode-7 safe, `127 B` packed T3Gray tie-break weights validated as `t4s-pkg-v1` family `3` `critic`, `manifest_sha256 = 2c10d5c95cc7...`) matched `composer_critic.rs` byte for byte on all `49` scenes (`legal`, `exact_score`, `worst_defect`, `worst_target`, `defect_mask`, checklist counts, all `18` extracted features, `pref_score`, and `final_rank`) on **both Snes9x 1.63 and Mesen-S** in `34` NTSC frames (`0.566 s` total across `49` scenes, `< 1` frame per scene, parity tier: emulator T0 exact, not hardware):

- **Valid baselines and unusual valid layouts:** `11/11` passed exact legality (`0` false positives across all 8 Scene Composer captions plus 3 shifted valid layouts).
- **Planted defects across all 8 strata:** `14/14` caught and `14/14` pinpointed to the exact defect class (fallback-sign substitution, missing subject/count, dropped/reversed planned relations, clipped/unreadable subjects, H6 night-ramp black collapse and low figure-ground contrast, SNES OAM scanline sliver overflow `> 34` and invalid VRAM tile index, severe unrelated overlap, and ungrounded float). The legacy hand-written `Composer::critic` missed `9/14` planted defects and gave fallback-sign substitutions up to score `89` (vs exact critic `legal = 0`, `exact_score <= 15`).
- **Held-out valid scene ranking and hard legality gate:** trained strictly on dev captions `1..4` and evaluated on caption-disjoint held-out captions `5..8`, the learned T3Gray tie-breaker won `12/12` valid preference pairs vs `4/12` for rule-only exact scores, while the hard legality gate kept every illegal scene strictly below every legal scene (`max illegal rank -31968 < min legal rank 4511`). Worst-defect-driven repair recovered `4/4` repairable defect families with zero regressions. Human caption-fit agreement and pairwise look testing remain open under `#75`.

### Shape-program writer and native 65816 4bpp rasterizer (#74)

Run `shape-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required). `src/bench_shape.s` (256 KiB SlowROM LoROM, Mode-7 safe, `7,064 B` packed T3Gray weights validated as `t4s-pkg-v1` family `2`, `manifest_sha256 = da9fe20d114a...`, binding sealed `test/sealed/shape-concepts-v1.tsv` SHA-256 `32b3b9e4d0b4...`) matched `shape_dsl.rs` byte for byte on all `10` diagnostic witnesses across `W_SLOTS`, `.shp` bytecode (`W_PROG`), all `1,024` rasterized pixels (`W_CANVAS`), all `512` bytes of 4bpp SNES VRAM tiles (`W_TILES`), `W_LEGAL`, `W_NONEMPTY`, and `W_OPAQUE` on **both Snes9x 1.63 and Mesen-S** in at most `28` NTSC frames (`0.467 s` per subject, parity tier: emulator T0 exact, not hardware):

- **Evidence scope:** all 9 semantic witnesses below are **composition and paraphrase holdouts** (none of their `.shp` programs appear in the ROM art or training set; the writer has zero stored subject templates and zero retrieval lookup). Large-corpus vocabulary holdouts and human forced-choice recognizability tests remain open under `#74`.
- **Legality, semantic generalization, and non-retrieval proof:** `10/10` witnesses passed fail-closed `.shp` automaton validation and non-empty 4bpp rasterization (including open-ended nonsense input `ZORB QUUX`). `9/9` semantic witnesses passed exact part-and-geometry verification vs `1/9` for nearest-training-program retrieval (`8/9` emitted strictly novel `.shp` programs absent from training).
- **Role-swap, part-count, paraphrase, detail-edit, and determinism checks:** `CAT WITH FISH TAIL` vs `FISH WITH CAT TAIL` swapped body/head/tail parts and differed by `199/512 B` in packed 4bpp SNES VRAM tiles; `FELINE WITH FINNED TAIL` generalized to cat-body + fish-tail; `CAT WITH TWO LEGS` drew `2` leg strokes instead of `4`; `CAT` vs `CAT WITH CROWN` preserved exact base body/head/tail/leg geometry while adding only the gilt crown; `OWL WITH FISH TAIL`, `FOX WITH BIRD WINGS`, and `BRASS KETTLE WITH FOUR LEGS` composed novel multi-part geometry; repeat execution on the emulator was bit-identical; and the semantic teacher-row filter rejected `2/2` planted legal-but-wrong teacher shapes (reversed body/tail and wrong leg count) while passing matched correct rows.

### Unified versioned save slots and A Good Measure boundary (#82)

Run `save-slots-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required). `src/bench_save_slots.s` (32 KiB SlowROM LoROM with 8 KiB battery SRAM `$70:0000-$70:1FFF`, Mode-7 safe, ROM `5fcfdb038b0a...`) verified `src/save_slots.inc` and [docs/save-slots.md](save-slots.md) on **both Snes9x 1.63 and Mesen-S** (parity tier: emulator T0 exact, not hardware):

- **All four item types, page alternation, and rollover:** cold boot -> save `PictureRecipe` (`gen 1`, Page 0) -> cold reload -> append `SongRecipe`, `TextTokens`, and `IdeaPitch` across 3 alternating commits (`Page 1 gen 2 -> Page 0 gen 3 -> Page 1 gen 4`) -> read-only cold reload under dirty WRAM/ARAM (`PowerOn::Random(0x8202)`) -> `$FFFF -> $0000` generation rollover with a legacy `model_version = 0` slot.
- **Torn-write / power-cut recovery:** `15` distinct host-synthesised torn images of Page 1 (`16` cases are listed and two of them, cuts `0` and `4`, leave byte-identical SRAM; an earlier revision reported `16/16`). No power is cut inside the core: the host writes the SRAM a cut would leave and the 65816 boots from it. The cases (zeroed magic, partial header/slot/payload/CRC prefixes, partial `"T4S\0"` commit marker, and single-bit payload/slot-CRC/page-CRC flips) cleanly recovered Page 0 (`gen 3`, 3 prior slots, `SS_ACTIVE` byte-identical) on both cores; host unit tests exhaustively verify every byte prefix `0..=used+2` and every single-bit flip.
- **PC `saves export` / `saves import` and live framebuffer parity:** private `slots.t4s` round-trips the full 8 KiB (and 32 KiB) battery byte for byte; portable `slot-01.srm` strips sibling slots and Page 1 history; `slot-02.mid` exports valid SMF Type 0 MIDI; legacy `model_version = 0` emits an explicit mismatch note; and all `40,960/40,960` picture pixels (`256 x 160`) that the host renders from the saved `PictureRecipe` are within `+-8` per channel of the live Scene Composer cartridge framebuffer on both Snes9x and Mesen-S (largest difference seen: `2` on Snes9x, `1` on Mesen-S). This is a tolerance match, not T0 exact; the save bytes are the T0 exact part. An earlier revision reported it as an exact match.
- **A Good Measure volatile boundary:** verified SNES header `$FFD6=$00, $FFD8=$00` (zero battery SRAM) and ordinary cold reset under distinct dirty WRAM/ARAM seeds (`PowerOn::Random(0x8203 -> 0x8204)`, no save-state restore) retains zero persistent songs alongside the persistent `bench_save_slots.s` positive SRAM control. Flash-cart and real-cartridge verification remain open under `#82` / `#68`.

### Prompt Painter live controller qualification and localized kana entry (#7, #39)

Run `picture-pad-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Same-ROM cold-boot controller entry (`src/bench_picture.s`, ROM `1f23a2183d29...` unmodified):** using normal SNES controller events on one unmodified Picture Letters ROM (`--ordered-features --turntable`), clears and submits both `CAT WITH FISH TAIL` (`912` entry frames, `18` draw frames) and `FISH WITH CAT TAIL` (`918` entry frames, `18` draw frames), verifying editor draft pixels, submitted `DRAFT` bytes, distinct `FEATURES` conditioning, and all `57,344` displayed screen pixels on **both Snes9x 1.63 and Mesen-S**.
- **64-byte cap and Mode-7 guard:** confirms the 65th `A` press stays capped at `64` bytes, `B` erases glyph 64, `A` replaces it, `START` prints, `X` saves to battery SRAM, and cold reboot + `Y` recalls the exact 64-byte card; Mode-7 turntable -> `START` edit -> print switches out of Mode 7 before the first multiplier write (`T_FIRST_MODE = $80`, `T_DENIED = 0`).
- **Localized real-kana controller entry (`src/bench_picture_locale.s`, `#39`):** verifies NFC canonical boundary equivalence (`アカリカ + U+3099 == アカリガ`, `cafe + U+0301 == café`, explicit rejection of non-NFC halfwidth `ｶﾞ`), enters `アカリガ` with voiced `ガ` in the final column via normal pad presses, verifies all 8x8 katakana pixels against `night_ja::bitmap_for` (zero blanks, zero romanization), checks exact 12-byte UTF-8 conditioning, verifies visible refusal of unsupported glyphs (`"UNSUPPORTED GLYPH"` on row 24), and reloads `アカリガ` from two-page CRC-16 SRAM across cold reboot on both cores.

### Parlor Sketch first playable on 4 MiB HiROM and 6 MiB ExHiROM (#168)

Run `parlor-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware). Built via `build --target parlor-sketch` (4 MiB FastROM HiROM `$31`, ROM `401a2a4331c6...`, `BoardProfile::HiRom4M`) and `build --target parlor-sketch --exhirom` (6 MiB FastROM ExHiROM `$35`, D24, ROM `daccd7d651cd...`, `BoardProfile::ExHiRom6M`, hot code/CHR in lower FastROM `$80/$C1-$C4` and cold 8-scene archive in upper SlowROM `$41`):

- **1-pad It Draws and Fix It replay:** both boards verified identical on **Snes9x 1.63 and Mesen-S**: period parlor wallpaper green / charcoal-on-cream / gilt-frame Mode 1 UI, hardware `MOSAIC` staged reveal (`$F3 -> $73 -> $33 -> $00`), 6-choice buzzing across Scene Composer captions with early-buzz scoring (`+200` on Round 1 Stage 2, `+300` on Round 2 Stage 1), exact `40,960/40,960` picture viewport pixel match (`256 x 160` including Wren's signature) against `composer::render` on both revealed scenes, Wren's `#75` critic-clue **Fix It** repair (`+250`, final score `750`), and 32 KiB battery SRAM persistence (`$B0:6000`) across cold reboot. Playtest recognizability (`>= 60%`) and sketch recognizer training (pending owner Quick Draw approval in `#171`) remain open under `#168`.
- **Cross-console lessons (`#72`):** documented in [docs/models/text-to-console-graphics-lessons.md](models/text-to-console-graphics-lessons.md) covering what failed, what worked, budgets/work-count parity, evaluations, and 2A03/2C02 NES translation.

### Independent Rust S-DSP audio model cross-check (#99)

Run `sdsp-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator cross-check, not hardware). `tools/tokens4snes-cli/src/sdsp.rs` renders four complete SPC700 audio programs independently at 32 kHz stereo PCM (analytical Apache-2.0 Gaussian table, zero copied LGPL tables per `speech.md` T11) and checks every clip against pre-registered objective tolerances (`env r >= 0.85`, `LSD <= 6.0 dB` over `125..4000 Hz`, dominant pitch error `<= 2.5%`, RMS ratio `0.65..1.55`):

| Audio target | Logged DSP writes | Snes9x 1.63 (`env r` / `LSD`) | Mesen-S (`env r` / `LSD`) | Coverage |
| --- | ---: | ---: | ---: | --- |
| `bench_sdsp_prim.s` (`772d993b8744...`) | 87 | `0.996` / `3.80 dB` | `0.990` / `4.05 dB` | ADSR, BRR loop, live `SRCN` switch `500 -> 1000 Hz` without `KON`, `PMON` (`3.33 / 3.45 dB`), `NON + EDL=0` FIR (`1.96 / 1.96 dB`), `EDL=2` echo decay |
| Super Pulse Deck (`--echo`) | 175 | `0.991` / `3.35 dB` | `0.990` / `4.56 dB` | 4-voice arrangement + Glass Echo (`EDL=2`, `ESA=$20`, `FIR7=$7F`) |
| Afterimage Sessions (Take 1) | 99 | `0.993` / `2.16 dB` | `0.993` / `2.57 dB` | ADSR electric-piano tine attack into single-period BRR loop + rhythm |
| A Good Measure (Studio Tape) | 1,880 | `0.980` / `3.94 dB` | `0.981` / `5.15 dB` | 8-voice Karplus-Strong guitar/bass/melody/drums + 64 ms stereo echo (`EDL=4`, 4-tap FIR, pitch glide, staggered strums) |

- **Planted-defect negative controls (`3/3` caught on both cores):** disabling `SRCN` loop-point reread, scaling pitch by `+10%`, and muting echo return each fail their pre-registered thresholds against live emulator captures; host unit tests also verify envelope inversion rejection.
- **Emulator-free `SongRecipe` WAV export (`#82` + `#99`):** `saves export` now renders saved `SongRecipe` slots directly to 32 kHz stereo `slot-NN.wav` alongside `slot-NN.mid` using `sdsp::render_song_recipe_wav` with zero emulator core required (`save-slots-check` verifies `slot-02.wav`).

### Compact English speech front end (#77)

Run `speech-fe-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator T0 exact, not hardware). `src/bench_speech_fe.s` (256 KiB SlowROM LoROM, Mode-7 safe, ROM `a574c9b1c4d6...`, `3,677 B <= 16 KiB` model payload validated as `t4s-pkg-v1` family `4` `speech-frontend` `manifest_sha256 = 2d6de343d034...` binding sealed `test/sealed/speech-eval-v1.tsv`) matched `speech_fe.rs` byte for byte on all `6` diagnostic cases and all `80` emitted phone/duration/F0 events (`23` lexicon hits, `3` OOV CART LTS fallbacks) in `4` NTSC frames on **both Snes9x 1.63 and Mesen-S** (stack canary `$AC35` intact):

- **OOV pronunciation:** the 26-letter CART LTS (`67` leaves) reached `99.0%` phone accuracy on `30` authored words that are absent from the lexicon, against `59.6%` for the NRL hand-rule baseline. The gold phones are project-authored, not taken from a pronouncing dictionary. The lexicon table returns its stored entry for `160/160` words, which checks table integrity and not accuracy. An earlier revision reported that round trip as `100.0%` token-weighted stream accuracy; that figure is withdrawn.
- **Duration and intonation:** the 18-leaf integer duration tree is fitted to a synthetic fixture whose durations come from a formula, not from recordings or alignments. On `56` held-out fixture rows (`236` fitted) it recovers the formula to `7.75 ms` MAE against `18.92 ms` for the rule and `25.34 ms` for a constant. That guards the fit, packing and tree walk. It says nothing about real speech timing; statement (`"LOUD NOISE."`) vs question (`"IS IT CLEAR?"`) terminal F0 slope polarity verified on native 65816 outputs. Sealed held-out evaluation and blinded human listening remain open under `#77`.

### Concurrent Option A formant-wave signal voice (#8)

Run `signal-voice-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware). `src/bench_signal_voice.s` + `src/audio/formant_voice.spcasm` (32 KiB SlowROM LoROM, `2,500 B <= 4 KiB` ARAM budget, every term taken from the built bank: `875 B` driver + `168 B` directory, mouth map and event queue + `576 B` 16 formant BRR loops + `621 B` 3 stop bursts + `9 B` silent stub + `247 B` unused and alignment pad inside the `2,496 B` upload + `4 B` `EDL=0` FIR echo buffer. An earlier revision listed an `899 B` driver and parts that summed to `2,268 B`. The `2,756 B` in the `spc-budget` row below is a different sum: the named parts without the stub and the unused bytes, plus `512 B` of zero page and stack) verified on **both Snes9x 1.63 and Mesen-S** under dirty power-on (`--power-on random:1`):

- **Concurrent T0/T2 invariance:** 8-token compute output and CRC-16 (`$52BF`), caption pixels (`"LOUD NOISE"` on row 26), and stack canary (`$AC35`) matched bit for bit across Voice ON, Voice MUTED (`Y` held at boot), and Fault Drill runs on both cores.
- **Audio onset, mouth sync, mute, B-cancel, and fault recovery:** Voice ON reached peak `19,691` (Snes9x) / `22,827` (Mesen-S) with `0`-frame send-to-audible latency and `1`-frame VBlank NMI mouth-to-audio skew; Voice MUTED produced peak `0`; mid-utterance `B` cancel at frame `22` cleared stereo PCM to peak `0` within `<= 3` frames; and Fault Drill (`X` held at boot: invalid phone ID `$77` + 20-event queue flood + `$FE` cancel) set both `$80` invalid-ID and `$40` overflow status flags (`status = $F0`) without hanging or corrupting compute. Blinded human word-transcription tests and full 5-layer `stories260K` listening integration remain open under `#8`.

### Japanese kana-to-mora, accent, and JSUT-free timing (#80, #77)

Run `speech-ja-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator T0 exact, not hardware). `src/bench_speech_ja.s` (256 KiB SlowROM LoROM, Mode-7 safe, ROM `d0f98b604c39...`) matched `speech_ja.rs` byte for byte across all `8` minimal-pair and authored cases (`33` morae total) in `1` NTSC frame on **both Snes9x 1.63 and Mesen-S** (stack canary `$AC35` intact):

- **JSUT retirement and permitted timing fit:** provenance gate rejected `5/5` retired/non-commercial tags (`jsut`, `JSUT-BASIC5000`, `jvs`, `jsss`, `reazonspeech`); the 128-byte mora timing table (table SHA `aa6cd6cf8f5a...`) is fitted to `10,240` synthetic fixture events tagged `synthetic-timing-fixture` (rows SHA `df224f5802d9...`), with `2,560` held out. It recovers the generating formula to `5.45 ms` MAE against `27.20 ms` class-only and `30.65 ms` constant. No Kokoro, Common Voice or other recorded data has been aligned yet. An earlier revision tagged these rows `kokoro-pd`; that label was wrong.
- **Kana-only line families and mora-BPE (`#80`):** `24/24` authored Japanese line families passed NFC katakana, wakachigaki, kinsoku, and state-card legality checks; `5/5` planted defects (kanji, halfwidth kana, line-start small kana, terminal `ッ`, and state-card contradiction) were rejected; mora-BPE trained `92` pieces (`<= 384`, `4.87` bytes/mora, `11.6` tokens/line, `0%` unknown morae).
- **Minimal-pair native 65816 verification:** separated Tokyo pitch-accent `ハシ` (atamadaka `1` -> `H_drop $049B`) vs `ハシ` (odaka `2` / heiban `0` -> `L $0354`), long vowel `オバサン` (`4` morae) vs `オバーサン` (`5` morae), high-vowel devoicing `キタ` (`キ` devoiced before `タ`), geminate `キッタ` (`3` morae, `ッ` `Q` closure), and authored Midnight Signal line `オリオンミサキ カラ シンゴウ` (`14` morae). Native Japanese speaker review and real Kokoro/Common Voice JA corpus alignment runs remain open under `#80` and `#77`.

### Woodshed SPC700 trio, APURAM budget, and Wave 16A music checks (#152, #161, #13, #52)

Run `spc-budget` (wired into `ci host`) and `woodshed-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **64 KiB APURAM pack report (`spc-budget`, `#152`):** five of the six rows take their bytes from the built SPC700 images: Woodshed Trio (`9,197 B` total, `56,339 B` slack, `2,048 B` resident model, `6,631 B` upload), Option A Signal Voice (`2,756 B`), Super Pulse Deck + Glass Echo (`12,288 B`), Afterimage Sessions (`6,512 B`) and A Good Measure Studio Band (`52,168 B`, `13,368 B` slack). Woodshed Full Ceiling (`53,254 B` at `16 KiB` model + `30 KiB` samples + `4 KiB` echo, `12,282 B` slack) is a planned row with no image. One cycle figure is measured: the worst Woodshed Trio step ran `1,088` cycles on the host SPC700 runner against a `144,384`-cycle step (parity tier: host runner only, no emulator or hardware timing). The cycle figures on the other rows are authored estimates and the table marks them so. An earlier revision read every row from declared constants and gave `2,780 B` for Signal Voice and `8,704 B` for Pulse Deck; both were wrong.
- **10-minute seeded SPC700 verification (`#152`, `#161`):** executing the assembled `src/audio/woodshed_trio.spcasm` inside the independent Rust `Spc700Runner` across `300` bars (`1,200` beats = 10 minutes at 120 BPM) matched `WoodshedRef` on `1,200/1,200` beats with `75/75` unique four-bar bass lines (`0` repeats) and real-time S-DSP peak `26,651`.
- **Woodshed 4 MiB HiROM and 6 MiB ExHiROM dual-core replay (`build --target woodshed [--exhirom]`, `#161`):** both `4 MiB` HiROM (`1603a554866b...`, `$31`, cold bank `$C3`) and `6 MiB` ExHiROM (`acc10c5ee2e4...`, `$35`, D24, cold bank `$41`) ran identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: `20/20` consecutive beats logged (`0` dropped) while the 65816 completed `646` heavy Mode-7-safe compute rounds concurrently; verified bar-line `L` drum fill, `A` vibraphone solo call + trading-fours response, `UP` tempo shift (`120 -> 144 BPM`), `SELECT` authored-loop control toggle, and stereo peaks (`27,034` Snes9x / `27,242` Mesen-S). Blind musician and listener studies remain open under `#152` and `#161`.
- **Pulse Deck (`#13`) and Afterimage Sessions (`#52`) Wave 16A checks:** `pulse-deck --echo` verified `43` consecutive steps (`0` dropped) across bass pin + live one-bar answer + mid-bar undo with `2/2` bar-downbeat commits (`peak 12,341` Snes9x / `13,593` Mesen-S); Afterimage Sessions verified 16-bar breakdown density (`7` hits vs `13` fixed 2-bar loop control and `69` drop-return hits) and Kick-led (`8` kicks) vs Held (`0` kicks) bar 8-9 separation (`live peak 9,824` Snes9x / `10,006` Mesen-S).

### Song Writer, Read-it-back, Favorites, and Singing Telegram (#83, #42, #200, #198, #169)

Run `song-writer-check --core <libretro.so>` and `telegram-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Song Writer (`#83`), harmony cadence (`#42`), and Read-it-back live hooks (`#200`, `#97`):** `src/bench_song_writer.s` (ROM `a95bd562793e...`, Mode-7 safe, `t4s-pkg-v1` family `6` `manifest_sha256 = e3327140a0b3...` binding `test/sealed/domain-text-v1.txt`) ran identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: `4/4` Read-it-back candidate slots matched Rust scores and winning lines at T0 (`13/13` unique lines, scansion, end-rhyme, and pairwise 4-gram copying clean with planted folk-copy rejection, compiled song CRC `$1432`; the Song Writer weights are a hand-authored table with no fitting step), recorded all `16` runtime-hook Matt pose commits (`4` per case in strict `PENCIL -> MOUTH -> CROSS -> DONE` order), restored the exact rule-writer fallback line (`W_FOOTER_MD = 0`) on mid-scoring `B` cancel, and separated all `4/4` harmony-aware paired cadence cases (`E4->G4` pickup over `C/G -> G2` vs `Am7 -> A2`, rest controls -> `rest`). `song-listen-pack --out <dir>` generates 4 equal-loudness RMS-normalized 32 kHz stereo WAV clips (including a hidden duplicate control) emulator-free via `sdsp`. Blind human listening trials remain open under `#83`, `#42`, and `#200`.
- **A Good Measure opt-in Favorites Edition (`#198`):** `src/bench_measure_favs.s` (ROM `0a18bf694944...`, 32 KiB SlowROM LoROM with 8 KiB battery SRAM using `src/save_slots.inc`) verified 2-slot save (`A` + `X`), cold-boot `Y` recall matching exact CRC-16 and compiled 578 B song image, double-press `A` overwrite confirmation (first press arms without mutating SRAM, second press commits overwrite atomically), torn-write power-cut recovery to the prior journal page, writer-version `99` rejection, PC `saves export` round-trip to `slots.t4s` + `slot-01/02.mid` + `slot-01/02.wav`, and confirmed the default 256 KiB A Good Measure ROM stays strictly volatile (`$FFD6=$00, $FFD8=$00`) pending `#171`.
- **Singing Telegram first playable (`build --target singing-telegram [--exhirom]`, `#169`):** both `4 MiB` FastROM HiROM (`f7530168c2e5...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`c4bff1af904c...`, `$35`, D24, cold bank `$41`) passed `telegram-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: pad-only entry of `"SAM"` + `"NEW HOME"`, SPC700 vamp while composing 4-line verse + 12-event Option A sung phone/melody stream (`<= 4 KiB` ARAM), karaoke progression, stereo peaks `21,996` (Snes9x) / `24,005` (Mesen-S), exact matching verse CRC `$7963` across 4M and 6M, immediate silence on mid-song `B` cancel, cold-boot `X` replay without retyping from 40-byte battery SRAM, and fail-closed rejection of version-99 and 1-bit corrupt SRAM. Human recognizability and live lyric/melody model listening trials remain open under `#169`.

### On-console learners, Jackdaw, Riposte, and decision policies (#151, #159, #160, #78)

See the [offline learner receipt](playtest.md#offline-learner-receipt) to check a saved bench run.

Run `decisions-check` (wired into `ci host`) and `learners-check`, `jackdaw-check`, and `riposte-check` with `--core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **On-console Tsetlin training parity and bit-sliced Logic-Gate Network (`learners-check`, `#151`):** `src/bench_learners.s` (ROM `de295cedb52c...`, 32 KiB SlowROM LoROM with 8 KiB battery SRAM, Mode-7 safe) achieved **exact T0 training parity** across all `200` lesson events (`256/256` SRAM TA bytes, `CRC $ab8c`, `LFSR $145c`, `200/200` pre-update action trace) on **both Snes9x 1.63 and Mesen-S** under `--power-on random:1`: the host-only prequential adaptation score (predict, then learn, on events `80..119`; nothing is held out) was `37/40` vs `1/40` majority and `0/40` recency (`40/40` authored), where the lesson log cycles its four actions round-robin so the majority and recency baselines fail by construction, mid-session reversal flipped `(BELL & !RAIN)` to `RING BELL` while preserving `(BELL & RAIN) -> TILT CUP`, `SELECT` forget-me restored exact clean-slate SRAM (`ta=64`, `LFSR=$ACE1`), 4-nat personal bias clip + no-self-training guard passed, and the 64-gate bit-sliced 16-lane Logic-Gate Network matched Rust and the equivalent 256-byte ROM table `16/16` in `89` NTSC scanlines (`5.5` scanlines per 64-gate pass) vs `3` scanlines for the ROM table on both cores.
- **Jackdaw first playable (`build --target jackdaw [--exhirom]`, `#159`):** both `4 MiB` FastROM HiROM (`aa96fc709486...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`4d431516af61...`, `$35`, D24, cold bank `$41`) passed `jackdaw-check` identically on **both Snes9x 1.63 and Mesen-S**: pad-driven 200-event lesson replay (`A` praise / `B` no / `Y` unpraised whistle) reproduced exact T0 Tsetlin SRAM (`CRC $ab8c`), the `L` readable thought viewer exported `"WHEN BEL !RAI         :FETCHKEY"` (all 5 random distractors pruned), two-copy SRAM (`$B0:6000` / `$B0:7000`) survived cold reboot and Page-1 torn-write recovery to Page 0, `SELECT` forget-me restored clean-slate SRAM, and a host-only twin scored `1/4` for the best fixed action vs `4/4` for the Tsetlin machine on four contexts that appear in its own `120` training events (not held out, and not run on the cartridge). Human playtesting remains open under `#159`.
- **Riposte first playable (`build --target riposte [--exhirom]`, `#160`):** both `4 MiB` FastROM HiROM (`2235d5a3852a...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`deb0ce9c8196...`, `$35`, D24, cold bank `$41`) passed `riposte-check` identically on **both Snes9x 1.63 and Mesen-S**: matched Rust `RiposteTwin` exchange-by-exchange on both the shipped Authored Control rival (`mode 0`) and the Adaptive 8-State rival (`mode 1`), locked the visible `LOW` blade-tip tell on repeated `LOW` lunges to score ripostes, yielded cleanly to mid-bout `HIGH FEINT` reversal, persisted 64-byte CRC-16 rival memory (`$4cd4`) across cold reboot with `L` reset, and passed an exhaustive exploit search on the host twin only, not on the cartridge (`0/9` constant open-loop wins vs `5/9` against Authored control; tell-reading counter-player wins). Human held-out bouts and blind preference trials remain open under `#160`.
- **Unified decision-policy benchmark (`decisions-check`, `#78`):** verified The Vanishing Act exact 32-cell MDP (`10/32` repeat-bit disagreement cells, `9`-press shortest clean show, `0/0/0` single-bell open-loop exploit catches), packed the `780 B` (`<= 3 KiB`) Station Shift bag-of-token linear router (`t4s-pkg-v1` family `5` `pkg 0f8c813bab33...`, binding sealed `test/sealed/decisions-eval-v1.tsv`), and verified cross-game counterfactual sensitivity across Jackdaw and Riposte. The router reproduces the `10` orders it was fitted to (`80/80` actions, `150/150` non-stale outcomes). That is a fit check. It does not generalize: leave-one-order-out scores `2/10`, and on the sealed `station_desk` rows it scores `19/60` against `13/60` for an always-abstain baseline. The sealed rows were scored once for packed router `bce1b2faad81...`, and the check refuses to score a different router against them. Stale revisions are rejected by the harness commit guard (`50/50`). The router has no revision input and proposes a tool on `40/50` stale prompts. An earlier revision reported the fit as `80/80` accuracy and credited the router with the `50/50` stale rejections.

### Turn machine, Wire Format v2, tool kernels, and Agent Studio (#139, #140, #141, #138, #144, #27, #14)

Run `turn-machine-check` (wired into `ci host`) and `studio-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Turn machine and Wire v2 host checks.** The trace set contains 36 training and 14 development cases, including ten negatives. SHA-256 prefix `61608f630225` covers split, polarity, prompt, wire bytes and result. The check compares delexicalized templates, verifies protected fixture digests and checks prompts and results with the trainer's text leak guard. It rejects a planted overlap and a changed fixture. The 40 successful calls have a median 79.2% reduction in serialized bytes against ASCII call, result and reply. The earlier comparison included user prompts on only one side and undercounted framing. [Counting rules](math.md#wire-format-v2-closed-tool-kernels-turn-machine-and-agent-studio-139-140-141-138-144-27-14).
- **Wave 24 Wire v2 speaker/slot/tool 65816 parity (`#140`), frozen 19-tool trace injection audit (`#138`), and sealed turn transcripts (`#139`):** wired into `turn-machine-check` (`ci host`; parity tier: host + Rust 65816 core `cpu::Cpu`, not dual-core Snes9x/Mesen-S or physical hardware):
  - **Wire v2 full frame codec and 65816 validator (`#140`):** `tool_wire::encode_wire_frame` / `decode_wire_frame` round-trip all `3` speakers (`Usr`, `Sys`, `Ast`), all `14` typed slots (`N1..N4`, `W1..W4`, `R1..R2`, `C1`, `F1..F3`), and all `19` closed tools (`10..=28`) across `114` host tool combinations while rejecting `1,730` negative cases including all `214` unassigned/reserved byte IDs (`9`, `29..=31`, `46..=255`), every truncation prefix, surplus/missing/wrong-kind arguments, and oversize packets before dispatch. Native 65816 `src/bench_wire_v2.s` (ROM `92f78be650a7...`, 32 KiB SlowROM LoROM, Mode-7 safe, `sfc::preflight` clean) matched Rust on `110/110` cases (`47` valid, `63` rejected, `0` decode differences, stack canary `$AC35` intact) on the Rust 65816 core. Dual-core emulator replay and X3 student training remain open under `#140`.
  - **Frozen 19-tool split and wrong-argument injection (`#138`):** exercises all `19` closed tools across template-disjoint `train` (`19` positives, SHA-256 prefix `33d3ac491cc3`), `dev` (`19` positives, SHA-256 prefix `1881f71ba3b3`), and `negative` (`12` controls, SHA-256 prefix `8ad303891273`) splits checked against `test/sealed-manifest.tsv`. All `38/38` positives replay identically with wire round-trip; `38/38` domain-invalid injections are rejected with zero state change; `38/38` valid-but-mutated argument injections are caught by the trace oracle with `0` wrong writes across every tool.
  - **Frozen turn transcripts (`#139`):** replays `17` sequential scenarios (SHA-256 prefix `8b58316e0824`) covering pure, read, session RNG/timer, `B`-cancel interruption, unconfirmed `ConfirmPersist` refusal, out-of-catalog/ambiguous/domain-error refusals, CHECK fallback rollback, cancel-then-resume commit, duplicate-sequence resume rejection, multi-turn note carry-over, and explicit controller-selected tool controls (`ListAdd`), matching every emitted `TurnEvent`, canonical `AssistantState::state_digest`, mutation flag, and reply, and catching `3/3` planted event, digest, and mutation-flag divergences. Live model dispatch and dual-core transcript replay remain open under `#139`.
- **Routing fixture.** Including `SUBTRACT 12 FROM 30`, the rules, a hand-written keyword table and the hybrid score 8/14, 10/14 and 14/14 respectively. Nothing is fitted, and the keyword table contains paraphrase and negative words from this same fixture, so the scores are not a measure of generalisation. An earlier revision called the table a small intent classifier. False calls on six negative controls are 0, 1 and 0. A failed reply guard discards staged mutations. The 200-point shortcut exercise uses constructed margins and winners. It tests routing logic. It cannot establish model agreement, X3 training gains or sealed X4 performance.
- **Native 65816 Pure-Tool & LFSR Dice kernels (`src/bench_tool_kernels.s`, `#141`):** ROM `5ea1dfb7dcc1...` (32 KiB SlowROM LoROM, Mode-7 safe) matched Rust bit for bit at T0 across all `16/16` vectors (`add`, `sub`, `mul`, `div`, `conv_m_cm`, and unbiased LFSR `$B400` `dice` including `#188` witnesses `2d6/$0001 -> 12/$5A00`, `3d20/$ACE1 -> 24/$389C`, rejected draw `$97FF -> $FFFF`, and `5` invalid boundary/zero-div/zero-rng traps) on **both Snes9x 1.63 and Mesen-S**.
- **Super Agent Studio (`build --target agent-studio`, `examples/agent_studio/studio.s`, `#14`):** ROM `74916d1a00bc...` (32 KiB SlowROM LoROM) passed `studio-check` identically on **both Snes9x 1.63 and Mesen-S**: exercised all `4` tabs (`SCENE`, `SKILLS`, `CONTEXT`, `BENCH`), verified grounded Notice Board lore lookup (`SRC 1`), missing-source refusal, `B` cancel, identical grounding and safety under `MODEL OFF` (`SELECT`), legal `CALC_MUL(37, 12) = 444`, `3/3` fail-closed rejections of missing-source / out-of-catalog / `SRAM_WRITE` calls, `60/256` context tracking, and 256-MAC Wave 1 per-MAC benchmark (exact sum `14,224`, emulator scanlines `PPU $211B = 75`, `S-CPU $4202 = 80`, software shift-add `= 132`, matching identically across Snes9x 1.63 and Mesen-S; emulator results, not physical hardware).

### Offline fact cards, Lantern Quiz, and Copy Desk (#146, #162, #170)

Run `cards` (wired into `ci host`) and `fact-cards-check`, `quiz-check`, and `copydesk-check` with `--core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Offline ROM fact cards, 8-bit BM25, and Fact Guard (`cards`, `fact-cards-check`, `#146`):** `src/bench_fact_cards.s` (ROM `8d19ffc75399...`, 256 KiB SlowROM LoROM, Mode-7 safe) verified all `128` CC0-1.0 cards (118 IUPAC elements + 10 stable geography/astronomy cards, snapshot `2026-12-15`, volatile relations rejected) and matched Rust bit for bit at T0 across `12/12` native 65816 BM25 + Fact Guard queries on **both Snes9x 1.63 and Mesen-S** under `--power-on random:1`: an authored 20-question fixture went from `50%` (raw) to `100%` (expanded 8-bit int, matching exact f64 BM25 at `100%` with `0` pt loss). Its ten expanded questions reuse the expansion terms indexed for their own cards, so the lift is by construction and this is not the playbook E4. X7 abstained `10/10` out-of-store and ambiguous `"MERCURY"` homonym queries, disambiguated `"MERCURY QUICKSILVER LIQUID"` (element 80) vs `"MERCURY INNERMOST PLANET"` (orbit 88), stamped `0/5` counterfactual swapped falsehoods, and reported `text = 3,339 B`, `dir = 4,096 B`, `postings = 598 B`, `guard = 512 B`, and `workspace = 256 B` (the workspace figure is `2 B` per card by arithmetic, not a measurement).
- **Lantern Quiz first playable (`build --target lantern-quiz [--exhirom]`, `quiz-check`, `#162`):** both `4 MiB` FastROM HiROM (`4c43d4aafb42...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`3c558307181d...`, `$35`, D24, cold bank `$41`) passed `quiz-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: audited all `16/16` questions against the shared `#146` deck (with planted false-card rejection tested), ran a full 2-player 8-question parlor round (`MODEL OFF` default), accepted equivalent answers (`AU`, `AG`, `CU`), verified native 65816 `L` Fact-Card Challenge (`CHECKED = 1`), verified non-repeating `START` rematch onto disjoint slice `8..15`, and verified battery SRAM persistence (`CRC $787a`) across cold reboot. Human parlor playtesting remains open under `#162`.
- **Copy Desk first playable (`build --target copy-desk [--exhirom]`, `copydesk-check`, `#170`):** both `4 MiB` FastROM HiROM (`26e3155e1a6a...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`77fbe58fd1e3...`, `$35`, D24, cold bank `$41`) passed `copydesk-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: audited all `20/20` wire items against the shared `#146` deck so zero true items are marked false (planted mis-label rejected), verified live `X` Clippings File verdicts (`CARD SUPPORTS` on item 0 and `CARD CONTRADICTS` on item 1), played a full 20-item shift exercising all 4 confusion cells (`caught`, `false_strike`, `missed`, `clean_pass`) exact against Rust `CopyDeskRef`, printed the Morning Edition (`START`, `SRAM CRC $a7b6`), reloaded career stats across cold reboot, and verified clean `L` career reset. Human playtesting remains open under `#170`.

### Quill keyboard, typing overlap, three-thread Chat, and Harbor Almanac (#148, #147, #205, #157)

Run `typing-sim` and `overlap-check` (wired into `ci host`) and `quill-check` and `almanac-check` with `--core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Quill predictive keyboard and `typing-sim` (`#148`):** `typing-sim` is a host simulation. It scores the `100` words of the `24` authored phrases that the cartridge lexicon and its bigram hints were written from, so the phrases are not held out (`A: grid = 21.56`, `B: ambig8 = 5.06`, `C: quill_cold = 1.67`, `C: quill_return = 1.59`, `D: stems = 1.69` presses/word; `92.3%` savings vs Grid >= `30%` gate; `H = 5.40` bits/word; Forget Me restores exact cold count). The returning-owner predictor adapts on phrases `0..12` and is scored on all `24`: on the `12` adapted-on phrases it moves `1.45 -> 1.24` presses/word, and on the other `12` (`6` of them verbatim repeats) it moves `1.93 -> 2.02`, which is worse. The cartridge packs `32` words in `512 B` of ROM. `1,062 B` ROM + `2,048 B` SRAM is a host estimate for the `72`-word host predictor and is not a cartridge size. An earlier revision called these phrases held-out and printed the host estimate as the predictor size. Native 65816 `src/bench_quill.s` (ROM `074f93e99782...`, 32 KiB SlowROM LoROM + 8 KiB SRAM, Mode-7 safe) verified draft `"SIX TIMES NINE GOLD "`, single-press `L` undo, battery SRAM owner personalization (`CRC $b673`) reducing returning-owner `GOLD` entry from `3` presses to `1` press on cold reboot (the check asserts the draft and the press counter on the core in both sessions, so the cold and returning counts are emulator results and not only host reference counts), and `SELECT` `"FORGET ME"` clean wipe identically on **both Snes9x 1.63 and Mesen-S**. Human 50-word timed trials remain open under `#148`.
- **Typing overlap X8, Peek, IdleQueue, speculative guard, and `memo` (`overlap-check`, `#147`):** evaluated the 6-cell X8 cost model (`6 WPM / 4 s`: `73.5%` hidden [`45.3 s -> 12.0 s`]; `12 WPM / 10 s`: `19.1%` hidden) and piece-vs-word cost comparison at `6 WPM`. Those timings are closed-form arithmetic over six authored queries with an assumed two tokens per word and assumed `4`, `7` and `10` second steps (no typing trace or console timing, so no parity tier). On the seeded integer ternary recurrent reference (`d=96`, 2L; no trained Harbor-2 quality claimed), verified all `4/4` Dec 23 typing-trace families (word-boundary pauses, partial-word edits, multi-word backspace rollback through `SnapshotRing`, and explicit cancel after visible preview) for exact token, `RecurrentState` CRC, and `lfsr16` sampler parity independent of pacing with `0` pre-submit leaks into the committed user log and separate reporting of cached preview, first stable useful content, full reply, and abandoned compute steps. Also verified integer legal-action `Peek` (`<= 0.2%` of flagship active weights), `5/5` priority `IdleQueue` scheduling, speculative execution of pure `6 * 9 = 54` and read-only `#146` card `#78` preview with `0/2` side effects speculated (`Dice` and `NoteSave` blocked), `8/8` integer-reference-generated persona `memo` entries (`27 B` exact 9-bit `tok512` payloads = `256 B` ROM) with diagnostic token-for-token recompute (+ planted 1-bit mismatch failure), session-memo full-identity gating (+ planted CRC-16 collision rejection), and original 65816 bench `src/bench_overlap_memo.s` (ROM `aa8889a5676b...`, 32 KiB SlowROM LoROM, Mode-7 safe, `14,499` instructions in `cpu::Cpu`, parity tier: T0 host-65816, `24 x 9-bit` unpack `CRC $4716`, session-memo CRC-16 collision/stale-model/nonzero-temp rejection, `IdleQueue`, and speculative cancel). X8 Part 2 GPU training and dual-core libretro live-turn timing on trained weights remain open under `#147`.
- **Harbor Almanac and Three-Thread T4S Chat (`build --target harbor-almanac [--exhirom]`, `almanac-check`, `#205`, `#157`):** both `4 MiB` FastROM HiROM (`d96a53ae6201...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`e772d4ff6727...`, `$35`, D24, cold bank `$41`) passed `almanac-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: exercised independent threads `Rune #1`, `Mara`, and `Rune #2` (same speaker, isolated history), verified `SIX TIMES NINE = 54`, unsent `DOUBLE THAT` + trimmed caret preservation across switches, Mara `ASK_CLARIFY` + `HALF OF SEVEN = 3 rem 1`, Rune #1 follow-up `DOUBLE THAT = 108`, explicit `A`-confirmed note save (`MISO -> MILO`), zero cross-thread leakage into `Rune #2`, explicit snapshot sharing (`MILO`) surviving private `KAI` update without altering either calculator, native `#146` `GOLD` card (`CHECKED = 1`) and the scripted `ATLANTIS` slip (asserted on the core: `last_src = REFUSE_OOS`, `last_card_id = $FF`, `CHECKED = 0`; an earlier revision printed this refusal without asserting it) under `MODEL OFF`, Tray `$1701` CRC-16 battery SRAM (`$6a40`) cold-boot resume, isolated single-thread `X + A` clear, and 1-bit corrupt SRAM fail-closed rejection. Live trained model generation and week-long human trials remain open under `#205` and `#157`.

### Context policy, 512-position SRAM lane, and Super Midnight Desk (#18, #24, #25, #26, #1, #6)

Run `context-policy-check` / `eval-ledger` (wired into `ci host`) and `terminal512-check` and `desk-check` with `--core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Host context check.** Five mutations exercise the proposed prefix binding (token edit, model, tokenizer, quantization rule and scene). The three branches run the five-layer integer reference with reproducible synthetic weights. A cold prefix evaluates 16 positions. A live session retains KV and logits, so it evaluates zero additional prefix positions. After clearing KV, an A22S save supplies 16 IDs to evaluate again. All three must match on the first 512 logits, 32 greedy continuations and 16,320 active KV bytes. A flipped saved ID must fail the checksum. See [fixed scene prefix replay](#fixed-scene-prefix-replay) for the separate stock cartridge evidence.
- **Route after a scene change.** The host writes two generations to the session journal. The second replaces West Pier with East Pier. The fixture represents each ASCII byte as one ID. Recent-only and four-sink histories retain conflicting directions and lose the bell clue. With the protected card and scene lookup, only East Pier and the bell survive. Estimated reload work is 232, 228 and 204 positions respectively, assuming each immutable prefix is available. The earlier estimate of 40 omitted 164 history positions.
- **Windows.** The host exercises 60 eviction boundaries across five widths and zero or four sinks. The eight static rows check fixture arithmetic only. Neither CLI alias loads the 300-story corpus or computes bits per byte. See [the separate Qwen study](qwen-study.md) for measured loss.
- **Optional 512-position 64 KiB SRAM terminal lane (`terminal512-check`, `#1`):** `src/bench_terminal_512.s` (ROM `7f197a41ae5e...`, 4 MiB FastROM HiROM `$31` with `$FFD8 = $06` 64 KiB SRAM, Mode-7 safe, zero HDMA) wrote and verified all `512/512` x `340 B` = `174,080 B` slots across `$7E[144]`, `$7F[192]`, `$B0-$B6[7 x 24]`, and `$B7[8]` (digest `$c3f7`, untouched `$7E:3FFE == $5A22`, stack canary `$AC35`, clean 256 & 512 `CTX_FULL` boundaries, and `5,472 B` untouched `$FF` free save SRAM tail in bank `$B7`) identically on **both Snes9x 1.63 and Mesen-S** under `--power-on random:1`. Full 5-layer inference across the 512-position lane remains open under `#1`.
- **Super Midnight Desk (`build --target midnight-desk`, `desk-check`, `#6`):** `examples/midnight_desk/desk.s` (ROM `d76474ce3c1e...`, 32 KiB SlowROM LoROM + 8 KiB SRAM, Mode-7 safe) runs scripted menu topics and a position budget counter; no model runs. The check verified the scripted branches for revised caller weather (`RAIN -> FOG CLEARED`), the same-name distractor topic (`EAST PIER CAFE`, a fixed branch that never writes the weather field, so it does not measure distractor immunity), the `[AUTH]` outside-character refusal topic, `B`-cancel state preservation, the budget counter reaching `256/256` and setting `CTX_FULL` with canaries intact, cold-boot battery SRAM restoration of all `12/12` persona token IDs + revised weather (`CRC $d7a8`), and fail-closed rejection of a valid-CRC cross-build stale snapshot (`W_STALE_REJ = 1`) identically on **both Snes9x 1.63 and Mesen-S** under `--power-on random:1`. Live model dialogue generation and human playtesting remain open under `#6`.

### Assistant recipes, recurrent-state SRAM, and Morning Ferry (#142, #143, #145, #76, #149, #150, #90, #158)

Run `recipes-check` and `recurrent-runtime-check` (both wired into `ci host`) and `morning-ferry-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Promotion gate fixtures and card guard (`recipes-check`):** no trained model result is recorded here. The check runs the E1, E2, E3, E5 and dense-letter promotion rules on `19` planted fixtures and confirms each rule accepts or rejects as planted. The card guard returns the stored fact for `16/16` paired questions on the real card index. That is a lookup check with a Wilson 95% lower bound of about `0.806`, not model accuracy. The 4M and 6M byte ledgers are planning estimates. An earlier revision of this line reported fixture constants (`-65%`, `91%`, `96.9%`, `60/60`, `18/20`) as results. They were never measured and are withdrawn.
- **Recurrent-state runtime (`recurrent-runtime-check`, `#145`):** host integer reference (`d=96`, 2L seeded ternary recurrent model; no trained Harbor-2 quality claimed) plus original 65816 bench `src/bench_recurrent_runtime.s` (ROM `82b82800627b...`, 32 KiB SlowROM LoROM, Mode-7 safe, `190,194` instructions in `cpu::Cpu`, parity tier: T0 host-65816). Verified bit-exact `16/16` greedy continuation parity from a digest-bound folded `RSTA` ROM anchor vs cold prompt prefill (`6/6` planted stale/corrupt bindings rejected), 4-slot WRAM snapshot ring wraparound and double-undo `16/16` parity, two-copy `T4RJ` SRAM journal recovery across all `155/155` host byte cuts and `65/65` 65816 byte cuts (`$FFFF -> $0000` RFC-1982 wraparound, `8/8` LFSR random-field resets, lagging/corrupt `T4SS` snapshot cache fallback to journal replay), `10/10` replay-record invariants of `capacity-math.md` section 10.3 (+ `10/10` planted negative controls), X5 `6/6` turns exact on the seeded integer reference, X6 `32/32` exact slot/versioned-note recall at distances `1..=8` + `4/4` across ROM re-anchor with `0` invented facts (notes survive simulated model digest upgrade while snapshots void), and WRAM/32 KiB SRAM budgets (`ref-d96-2L` `773 B`, `compact-d96-1L-comparator` `389 B`, `flagship-d160-8L` `5,836 B` `[estimate]` fitting `4` snapshots / `2` two-copy sessions in 32 KiB). Trained weights and dual-core libretro live-turn timing remain open under `#145`.
- **Morning Ferry** runs on 4 MiB HiROM (`149af5e70542`) and 6 MiB ExHiROM (`b42d597db8d4`). With `--power-on random:1`, both Snes9x and Mesen-S reproduced 120 fixture IDs across eight boots (state CRC $72B4, journal $C31D). Both checked pause, undo, six authored letters, wraparound, eight malformed records and eight field cuts.
- Each map also reuses two already populated pages for 32 to 48 and 48 to 64 tokens. A diagnostic build records offset and actual SRAM readback after each store. The final battery must match ordinary play. Reconstruct all 167 prefixes per overwrite, including no writes and the completed record. Adjacent identical images share a boot. Each map took 114 distinct cold trials covering 334 boundaries. Check the restored epoch and the next batch against Rust. These are byte-boundary simulations in emulators. Physical battery tests, a trained writer and a seven-night human trial remain open.
- Use `build --target morning-ferry [--exhirom]`. Up and Down choose a sender. Left and Right switch between Milo and the east pier. A opens the letter. Select switches to the recurrence test. Start advances one checkpoint, A runs to the end, B pauses and L steps back up to four times in WRAM. Add `--capture <new.png>` to the check for a native-size letter.

### Night School, Fair Copy, Night Line, and The Sealed Storybook (#163, #164, #166, #167)

Run `school-check`, `faircopy-check`, `nightline-check`, and `storybook-check` with `--core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Night School (`build --target night-school [--exhirom]`, `school-check`, `#163`):** both `4 MiB` FastROM HiROM (`78b10c90e2cd...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`c7bdeb7762d5...`, `$35`, D24, cold bank `$41`) passed `school-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: ran a host deck table lint on all `16/16` Kana card hints (each hint string must equal `SLOT:` plus the same row's romaji; the hint strings are not packed into the ROM, so this says nothing about cartridge output; planted out-of-slot string rejection tested), verified `MODEL OFF` two-day study sessions matching Rust `LeitnerRef` on all `48` schedule/confusion bytes (`CRC $5b49`), card-slot hint opening on misses, cold-boot two-copy SRAM persistence, and torn Page B -> Page A fallback recovery. Human retention studies remain open under `#163`.
- **Fair Copy (`build --target fair-copy [--exhirom]`, `faircopy-check`, `#164`):** both `4 MiB` FastROM HiROM (`6eef4d050f86...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`562d318a3087...`, `$35`, D24, cold bank `$41`) passed `faircopy-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: verified `MODEL OFF` pad-only drafting, opt-in ROM rhyme chips (`3` accepted, `1` rejected without auto-insert), explicit `L` before/after diff rewrite (`A` accept), CRC-16 battery SRAM save (`$5978`) surviving cold reboot, and exact plain-text PC export (`"HARBOR LAMP LIGHT NIGHT SHORE MORE RAIN LANE"`). Human drafting trials remain open under `#164`.
- **Night Line (`build --target night-line [--exhirom]`, `nightline-check`, `#166`):** both `4 MiB` FastROM HiROM (`fc288ade4950...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`f1535cb7a620...`, `$35`, D24, cold bank `$41`) passed `nightline-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: verified `#77` build-time lexicon coverage (`27/31 = 87.1% >= 75%`), pad dialing of `100` Speaking Clock (`CRC $a5ac`, audible SPC700 Option A Formant Voice peaks `21,994` Snes9x / `23,023` Mesen-S) and `204` Harbor Baker (`CRC $29ba`), immediate silence on mid-call `B` hang-up (`$FE`), cold-boot `X` battery SRAM redial without re-dialing, `SELECT` captions-only mute toggle (`$FD`), safe `999` Operator fallback, and fail-closed rejection of bad-version and 1-bit corrupt SRAM. Human audio listening trials remain open under `#166`.
- **The Sealed Storybook (`build --target sealed-storybook [--exhirom]`, `storybook-check`, `#167`):** both `4 MiB` FastROM HiROM (`67af33b73d90...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`cb268b42d287...`, `$35`, D24, cold bank `$41`) passed `storybook-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: verified instant ROM-memoized pages for all `4` books, `Y` Proof View + live 65816 `A` recomputation matching all `16/16` tokens on each of the four books (`Book 0 CRC $e7c9`, `Book 1 CRC $49e9`; Books 2 and 3 are opened and sealed from a fresh battery with seal mask `$0c`, where an earlier revision never opened Book 3) to stamp `WAX SEAL` in two-copy battery SRAM (`Page A` + `Page B`, torn Page B -> Page A fallback exact), and verified the planted 1-bit ROM memo mismatch negative control on Book 2 token `#7` reporting `CRACKED SEAL` at exact `W_CRACK_POS = 7` with seal bit held at `0`. Live neural model memoization and human playtesting remain open under `#167`.

### Wait Companion kit, Signal Watch genre, and Notice Board regeneration (#15, #3, #20, #97)

Run `kit-companion-check --core <libretro.so>` and `maker-wave19-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Reusable Wait Companion + relocatable direct-page DMA kit (`kit-companion-check`, `#97`, `#15`):** `src/bench_wait_companion.s` (`OFF: a42c42a2931d...`, `ON: ab99f9d3cd85...`, 32 KiB SlowROM LoROM, relocated `D = $1200`, Mode-7 safe) ran identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: exact T2 token parity (`CRC $8318`, `8/8` concurrent VBlank DMA fragments), all `10/10` companion poses (`$03ff`: `IDLE`, `L1..L5`, `SAMPLE`, `COMMIT`, `L` `POKE`, `B` `CANCEL`), `63` companion VBlank OAM+BG3 DMAs, measured VBlank NMI scanline peak `0` (`OFF`) vs `4` (`ON`) scanlines, `56` (`OFF`) vs `56` (`ON`) frames (`0` extra frames), and live Turn 2 `B`-cancel returning `0` stale fragment bytes while preserving Turn 1 intact.
- **Game Maker second genre and Notice Board regeneration (`maker-wave19-check`, `#20`, `#3`):** `game-maker scaffold --genre signal-watch` + `game-maker verify` built and verified standalone edited Signal Watch (`a9382ef3270d...`, `"PRESSURE FELL AT DAWN"`, `CRC $7b91`) across all `4/4` evidence states (`0..2 -> HOLD CLEAR`, `3 -> SOUND WARNING`), live `B`-cancel (`stale = 0`) + `X` forecast resume, and cold battery SRAM reload (`visits = 2`), and verified edited Notice Board (`f5cbb998cd53...`, `"BRASS HANDLE BY THE STOVE."`) deterministic regeneration across all `12` evidence/posting graph edges and `31` mixed pad checkpoints identically on **both Snes9x 1.63 and Mesen-S**. Independent second-author usability trials remain open under `#20`.

### The Bell Below and Wave 19B catalog second-visit audit (#222, #2, #4, #9, #10, #11)

Run `bell-below-check --core <libretro.so>` and `catalog-wave19-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **The Bell Below first playable (`build --target bell-below`, `bell-below-check`, `#222`):** `examples/bell_below/bell.s` (ROM `6b3a8bcf4d7e...`, 32 KiB SlowROM LoROM + 8 KiB battery SRAM, Mode 1 layered town + BG3 text/pad keyboard, Mode-7 safe) passed `bell-below-check` identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: validated `t4s-pkg-v1` family `5` (`pkg f95fdb7969f8...`, the same manifest `publish-dryrun` stages), the integer juxtaposition classifier fits its `6/6` authored pairs and classifies `2/2` unseen pairings, too few to estimate generalization (an earlier revision called the fitted pairs held-out and reported `8/8` against a keyword rule; that claim is withdrawn), drove the full playthrough strictly through rendered RGB frames with zero WRAM state oracle (discovering all 3 clues `LEDGER`, `KEY`, `BELL` and hidden verb `PAIR`, switching `L`/`R` town focus, verifying `SELECT` `MODEL OFF` authored fallback, proving native 65816 T0 exact `score = 18 / margin = 19` on `PAIR LEDGER + BELL -> UNLOCK_SEAL`), persisted battery SRAM across cold boot into two distinct return skies (`[49, 56, 82]` / `[115, 105, 82]` / `[32, 32, 57]` on Mesen-S; `[49, 57, 82]` / `[115, 107, 82]` / `[33, 33, 57]` on Snes9x), and confirmed SPC700 bell motifs (`seal zc = 72 < open = 105 < dawn = 209`) plus instant `B`-mute silence. Human playtesting remains open under `#222`.
- **Catalog replay.** The earlier catalog command booted three cartridges for 20 fields and dry-built Night Bus. It could not establish those second visits. It now runs the bilingual Midnight battery replay, Museum case-file recovery, Club set-list recovery and TURTLE journal recovery. Night Bus exercises track changes and stop, including audio silence. A full Nowhere AM broadcast, log and live voice still need independent verification under #11.

### Low Water Village

`build --target low-water` produces a 32 KiB LoROM (`9dc7ebb30d8c`) with 2 KiB SRAM. Use `rom-check build/low-water.sfc --low-water` and `low-water-check --core <libretro.so> [--capture <new.png>]`. Both CI core jobs run the latter through `catalog-wave19-check`.

The [year path](math.md#low-water-village-10) has 31 states. The harness reaches each through the native controller and a cold start from its parent. For each state, visit five stops and read the season, ledger and both lines from the pixels. Check the latest landscape and the inn's spring memory independently. Hash all 155 pictures in path order, west to east, by concatenating their individual SHA-256 digests after reducing each RGB channel to five bits. Both Snes9x and Mesen-S returned `e75774e8e1d7dd7a46f8fefcae39a698c7de32329dc9b989770b85e0612efc15`.

Thirty appends plus one confirmed new year at serial wrap each have nine SRAM stores. A diagnostic build reads back every byte and is compared with the normal cartridge. Reboot the normal image before and after each successive write for 310 total boundaries. Check the complete old state until the marker, then the new one. Also check Y cancellation, CRC damage and three impossible histories with otherwise valid checksums. All these checks cover the authored game. Physical cuts, generated rumors and player recall remain open.

### Route Finder, Idea Machine pitch critic, and Bindery (#70, #69, #79, #165)

Run `route-finder-check --core <libretro.so>`, `idea-machine-check --core <libretro.so>`, and `bindery-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Route Finder (`route-finder`, `route-finder-check`, `#70`, [docs/route-finder.md](route-finder.md)):** strictly screen-only RGB555 save-state BFS + frame-by-frame TAS optimizer + fresh cold-boot replay (zero WRAM oracle, loopback-only local planner guard verified fail-closed) passed identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: baseline Notice Board (`0ed17bd38a60...`) shortened `60 -> 13` frames (`5` actions, `46` explored states, `TOOL-ASSISTED`), held-out relocated Notice Board (`7d133fd33cf4...`, opening moved to Mira) discovered a distinct `6`-action route and shortened `72 -> 15` frames (`TOOL-ASSISTED`), and Super Midnight Signal EN (`57656cdca0da...`) shortened `49 -> 12` frames (`3` actions, `6` explored states, `TOOL-ASSISTED`).
- **Idea Machine and Pitch Coherence Critic (`build --target idea-machine`, `idea-machine-check`, `#69`, `#79`, [docs/idea-machine.md](idea-machine.md)):** `examples/idea_machine/idea.s` (ROM `7fcdd5715106...`, 32 KiB SlowROM LoROM + 8 KiB `T4S Slot v1` battery SRAM, Mode-7 safe) passed identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: validated `t4s-pkg-v1` family `3` `Critic` (`pkg c0cd9c50a4a7...`, the same manifest `publish-dryrun` stages), the `PLAN -> CRITIQUE -> REVISE` search raised the critic's own score on `32/32` probe seeds (own-score mean `14.7 -> 72.4`). The critic is an authored table and the search maximizes it, so this is an objective check and not a quality measure. Structural checks that the critic does not score: `32/32` revised pitches are legal with an exact `IP1` round trip, the revised set has `16/32` distinct pitches against `21/32` distinct drafts (the search narrows variety), and hook text survives the game-maker scaffold on `30/32` revised and `30/32` drafts. Also verified: native 65816 matched Rust bit for bit at T0 across `Y` cycle browsing and live Round 1 `B`-cancel, the console-drawn `21x21` RGB hand-off matrix decoded byte for byte equal to the `T4S Slot v1` `ItemType::IdeaPitch` `.srm` record (`IP1-49500102050303023d0418f6`), and `game-maker new --from-idea` + `game-maker verify` built and verified a standalone `signal-watch` cartridge end to end. Blind human pitch ranking remains open under `#69` and `#79`.
- **Bindery sound-novel maker (`build --target bindery [--exhirom]`, `bindery-check`, `#165`):** both `4 MiB` FastROM HiROM (`d611706cb41b...`, `$31`, cold bank `$C3`) and `6 MiB` FastROM ExHiROM (`a32833ca7c54...`, `$35`, D24, cold bank `$41`) passed identically under `--power-on random:1` on **both Snes9x 1.63 and Mesen-S**: verified 5-scene outline edits with live `#73` planner backdrop lookup and Quill hand-typed text, proved native 65816 Proof Checker rejects all `3/3` planted faults (`ERR_UNREACHABLE = 1`, `ERR_NO_ENDING = 2`, `ERR_BAD_FLAG = 3`) without touching SRAM, completed Play Mode through flag-gated branching to authored ending Scene `4`, verified interrupted-bind torn Page B -> Page A fallback recovery, reconstructed all 5 scenes identically from `.srm`, and ran `game-maker new --from-save` + `game-maker verify` end to end. Authoring usability trials and 10 shipped novels remain open under `#165`.

### Extended SNES preflight and 3-way 65816 cross-check (#16, #17)

Run `preflight-check` (wired into `ci host`) and `cpu-audit-check --core <libretro.so>` on Snes9x and Mesen-S (wired into both CI core jobs, zero weight files required; parity tier: emulator, not hardware):

- **Extended SNES preflight (`preflight-check`, `#16`):** verified real ROM builds pass while all `5/5` recomputed-checksum planted failing twins are rejected fail-closed with exact bank/address evidence and zero ROM execution: LoROM `< 2 MiB` 64 KiB SRAM aliasing (`$00:FFD8`), far-bank out-of-bounds `LDA f:$C40000`, static D3 HDMA `BBAD0 = $1B` (`$211B`) + `HDMAEN = $01`, weight column straddling `$81:FF80`, and LoROM header/vector overlap (`$00:FF00`).
- **3-way 65816 hardware/instruction cross-check (`cpu-audit-check`, `#17`):** `src/bench_cpu_audit.s` (ROM `76d6eb7685c1...`, 32 KiB SlowROM LoROM) produced `0/32` byte disagreements (`CRC $e9f7`) across analytical expectations, Rust `cpu::Cpu`, **Snes9x 1.63**, and **Mesen-S** under `--power-on random:1` across width switching, hidden `B` preservation, relocated direct page `LDA/STA [dp],Y`, `BIT #imm` flag preservation, PPU 16x8 signed multiply, S-CPU 8x8 multiply and 16/8 divide including divide-by-zero, `$7E/$00` WRAM mirroring, and the native 65816 parent-escape byte scanner. A planted 1-bit divergence was rejected fail-closed, and the `-D PAD_TIMING_BENCH` VBlank auto-joypad phase latched fresh consecutive pad states `$0080 -> $0040` at `22` NMIs identically on both cores.

### Asset rights gate, model cards, and publication dry run (#49, #153)

Run `rights-check`, `model-card --profile bell-below-v1|idea-critic-v1|harbor-3.5m-pre1`, and `publish-dryrun` (both `rights-check` and `publish-dryrun` are wired into `ci host`, zero network calls and zero uploads):

- **Digest-verified asset rights gate (`rights-check`, `#49`):** verified all `804` tracked/visible files contain `0` forbidden binaries (`.bin`, `.pt`, `.gguf`, `.sfc`, `.smc`, `.rom`, `.py`), verified exact SHA-256 inventories across `69` `docs/screens/*.png` captures, `20` `docs/audio/*.wav` recordings, and all `43/43` tracked datasets/fixtures in `test/sealed-manifest.tsv` (streaming raw bytes only into SHA-256 without inspecting sealed item text), verified `LICENSE` (Apache-2.0) and the `README.md` independent-homebrew notice (zero `5a22lm` remnants), and rejected all `6/6` planted violation controls in scratch (unlisted dummy asset, stray `.sfc`/`.bin` release attachments, NC/ND/GPL/JSUT/Llama/unknown licenses, share-alike source without `#171`, stale `5a22lm` disclaimer, and missing independent-homebrew notice).
- **Model cards and publication dry-run validator (`model-card`, `publish-dryrun`, `#153`):** rendered hygiene-clean model cards whose metrics come from the modules' evaluators (Bell Below `2/2` unseen pairings, Wilson 95% `[0.342, 1.000]`; the pitch critic lists its objective and structural checks with no accuracy claim), `#49` rights tables, honest limits, and explicit pending fields for `bell-below-v1`, `idea-critic-v1`, and the `harbor-3.5m-pre1` host experiment (`7` missing local-run/parity/`#171` fields explicitly listed); staged and verified complete local `t4s-pkg-v1` candidate repositories for `bell-below-v1` (`9` files, `pkg f95fdb7969f8...`) and `idea-critic-v1` (`11` files, `pkg c0cd9c50a4a7...`), each written by the game module's own package writer so the staged manifest cannot drift from the checked one; and confirmed all `5/5` planted negative controls fail closed (share-alike `harbor-3.5m-pre1` blocked pending `#171` and refused by the host-only gate too until its corpus digests are supplied, leaked `.sfc` ROM, leaked sealed dataset D21, disallowed Llama/CC-BY-NC teacher, and 1-bit tampered tensor digest). Public uploads remain manual owner-approved actions gated on `#49` and `#171`.

### Wave 21 full-tree bug hunt, Rust security hardening, and extended playtest kit

- **Wave 21A 65816/SPC700 bug hunt and hardware init hardening (PR `#248`):** audited all 43 Wave 14-20 assembly and SPC700 sources and fixed 32 files (56/56 dual-core Snes9x + Mesen-S checks and 3/3 CI jobs green): eliminated `.a8/.i16` `txa/xba` `$2143` high-byte drops in Woodshed, Singing Telegram, Night Line, and Signal Voice; removed premature `<64`-cycle `KOFF=$00` clears in `src/audio/formant_voice.spcasm`; fixed `OBJSEL` VRAM collision and 16x16 OAM stride in `wait_companion.inc` / `watch.s`; fixed `bench_measure_favs.s` atomic alternating-page SRAM commit; added `MAX_MORAE = 31` cap in `bench_speech_ja.s` and `>= 384`-clock `HVBJOY` delay in `bench_planner.s`; hardened real-hardware PPU/joypad resets (`BG*HOFS`/`VOFS`, `BGMODE`/`TM`/`TS`, `HDMAEN`, `DP_LAST_PAD`); and refined controller/HUD ergonomics across 12 playable titles.
- **Wave 21B Rust security, `SealedBinding` parity, `--force`, and strict Rust 1.96 clippy (PR `#249`):** unified `bell_below.rs` and `idea_machine.rs` `SealedBinding` digests with `test/sealed-manifest.tsv` and `publish-dryrun` with a locking unit test; hardened `save_slots.rs`, `measure_song.rs`, `tools/model_pkg.rs`, `pkg_cart.rs`, `route_finder.rs`, `sfc.rs`, `bindery.rs`, `publish_dryrun.rs`, `maker.rs`, `song_writer.rs`, and `tokens4snes-train/src/teach.rs` against OOB panics, symlinks, non-regular files, SSRF userinfo URLs, integer truncation, and UTF-8 slicing panics; wired `--force` across all 18 Wave 16-19 build targets; and resolved all strict Rust 1.96 `clippy -D warnings` diagnostics (`544` CLI + `178` trainer tests passing).
- **Wave 21C extended playtest kit and docs refresh (PR `#250`):** added `--extended` to `playtest-kit` and `playtest-check` (building and preflighting all 44 authored cartridges / 61 total editions across LoROM and 4 MiB HiROM while preserving the default 42-cartridge LoROM kit for CI) and refreshed all core roadmap, catalog, math, save, and verification guides.

### Machine-checked battery-SRAM console receipt bench (#283)

See the [offline console kernel and timing receipt](playtest.md#offline-console-kernel-and-timing-receipt) for building and checking a `.srm` dump.

Run `console-receipt-check` (wired into `ci host` on the Rust 65816 `cpu.rs` core, and wired into both `ci snes9x` and `ci mesen` with `--core <libretro.so>`; zero weight files required; parity tier: emulator, not hardware):

- **T4SR v1 battery-SRAM receipt (`console-receipt-check`, `console-receipt`, `#283`):** `src/bench_console_receipt.s` (ROM `8c2be68aaac0...`, 32 KiB SlowROM LoROM `$20` with 8 KiB battery SRAM `$70:0000..$70:1FFF`) executes all five CPU-domain kernels (`K0` CRC-16 `$bc4a`, `K1` 256-step LFSR-16 `$f5a1` / CRC `$2865`, `K2` PPU `$211B`/`$211C` 32-pair signed MAC sum `$0110970d` / CRC `$d3b3`, `K3` 5A22 `$4202`-`$4206` mul/div CRC `$8efe`, `K4` 16-lane gate-net CRC `$32c7`), latches `SLHV`/`OPVCT` scanlines (`NotMeasuredOnCpuCore` on `cpu.rs` where `$2137`/`$213D` read `0`; real scanline counts on Snes9x/Mesen-S/console), embeds its build tag `"T4SCR01\0"` and live-read SNES header checksum/complement, writes `payload_crc16` strictly before the commit-last `"DONE"` marker, and passes the `.srm` file round-trip verifier (`Origin unverified`) plus `8/8` fail-closed planted negative controls (`64/64` single-bit flips, wrong ROM image, re-signed ROM tag/checksum tamper, torn `"DONE"` / blank-with-DONE saves, truncated/oversized `8191`/`8193` byte SRAM, re-signed kernel output tamper across all 8 output fields, nonzero reserved padding with valid CRC, and bad version/magic).

### Animated SNES mystery scene with concurrent inference and SPC700 continuity (#286)

See [docs/animated-mystery.md](animated-mystery.md) for the full separate ROM/VRAM/ARAM/WRAM/DMA byte breakdown, small-region vs prepacked equal-artifact comparison, `#147` cancel/scene-switch/reopen isolation, and SPC700 continuity rules.

Run `animated-mystery-check` (wired into `ci host` on the Rust 65816 `cpu.rs` core, and wired into both `ci snes9x` and `ci mesen` with `--core <libretro.so>`; zero external weight files required; parity tier: emulator, not physical hardware):

- **Animated Bell Below mystery scene (`animated-mystery-check`, `#286`):** `examples/bell_below/animated_mystery.s` (ROM `7546549534e5...`, 32 KiB SlowROM LoROM `$20` + 8 KiB battery SRAM `$70:0000`, reusing `src/audio/bell_motif.spcasm` and `bell-below-v1` `pkg f95fdb7969f8...`) animates a 240-field (`4.0 s`) diagonal rain `BG2` parallax loop (`0` DMA bytes, D3/Mode-7 safe `$210F`/`$2110`), `4`-byte CGRAM shimmer, 6-cel small-region `BG1` bell-rope delta (`8` bytes/swap across `29` swaps), and `16`-field layered scene transitions (`16` bytes/field CGRAM ramp) concurrently with 4-field sliced 65816 `JuxtModel` witness inference (`Bram=1/18/19`, `Ines=2/20/20`, bit-exact identical between `motion=OFF` static baseline, `motion=ON` animated run, and Rust integer oracle; 240-field trace CRC-16 `$7e41`), `#147` mid-inference `B` cancel and scene-switch isolation (`2` cancels, `0` stale leaks), `"AM01"` CRC-16 battery SRAM power-cycle reopen, separate accounting (`3,658 B` code, `4,496 B` assets/frames, `281 B` SPC700 audio, `40 B` model weights, `24,229 B` unused ROM padding, `8,480 / 65,536 B` VRAM, `281 / 65,536 B` ARAM, `6,144 B` peak WRAM, worst animation VBlank DMA `24 B` = `192` mc vs `3` prepacked full frames at `1,024 B` = `8,192` mc each at equal `3,584 B` asset budget), unbroken SPC700 bell continuity on libretro cores, and `6/6` fail-closed planted negative controls.

## Console receipts

No physical SNES or Super Famicom console receipt has been recorded yet. All emulator receipts above (`cpu.rs`, Snes9x 1.63, and Mesen-S) stay strictly separate from physical hardware evidence. When a physical console run is captured from a flash cartridge or EPROM board using `learner-receipt`, `midnight-receipt`, or `console-receipt`, record its ROM SHA-256, raw `.srm` SHA-256, console model/revision, region, flash cart/firmware, ROM speed, and verifier output here under `#68` and `#283`.

Parity tier: emulator. These times are emulator field counts on Snes9x and Mesen-S, not hardware measurements. No real-hardware run has been recorded.
