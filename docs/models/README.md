# Custom models: start here

This page is the entry point for the custom-model work. It is written for someone who has a fresh clone and `gh` access and nothing else. Read it, pick an issue from the roster, and follow the improvement loop. The tracking issue on GitHub is [#86, Custom models: start here](https://github.com/pueo-labs/tokens4snes/issues/86).

**What has run on the console CPU in emulation.** [T4S Chat v1](chat-v1.md) takes controller input and generates single-turn replies with scratch-trained weights. Six earlier fine-tuned [stock-shape assistants](assistant.md#prompt-weight-experiment) have T1/T2 matches on both cores for two short replays. [Ternary row kernels](../verification.md#native-ternary-projections) have separate T0 receipts. The 1.1M and 3.5M students have host results. Treat larger model sizes and speeds as estimates without native parity.

## What custom models are for

The cartridge already runs the published `stories260K` checkpoint in int8, verified token by token against the Rust integer reference on Snes9x and Mesen-S (T1/T2 parity, FastROM host bus model). That stays the **stock reference**: unmodified, always buildable, and the baseline every custom model is compared with.

Custom models are the **expected default** for the features they serve, alongside that reference (owner decision, December 2026, recorded as D21 in [docs/decisions.md](../decisions.md)). They exist because the stock model is too slow and too general for most game jobs. The stock token costs 7.21 s at position 1 and 27.75 s at position 255 on the bus model (T1/T2 parity, measured), and about 1.25 times that live. A custom model is designed backwards from a console budget: clocks per token, WRAM, ROM and SRAM. It buys quality with cheap ROM (lookup tables, routed experts, precomputed prefix states, concept libraries) and spends clocks only on a small ternary core.

Rules that keep this honest:

- Every custom model is separately named and identified by digest. None alters a published checkpoint.
- A custom model replaces the stock model in a feature only when it beats the named baseline on a sealed evaluation and, where players see it, in a human comparison.
- Weights are never committed. Neither are ROM images.
- Host tools are Rust only. The cartridge side is original 65816 (and SPC700 for audio).

## What to read

| File | What it gives you |
| --- | --- |
| [model-program.md](model-program.md) | The program: every model type, what fits on 4 MiB and 6 MiB, the flagship assistant, the cartridge for each type, tooling gaps and the order of work. **Read this second.** |
| [training-playbook.md](training-playbook.md) | The operating guide for making a model on one RTX 4090: tools, stages, defaults, commands, checks and the experiment queue. |
| [model-design-spec.md](model-design-spec.md) | The design spec: budgets per use case, architectures, data sources with licenses, training recipe, quality bars, build order and risks. **Read this first.** |
| [language-models.md](language-models.md) | The language model study: cost model, ternary lookup kernel, hypotheses H1 to H9 that the spec cites. |
| [console-graphics.md](console-graphics.md) | Text to console graphics: planner, composer, critic, shape programs, evaluation design. |
| [open-art-sources.md](open-art-sources.md) | Art, icon and sketch sources with licenses for the concept library. |
| [decision-models.md](decision-models.md) | Learned decision models for games, and when authored rules should win. |
| [speech.md](speech.md) | Text to speech on the SPC700: front end, timing, back end options. |
| [japanese-support.md](japanese-support.md) | Japanese data, teachers, fonts, tokenizer and the timing refit. |
| [pulse-deck-fun.md](pulse-deck-fun.md) | Pulse Deck and the agentic song maker pipeline (input for #83). |
| [arch-experiments.md](arch-experiments.md) | Matched-cost architecture comparison trained on the host. Source of the model-maker default below. |
| [assistant.md](assistant.md) | The console assistant: turn format, data, probes and results so far. |
| [tokenizer-study.md](tokenizer-study.md) | Host-only study: a 512-piece tokenizer trained on our assistant data against the pinned tok512, with the cartridge impact of a swap. |

Research behind the program, each a study with its own status note:

| File | What it gives you |
| --- | --- |
| [agentic-system.md](agentic-system.md) | The assistant cartridge as a system: routed experts, turn machine, wire format, memory, grounding, latency, the sealed agent benchmark and experiments X1 to X8. |
| [cartridge-slate.md](cartridge-slate.md) | Fifteen cartridge proposals, one or more per model type, each at 4 MiB and 6 MiB, with period precedents, peripherals and pad text entry. |
| [capacity-math.md](capacity-math.md) | Storage codes for low-bit weights and the four-per-byte limit, kernel cost, overflow and rounding bounds, ROM budgets, time per token, on-console learning, sampling and replay. |
| [pretraining-and-distillation.md](pretraining-and-distillation.md) | Data, schedules, a same-vocabulary teacher, tokenizer choices and the compute plan. |
| [post-training.md](post-training.md) | Chat fine-tuning, preference and reward stages, tool use at small scale, knowledge capacity, retrieval and judges. |
| [quantization-and-cores.md](quantization-and-cores.md) | The bit-exact quantization contract, ternary and 2-bit training, recurrent cores, lookup memory and multiplication-free models. |
| [rust-tooling.md](rust-tooling.md) | The state of Rust training tools in December 2026 and the trainer's gaps, ranked. |

Each research file starts with a status note. Where a report disagrees with this page, this page wins.

## Default architecture for the model maker

[arch-experiments.md](arch-experiments.md) trained five model families at matched estimated 65816 cost and found the same ranking at both budgets. The recommended default for the model maker (#39) is:

- a ternary, token-shift gated linear recurrence (minGRU style, no KV cache) with SwiGLU channel mixing;
- an untied ternary output head and an int8 input embedding;
- hashed bigram and trigram embedding tables in ROM, added to the input;
- optional distillation from `stories260K`, which costs nothing at inference.

Held-out bits per byte against the int8 transformer on today's stock kernels:

| Budget (estimated mean s/token, no parity tier) | Recurrent core + ROM n-gram tables | int8 transformer |
| --- | ---: | ---: |
| about 0.9 s | 1.231 | 1.888 |
| about 3.9 s | 1.170 | 1.637 |

Read these with the report's limits. The speeds in the table above were early cost-model estimates with no parity tier; the subsequent `#87` go/no-go kernel measurement verified a complete 2-layer interruptible ternary recurrent token at 38.96/39.30 nominal FastROM clocks per weight (T0 exact on Snes9x and Mesen-S; [receipt](../verification.md#native-ternary-recurrent-token-go-no-go-87)). The comparison runs still used only 2M to 4M training tokens and every curve was still falling. The metric is TinyStories perplexity, not recall or game usefulness, and TinyStories is CDLA-Sharing-1.0 / GPT-generated (acceptable for a host-only architecture comparison, never as shipped training data). Run the local RTX 4090 follow-ups tracked in `#71` and `#130` to `#135` on eligible data before freezing flagship shapes.

## Roster

Priority: P0 is shared infrastructure, P1 starts first, P5 starts last. All seven `t4s-pkg-v1` model families now have verified Rust integer references, package contracts, and dual-core Snes9x/Mesen-S T0 native receipts; remaining open gates are multi-100M local RTX 4090 runs, human studies, physical hardware (`#68`), and owner decisions (`#171`).

| Issue | Model | Job | Priority | Depends on | Status |
| --- | --- | --- | --- | --- | --- |
| [#39](https://github.com/pueo-labs/tokens4snes/issues/39) | Model maker | Rust `model` / `pack` / trainer verbs (`model check`, `model emit-asm`, `pack`, `pkg-check`, `tokens4snes-train model fit`, QAT, distillation) | P0 | none | Code and CI landed (PRs `#216` to `#224`, `#231`); end-to-end local 4090 opt-in student run open. |
| [#71](https://github.com/pueo-labs/tokens4snes/issues/71) | GPU training | Burn and CubeCL backends as optional cargo features; the Windows RTX 4090 runbook | P0 | #39 | Feature scaffolding and CI compile checks landed (PR `#217`); alternate non-CUDA GPU hardware parity open. |
| [#87](https://github.com/pueo-labs/tokens4snes/issues/87) | Kernel receipts (H1, H2) | Measured cost of a T0-exact ternary group-of-3 row kernel, a static-scale attention head and a recurrent channel update | P0 | none | Closed (GO verdict, PR `#223`): complete 2L interruptible recurrent token measured at 38.96/39.30 clk/w T0 exact on Snes9x and Mesen-S ([verification](../verification.md#native-ternary-recurrent-token-go-no-go-87)). |
| [#88](https://github.com/pueo-labs/tokens4snes/issues/88) | Sealed eval sets | Owner 22-prompt picture showcase plus 8 sealed sets (`painter-captions`, `shape-concepts`, `harbor-fact-families`, `recall-probe-500`, `domain-text`, `ja-kana-families`, `speech-eval`, `decisions-eval`) pinned in `test/sealed-manifest.tsv` | P0 | none | Closed (PR `#216`): sealed, digested, and enforced in CI (`sealed-check`, `rights-check`). |
| [#73](https://github.com/pueo-labs/tokens4snes/issues/73) | Fast picture planner | Caption to complete scene plan in one pass, for the composer and Bindery | P1 | composer, #39, #88, #87 | Code and dual-core T0 CI landed (`planner-check`, PR `#227`, `+19-22` pts on held-pair paraphrases, `<= 11f`); human 2AFC study and sealed run open. |
| [#75](https://github.com/pueo-labs/tokens4snes/issues/75) | Picture critic | Score a scene against its caption, name the worst problem | P1 | #73, composer | Code and dual-core T0 CI landed (`critic-check`, PR `#228`, `14/14` planted defects, `12/12` held-out pairs); human caption-fit study open. |
| [#77](https://github.com/pueo-labs/tokens4snes/issues/77) | Speech front end | Words to phones, stress and timing for the SPC700 voice | P2 | none | Code and dual-core T0 CI landed (`speech-fe-check`, PR `#233`, `3,677 B <= 16 KiB`, `99.0%` on 30 authored OOV words, duration fitted to a synthetic fixture only); sealed + blinded human listening open. |
| [#78](https://github.com/pueo-labs/tokens4snes/issues/78) | Decisions | Opponents and helpers; compiled tables and compact policies (`bell-below-v1`, Riposte, Vanishing Act) | P2 | none | Code and dual-core T0 CI landed (`decisions-check`, `bell-below-check`, PRs `#236`, `#244`); human playtest and broader sealed challengers open. |
| [#76](https://github.com/pueo-labs/tokens4snes/issues/76) | Harbor-2 chat | Shared language backbone for dialogue and story text | P3 | #87, #39, #71, #88 | Recurrent ternary trainer, `T4SRST01` runtime, and `morning-ferry-check` landed (PRs `#226`, `#241`); multi-100M local 4090 training run open. |
| [#74](https://github.com/pueo-labs/tokens4snes/issues/74) | Shape-program writer | Shape programs for subjects the library lacks | P4 | #76, #73 | Code and dual-core T0 CI landed (`shape-check`, PR `#229`, `.shp` grammar + 4bpp rasterizer, `9/9` semantic witnesses vs `1/9` retrieval); large-corpus training + human recognizability open. |
| [#80](https://github.com/pueo-labs/tokens4snes/issues/80) | Japanese text | Kana output and JSUT-free mora timing for Super Midnight Signal and Night School | P4 | #76, #77 | Code and dual-core T0 CI landed (`speech-ja-check`, PR `#233`, JSUT rejected fail-closed, 128 B mora timing, 24/24 kana families, 92-pc mora-BPE); native JA speaker review + Kokoro/CV-JA alignment open. |
| [#79](https://github.com/pueo-labs/tokens4snes/issues/79) | Idea Machine pitch | Buildable game pitches on the console feeding `#20` Game Maker | P5 | #69, #20 | Code and dual-core T0 CI landed (`idea-machine-check`, PR `#245`, `idea-critic-v1` raises its own score on `32/32` probe seeds, an objective check only, `IP1` matrix == SRAM); blind human pitch ranking open. |
| [#83](https://github.com/pueo-labs/tokens4snes/issues/83) | Song writer | Topic, title or lick to a full song with lyrics | P5 | rules maker, #42, #40 | Code and dual-core T0 CI landed (`song-writer-check`, `song-listen-pack`, PR `#235`, `t4s-pkg-v1` family 6, scansion/rhyme/copying checks); blind human listening study open. |
| [#90](https://github.com/pueo-labs/tokens4snes/issues/90), #149 | General assistant (flagship, D25) | Typed requests, tools, notes and ROM facts, on 4 MiB and 6 MiB boards | P3 | #87, #121, #122, #139 | Turn machine, Wire Format v2, closed tools, ROM fact cards, Quill, Harbor Almanac 4M/6M, and MoE/recurrent trainer landed (PRs `#226`, `#237` to `#241`); shape freeze awaits 4090 X1/X2 + E5 + `#133`/`#171`. Plan: [model-program.md](model-program.md). |

Related issues: rights manifest and release gate #49, save slots #82, picture cartridge #7, voice #8, A Good Measure #40 to #43, Idea Machine #69.

## Sealed evaluation sets (`test/sealed-manifest.tsv`)

Every file under `test/` is classified in [test/sealed-manifest.tsv](../../test/sealed-manifest.tsv) as `sealed`, `sealed-showcase`, `regression`, `regression-no-train`, or `dev` with its pinned SHA-256. Run `tokens4snes-train sealed-check` to verify all 43 digests, structural invariants, zero unclassified files, and zero overlap; `tokens4snes-train corpus` automatically loads the manifest and fails closed if any training input matches a sealed set or `test/assist/probes.tsv`.

| Set | Model family | Split rule | Items | SHA-256 |
| --- | --- | --- | ---: | --- |
| [test/painter/held-out-prompts.txt](../../test/painter/held-out-prompts.txt) | Pictures (#73, #74, #75) | owner-showcase | 22 | `2df5b54fc8471da39eca195a643da109b526fd606968725bbdca6700b09adb41` |
| [test/sealed/painter-captions-v1.tsv](../../test/sealed/painter-captions-v1.tsv) | Pictures (#73, #75) | compositional-strata | 1,040 | `0b954e7d353d77f13a000ff7479701b802526b4965ac064a61ccfc58fa26a51d` |
| [test/sealed/shape-concepts-v1.tsv](../../test/sealed/shape-concepts-v1.tsv) | Shape programs (#74) | concept-stratum | 240 | `32b3b9e4d0b4bf6b6564a1757a9a234c346c752d2a1e06ec82d5b258a539f6d7` |
| [test/sealed/harbor-fact-families-v1.tsv](../../test/sealed/harbor-fact-families-v1.tsv) | Harbor-2 (#76) | family-split (60 pairs) | 120 | `06a05ffcdb9ccedac3ff764fcc47892851163d799da562444429161316aac53c` |
| [test/sealed/recall-probe-500-v1.tsv](../../test/sealed/recall-probe-500-v1.tsv) | Harbor-2 (#76) | family-distance-split | 500 | `2d6514844dc04c3e478558f3f892364dca098f5085ed9c4f774cd248e80b1bca` |
| [test/sealed/domain-text-v1.txt](../../test/sealed/domain-text-v1.txt) | Harbor-2 (#76) | family-split (25,995 B) | 36 | `ebe9ede18a45a1fa489988532a1414e155f233f4f37f7da989a5e4d1dc90aa62` |
| [test/sealed/ja-kana-families-v1.tsv](../../test/sealed/ja-kana-families-v1.tsv) | Japanese (#80) | family-split (24 families) | 72 | `8cd2cc2a743ec0a728757e7ba09e1425c5e0161ced1d766675046f948a2107a3` |
| [test/sealed/speech-eval-v1.tsv](../../test/sealed/speech-eval-v1.tsv) | Speech (#77) | disjoint-seed-timing | 80 | `4abf7dc32e2668abdacf917926fe7b0e550912fbcafdb61645b79ecbbc42e8b9` |
| [test/sealed/decisions-eval-v1.tsv](../../test/sealed/decisions-eval-v1.tsv) | Decisions (#78) | family-split | 84 | `3d632effabe9120137fe2ceaa636ff2be663949af1f8125d76935acf15746456` |

## Recommended order

1. **Shared infrastructure, in parallel.** Kernel receipts H1 and H2 (#87), the sealed eval sets (#88), the #39 trainer and verbs, and the #71 GPU features. The receipts are the cheapest information in the whole plan and every ternary model depends on them. If the ternary kernel measures above about 80 clocks per weight, the ternary track stops (spec section 8).
2. **#73 fast picture planner first.** Reasons:
   - The cartridge composer in PR #84 reads one of eight fixed captions with a keyword planner. It needs this planner to accept typed captions.
   - It is not autoregressive, so it needs no language-model speed breakthrough. Estimated 0.4 to 1.5 s per pass (estimate, no parity tier).
   - Its baseline is weak: the keyword planner knows about 28 concepts and drops secondary subjects.
   - Its data is mostly synthetic and project-owned (composer scenes), and its training run is small.
3. **#75 exact critic alongside #73.** The planner's ship bar and the agent loop both need it, and the exact part needs no training.
4. **#77 speech front end and #78 decisions.** Cheap, independent, and mostly tables and trees on the cartridge. Good parallel work for a second agent.
5. **#76 Harbor-2.** The largest bet. It waits on measured kernels. Its retrieve, rerank and fill pipeline can start earlier.
6. **#74, #80, #79, #83.** These build on the Harbor-2 backbone. Their rules-first or data-only parts (Japanese authored lines, the rules song maker) can start any time.
7. **The general assistant, on the host in parallel.** Its data, fine-tuning recipe, turn machine reference and sealed agent benchmark need no new kernels ([model-program.md](model-program.md) section 9, tracks A to C). Its shape waits on the kernel receipts like every ternary model, and its trainer foundation (#121, #122, #124) serves every model above.

## The improvement loop

For a hands-on walkthrough with commands that have run end to end (teacher server, teacher data, judge, corpus, GPU training, sampling, integer eval and the two-emulator replay), see [Make your own model](make-your-own.md). It is the place to start if you want a custom model for one game idea.

Every model is made the same way: make, eval, refine, repeat.

1. **Recipe and fit.** Write the recipe (use case, budget row from spec section 1, board). `model fit` rejects any shape that breaks the budget before training: matrix input width against the 8 KiB low mirror, WRAM, SRAM, ROM, accumulator bounds.
2. **Data.** Build the dataset with every source in the #49 manifest. Synthetic data is regenerated from the committed recipe and seed, never stored or published, and its SHA-256 fingerprints go in the run manifest. Split by family before augmentation. Seal the test split and record its digest.
3. **Train.** CPU by default; GPU through the optional Burn and CubeCL features (#71). Training runs of two days or more per model on the RTX 4090 are acceptable. Record the backend, seed and trainer revision.
4. **Quantize and evaluate.** Export the exact integer model. Score the integer reference on the dev split only. Float metrics are reported but never promote a model.
5. **Refine.** Change one variable at a time (width, mixer, vocabulary, data mix, distillation) and keep every result, including failures.
6. **Repeat** until the dev results clear the ship bar with margin. Then run the sealed evaluation once and log it.
7. **Pack and verify.** Pack for the cartridge and verify byte for byte against the Rust integer reference on both cores.

The core package and training verbs are landed and verified in CI: `tokens4snes-cli model check`, `model emit-asm`, `pack`, `pkg-check`, `model-card`, `publish-dryrun`, `rights-check`, and `tokens4snes-train model fit`, `runs`, `qat-check`, `recurrent-check`, and `sealed-check`. Keep the same run receipts and digests for every local RTX 4090 run.

## Data and licensing rules (brief)

- **Order of preference:** project-made data first (grammars, authored lines, composer scenes, self-play), then CC0 or public domain, then CC BY with attribution. Permissive code licenses (BSD, MIT, Apache-2.0) are fine for host tools and data with attribution.
- **Never in the ROM:** non-commercial (NC), no-derivatives (ND), share-alike (SA) or GPL material. JSUT is dropped entirely. eSpeak NG and MBROLA rules and tables are reference only.
- **Teachers:** Apache-2.0 open-weight models only, such as Qwen4-35B-A3B, Inkling-2-Mini and Qwen3.8-27B (check each checkpoint's own LICENSE file). No Llama, no Gemma, no paid APIs.
- **TinyStories and SimpleStories-JA** are comparison corpora, not main training data for shipped models: both were generated by OpenAI models.
- **Images.** Train on project-made or appropriately licensed art with recorded provenance. Commercial game screenshots are local visual references only. Keep captures, descriptions and derived features out of training, rewards, model selection and releases. The proposed `model refs` command is unimplemented. CI compares our own emulator captures with our own [screens](../screens/). The tile codebook fits project stage tiles, with the notice board held out. For custom `--prints` input, verify rights before use. A digest establishes file identity only.
- **Every source** used for a shipped model goes in the #49 rights manifest: URL, revision or snapshot date, SHA-256, license, obligations and attribution text. Recheck licenses before each training run.
- This is engineering diligence, not legal advice. The owner reviews the manifest before any release.

Details are in [model-design-spec.md](model-design-spec.md) section 3 and [open-art-sources.md](open-art-sources.md).

## What a run must hand back

A training run is finished when it returns all of these:

1. **Model card:** name, digest, architecture and shape, tokenizer, data cutoff of every source, teacher and teacher cutoff, training backend (CPU, CUDA, ROCm, Metal, Vulkan), seed, trainer revision, and the budget row it targets.
2. **Rights manifest entry** in #49 for every dataset, teacher and asset used.
3. **Eval receipts:** dev-split curves for every refine step, the single sealed run with its digest, the named baseline on the same set, seed variance, and any human study with its pre-registered size.
4. **Parity:** byte-for-byte agreement between the packed model on the cartridge and the Rust integer reference on both Snes9x and Mesen-S, for every mapping the model ships on.
5. **Speed, only beside its parity tier:** measured fields or seconds per token on both cores, with the setup. No speed number without its tier.

Weights and ROMs are never committed. Name them by SHA-256 and hand them over the way the owner asks.

## Decisions made (December 2026)

- Custom console-optimized models are the expected default, alongside the stock `stories260K` reference (D21).
- A general assistant cartridge is the flagship text product, at 4 MiB HiROM and 6 MiB ExHiROM, with every claim gated by a sealed evaluation (D24, D25).
- Host tools are Rust only.
- GPU training is vendor-neutral through Burn and CubeCL, as optional cargo features: CUDA, ROCm, Metal, Vulkan or WebGPU, plus a CPU path. The owner approved these dependencies (D21). The default build keeps its current crates.
- The work runs as a make, eval, refine, repeat loop. Runs of two days or more per model on the RTX 4090 are acceptable.
- Data preference: project-made, then CC0 or public domain, then CC BY. No NC, ND, SA or GPL material in the ROM.
- Teachers: Apache-2.0 only (Qwen4-35B-A3B, Inkling-2-Mini, Qwen3.8-27B). No Llama, Gemma or paid APIs.
- Commercial game screenshots are local reference only.
- Teachers run locally on the owner's machine through a pinned open-source runner (llama.cpp first), invoked by the Rust `teach` and `judge` verbs as external tooling, never vendored and never in CI or the ROM; runner, release, weights revision and quantization go in every manifest (D23). No hosted or paid teachers for now; any later hosted use is capped at 50 US dollars in total.
- Synthetic datasets are not stored or published. Each run regenerates them deterministically from the committed recipe and seed, and records SHA-256 fingerprints in the run manifest. Publishing a dataset anywhere, Hugging Face included, is a later opt-in by the owner.
- Quick Draw strokes approved as a drawing prior (CC BY, attribution, #49 manifest), for the shape-program writer (#74) and as concept frequency for the planner (#73).
- Japanese (#80):
  - Drop JSUT entirely and refit the Japanese timing table from permitted sources.
  - No owner-made Japanese recordings. Japanese speech uses permitted sources only: the Kokoro Speech Dataset (public domain) as the main voice, Common Voice JA (CC0) for coverage, and the ITA corpus (Unlicense) for prompt text.
  - Generated Japanese text is kana only.
  - SimpleStories-JA is a comparison only, never training data.

## Open owner decisions

Listed with recommended defaults in [model-program.md](model-program.md) section 12 and tracked in #171. The largest is the storage code for ternary weights, which decides whether a 6 MiB board holds about 22M or about 27M weights (16.5M if the four-per-byte kernel measures poorly) and waits on a training experiment and the kernel receipt (#87). The second is whether weights trained on share-alike text may ship or be published, since the first pretraining mix includes Wikipedia-derived text. Optional, not needed for the plan: paid human raters for studies (volunteers are the default), and native-speaker review of Japanese output (#80).
