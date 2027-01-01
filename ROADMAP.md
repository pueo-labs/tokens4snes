# Tokens4SNES roadmap

Tokens4SNES makes games, apps and tools for a stock Super Nintendo that were not practical before, with modern AI running on the console itself: original 65816 code on the 5A22 of a plain cartridge, native SPC700 sound and Rust host tools. Waves 1 to 11 built the platform and proved it with the published `stories260K` model. The waves below turn it into a family of models made for the console, each one verified byte for byte and used in a game worth playing.

## Where it is (2027-01-01)

- **Works, on two emulators.** The stock `stories260K` int8 transformer runs all five layers on the 5A22 with a 256-position WRAM cache, at 7.21 s per token at position 1 and 27.75 s at position 255 (T1/T2 parity, FastROM bus model, [stock measurements](docs/models/language-models.md#12-measured-costs-re-derived-by-the-scratch-prototype)). More than 35 cartridges build and replay from the controller on Snes9x and Mesen-S ([catalog](docs/games.md)). CI, the Mesen-S job and the scheduled stock receipts passed on `06564d6`.
- **Not yet shown.** Nothing has run on a physical console. The first battery-SRAM receipt bench exists for that run (#283). No trained model beats an authored control where a player would notice: on the [fixed panel](docs/models/pilot-panel.md) the authored lookup scores 5/5 and every learned arm 0/5.
- **The gap that decides the custom models.** A measured ternary recurrent token costs 38.955 clocks per active weight (T0 on both cores, seeded random weights, cost only, #87), about 15 times less than the stock int8 path. Quality after ternary conversion is the blocker: the frozen 1.1M pilot scores 1.04299 float bits per byte and 5.1403921 with the same weights made ternary ([frozen scores](docs/models/assistant.md#frozen-development-scores)). No trained model has run on the ternary path yet.

## What is next, and why

These can start now on a CPU, in this order. The [triage of open issues](docs/issue-plan.md) lists the next step for each one.

1. **The LLVM hold expires on 2027-01-07 (#259).** The trainer keeps `llvm-sys` at 231.0.5 because 231.0.6 breaks the CUDA and ROCm builds through `pliron-llvm` 0.19. Decide before the date: move on if a stable CubeCL release carries the fix, otherwise renew the hold with a new date and the upstream link, as the dependency rule requires.
2. **T4S Chat as a full assistant**, with the model off first: longer conversations, tools and memory the player can edit ([#205](https://github.com/pueo-labs/tokens4snes/issues/205), [#157](https://github.com/pueo-labs/tokens4snes/issues/157)).
3. **Maker tools**: one `cargo t4` command shared with the sister kits ([#306](https://github.com/pueo-labs/tokens4snes/issues/306)), then scene art, music, maps, frame reports and a small action game to start from ([#307](https://github.com/pueo-labs/tokens4snes/issues/307) to [#311](https://github.com/pueo-labs/tokens4snes/issues/311)).
4. **Cartridge work that needs no new model.** Baked bell-loft views (#264), the Mode 7 listening floor (#287), the banded glow during active inference (#263), Agent Studio calls under live display (#14), the route finder across the catalog (#70), cross-slot and cross-language save moves (#82) and long-context replays (#1, #18, #25).
5. **Make the first console session short.** The battery receipt bench (#283), the learner and Midnight Signal receipts and the playtest kit already verify a `.srm` offline. Bundle them so one evening with a flash cart answers #68's first questions.

## Waiting on the GPU machine

Training runs one heavy job at a time on a free GPU machine. None of it runs on a busy laptop. The critical path is the quantization gap:

1. Finish the int8 controls at 8,8,9 (#122), then matched cold and warm ternary arms (#123), with the shared-gain RMSNorm and Muon arms queued beside them (#284).
2. Recurrent, routed and lookup-memory families at matched cost (#130, #131, #132), then the packing decision (#133, an owner decision).
3. Harbor-2 chat (#76), then the flagship and dense writer (#149, #150) and the Elite tier (#90).

Supporting trainer work: #125, #126, #128, #129, #134, #135, #136, #142, #143, #71 and #39. Specialist models wait on the same machine and on cleared data: #73 to #80 and #83.

## Waiting on the owner, people or a console

- **Owner decisions:** the packing format (#133), share-alike weights, publication host, edition defaults and the slate (#171, #156), rights and binaries (#49), rented compute (#154), the cross-repository write-up (#72) and the Qwen study's disposition (#23). Owner judge labels (#137).
- **People:** blind listening, playtests and second-author trials across the catalog. Most game issues from #40 to #222 now wait only on this. Kits exist for each ([playtest guide](docs/playtest.md)).
- **A physical console:** regional qualification (#68) and the first real `.srm` receipt (#283). `v1.0.0` waits on #68 and #171.

The evidence and decision history for Waves 1 to 11 is in [docs/roadmap-history.md](docs/roadmap-history.md), which also keeps the detail of Waves 12 to 22 and the December cartridge queue. Each `Tokens4NES` feature and its SNES counterpart is in [docs/feature-parity.md](docs/feature-parity.md). Model roster and order: [docs/models/README.md](docs/models/README.md). The plan for every model type at both cartridge sizes: [docs/models/model-program.md](docs/models/model-program.md). The [live tracker](https://github.com/pueo-labs/tokens4snes/issues) is authoritative for later changes.

## Where things stand, by area

| Area | State | Evidence |
| --- | --- | --- |
| Stock transformer | `stories260K` int8, all five layers, 256-position WRAM cache, SlowROM and FastROM | T1 and T2 token and cache parity on Snes9x and Mesen-S ([verification](docs/verification.md)) |
| Kit, maker and wait companion | Relocatable lifecycle ABI, Notice Board + Signal Watch genres, reusable Wait Companion (`#97`), offline maker (`new --from-idea`, `new --from-save`), 4 MiB HiROM and 6 MiB ExHiROM boards, `t4s-pkg-v1` 7-family runtime | Dual-core CI receipts (`#15`, `#20`, `#97`, `#104`, `#105`, PRs `#221`, `#224`, `#243`) |
| Games | 35+ playable titles across LoROM, 4 MiB HiROM, and 6 MiB ExHiROM (D24): Midnight Signal (EN/JA), Notice Board, Ferry Chest, Comet Dispatch, Low Water, TURTLE, Intermission Club, Vanishing Act, Postcard Harbor, Parlor Sketch, Pulse Deck, Afterimage Sessions, Night Bus, A Good Measure, Woodshed, Singing Telegram, Jackdaw, Riposte, Agent Studio, Lantern Quiz, Copy Desk, Harbor Almanac, Midnight Desk, Morning Ferry, Night School, Fair Copy, Night Line, Sealed Storybook, Signal Watch, The Bell Below, Idea Machine, Bindery, Scene Composer, terminal, Action Desk, Ferry Post, voice carts | Controller replays, scene VBlank budgets, save-cut tests, extended 62-cart `playtest-kit --extended`, and byte-exact captures in CI ([catalog](docs/games.md)) |
| Custom-model pipeline (Wave 13) | Rust CPU/GPU trainer, serial queue, mmap corpus, WSD/sweeps, bit-exact int8/ternary QAT, recurrent ternary + MoE + lookup + P1/P2 packing, 65816 ternary recurrent go/no-go kernel (`#87`) | CPU trainer CI + dual-core native T0 receipts (PRs `#216` to `#226`); multi-100M local 4090 runs and `#133`/`#171` packing decision remain open |
| Pictures and saves (Wave 14) | Pairwise relation planner (`#73`), exact checklist + T3 critic (`#75`), `.shp` writer + 4bpp rasterizer (`#74`), `T4S Slot v1` journal + PC CLI (`#82`), Prompt Painter pad/kana (`#7`, `#39`), Parlor Sketch (`#168`) | T0 exact dual-core Snes9x/Mesen-S CI receipts (PRs `#227` to `#231`) |
| Speech and audio (Wave 15) | Apache-2.0 32 kHz Rust S-DSP + SPC700 runner (`#99`), `<= 16 KiB` English lexicon/CART-LTS/duration front end (`#77`), `<= 4 KiB` ARAM Option A concurrent Signal Voice (`#8`), JSUT-free Japanese kana-to-mora/accent front end (`#80`) | Dual-core Snes9x/Mesen-S CI receipts (PRs `#232`, `#233`) |
| Music (Wave 16) | 64 KiB APURAM budgeter (`#152`), Woodshed 4M/6M trio (`#161`), Pulse/Afterimage live checks (`#13`, `#52`), Song Writer + blind-listening pack (`#83`, `#42`), Good Measure Read-it-back hook (`#200`), opt-in favorites (`#198`), Singing Telegram (`#169`) | Dual-core Snes9x/Mesen-S CI receipts (PRs `#234`, `#235`) |
| Decisions, learners, tools and fact cards (Wave 17) | Unified decision benchmark (`#78`), multiplication-free 65816 Tsetlin learners (`#151`), Jackdaw (`#159`), Riposte (`#160`), turn machine + Wire Format v2 + closed tool kernels (`#138` to `#141`, `#144`, `#27`), Agent Studio (`#14`), ROM fact cards (`#146`), Lantern Quiz (`#162`), Copy Desk (`#170`) | Dual-core Snes9x/Mesen-S CI receipts (PRs `#236` to `#238`) |
| Assistant reliability and flagship (Wave 18) | Quill keyboard (`#148`), typing overlap (`#147`), 3-thread Chat (`#205`), Harbor Almanac (`#157`), 512-pos HiROM/SRAM KV proof (`#1`), Midnight Desk (`#6`), context policy/prefixes/evals (`#18`, `#24` to `#26`), SFT/post-training recipes (`#142`, `#143`), recurrent SRAM runtime + Morning Ferry (`#145`, `#158`), Night School / Fair Copy / Night Line / Sealed Storybook (`#163`, `#164`, `#166`, `#167`) | Dual-core Snes9x/Mesen-S CI receipts (PRs `#239` to `#242`); full GPU weights for `#76`, `#149`, `#150`, `#90` await 4090 runs |
| Games finished and tools (Wave 19) | Wait Companion + Signal Watch + Notice Board regen (`#15`, `#3`, `#20`, `#97`), The Bell Below (`#222`) + catalog second-visit audit (`#2`, `#4`, `#9`, `#10`, `#11`), Route Finder (`#70`), Idea Machine + Pitch Critic (`#69`, `#79`), Bindery 4M/6M (`#165`) | Dual-core Snes9x/Mesen-S CI receipts (PRs `#243` to `#245`) |
| Preflight, auditor, rights and polish (Waves 20-21) | Extended SNES preflight (`#16`), 3-way 65816 cross-check (`#17`), digest-verified rights gate (`#49`), model cards + `publish-dryrun` (`#153`), full-tree 65816/SPC700 bug hunt & PPU/S-DSP hardening (`#248`), Rust security + strict Rust 1.96 clippy (`#249`), refreshed docs & extended playtest kit (`#250`) | `ci host` (14/14) + dual-core Snes9x/Mesen-S CI receipts (PRs `#246` to `#250`) |
| Portable host tools (Wave 22) | README shows two previews (`#254`). Host jobs on `windows-latest` and `macos-latest` install pinned cc65 and test both crates without libretro cores | Both jobs passed in run `50105628966` (`#252`). The shape writer softmax is an IEEE series so the hosts train one model |
| Physical console | Not run | Emulator receipts only. A console claim needs a recorded run (`#68`). |

## How the work is split

- **Cartridge side:** 65816 and SPC700 code, the runtime, kernels, boards, games, captures and verification.
- **Training side:** data, teachers, training and quantization, producing model packages (#104) and eval receipts.

The two meet at three seams, and every wave respects them:
1. **Kernel receipts (#87):** clocks per weight measured on the 65816 decide which architectures the trainer may use.
2. **Sealed sets (#88):** written on the cartridge side, used read-only by the trainer, run once per candidate.
3. **Model package (#104):** one manifest format that the trainer exports and `pack` loads, checked against the Rust integer reference.

## Model families

Each family has a baseline that already ships, a target, a sealed set and a game that uses it. A custom model replaces its baseline only after it beats it on the sealed set and passes byte-for-byte parity on both cores.

| Family | Baseline on the cart today | Target | Issues | First game |
| --- | --- | --- | --- | --- |
| Text | `stories260K` int8 transformer | Near term: a stock-shape student trained for the games, which runs on today's kernels. Then Harbor-2 ternary recurrent chat, and an Elite tier for watched text | #39, #76, #90, #23, #80 | Midnight Signal, Midnight Desk (#6) |
| Assistant (flagship, D25) | Action Desk rules and the stock model | A general assistant with tools, memory and ROM facts: a recurrent trunk with routed experts, about 2M weights active per token and 18M to 22M stored on 6 MiB ExHiROM (up to 27M if a five-per-byte storage format passes its experiment), with a 4 MiB sibling (estimates, no parity tier) | #90, #149, #139 | Harbor Almanac (#157) |
| Facts and memo | Shared `#146` ROM fact cards with retrieval index, exact guard, and live 65816 wax-seal proof | Expanded multi-domain cards and neural-model memoization verified against live integer output | #146, #147, #25 | Lantern Quiz, Copy Desk, The Sealed Storybook |
| Pictures | Keyword planner, seeded tile solver, exact critic, pairwise relation planner (`#73`), T3 critic (`#75`), `.shp` writer (`#74`) | Large-corpus training, human 2AFC/recognizability studies, and Quick Draw approval (`#171`) | #73, #75, #74, #7 | Scene Composer, Postcard Harbor, Parlor Sketch |
| Speech | `<= 16 KiB` English lexicon/CART-LTS/duration front end (`#77`), `<= 4 KiB` ARAM Option A formant voice (`#8`), JSUT-free JA mora/accent (`#80`) | Blinded human transcription, native Japanese review, and Kokoro/CV-JA corpus alignment | #77, #8, #80 | Voice Workshop, Signal Voice, Singing Telegram, Night Line |
| Music | Rule songwriter, learned bass answer, `t4s-pkg-v1` family 6 song writer (`#83`), `2 KiB` SPC700 Woodshed trio (`#152`, `#161`) | Blind listening studies (`song-listen-pack`) beating or tying the rule writer | #83, #42, #52, #13, #152 | A Good Measure, Woodshed, Pulse Deck, Afterimage Sessions |
| Decisions | 32-byte gaze policy, `bell-below-v1` witness-juxtaposition policy (`#222`), adaptive Riposte rival, unified `#78` benchmark | Stronger challengers verified on sealed sets and human playtests | #78, #27, #55, #151, #222 | Vanishing Act, Station Shift, Comet Dispatch, Riposte, The Bell Below |
| On-console learning | Multiplication-free 16-clause Tsetlin learner in battery SRAM (`#151`, `#159`) + adaptive rival (`#160`) | [Practice order](docs/lesson-order.md) helped the median but hurt the bottom tenth. Keep the tutorial unchanged and test retention in longer human sessions. | #151, #159, #160, #290 | Jackdaw, Riposte |
| Pitches | `idea-critic-v1` 116-byte integer coherence critic (`t4s-pkg-v1` family 3) + `IP1` hand-off matrix into `#20` Game Maker | Blind human pitch ranking and expanded grammar/backbone models | #79, #69 | Idea Machine |

The stock checkpoint has 260,032 parameters. Its FastROM bus-model measurement is 7.21 seconds per token at position 1 and 27.75 at position 255, with T1/T2 parity on both emulator cores. The routed assistant target is about 2M active weights per token and 18M to 22M stored on 6 MiB. The 27M figure is a storage stretch goal that requires five-per-byte packing. Roughly 4 to 10 seconds per token for the routed assistant and 30 to 90 seconds with all weights active in the dense writer are planning estimates with no parity tier. [Stock measurements](docs/models/assistant.md#what-it-can-be-on-a-snes) · [Capacity and storage](docs/models/capacity-math.md) · [Model roster](docs/models/model-program.md#4-the-model-types)

**Where model files live.** Weights and ROM images are never committed. Packages under a few KiB ship as generated source tables made from a committed recipe and seed, the way the gaze and duration models do today. Prepare model cards, digests and rights manifests during development (#49, #153). Publish the refined model suite to Hugging Face only after the final quality, parity and rights review (#171).

## ML waves

These are the trainer and model workstreams within Waves 12 to 20. Use the local RTX 4090 for neural training, one heavy job at a time. The CPU integer reference and the two emulator cores provide independent cartridge checks. [Detailed dependencies and model roster](docs/models/model-program.md) · [Experiment protocol](docs/models/experiment-protocol.md)

| Wave | Work and exit evidence |
| --- | --- |
| ML 1. Reproducible training | [Serial resource checks](docs/models/queue-preflight.md), [run receipts](docs/models/run-receipts.md) and verified corpus reads are available. Finish interrupted-run recovery, machine provenance, mapped data, schedules and efficient sweeps (#124 to #129). |
| ML 2. Data and arithmetic | The [18-run comparison](docs/models/assistant.md#prompt-weight-experiment) covers integer scoring and generation at three sizes. Six stock-shape checkpoints match short T1/T2 replays on both cores. Verify larger models, full turns, table construction and clocks, quantization and the model package (#87, #94, #104, #121 to #123, #133). Refine the corpus, tokenizer, teacher and tool traces (#134 to #138). |
| ML 3. Playable assistant | [T4S Chat v1](docs/models/chat-v1.md) runs a single turn on both cores. [Quick mode](docs/models/chat-v1.md#quick-mode) reuses a verified prefix and puts arithmetic and card search on X. [Rune and Mara](docs/models/chat-cast.md) use local tools, distinct drafts, a small trained topic model and an explicit confirmation chord for note changes (#205). Improve unfamiliar phrasing and false accepts before expanding the roster. Measure short grounded answers, false answers on unknowns, [chat retention](docs/models/training-playbook.md#retention-during-tool-training) and time to a useful result. The separate [8 KiB intent study](docs/models/tool-intent.md) reaches T0 raw text parity on both cores. Strict binding still ties the rules control. Test argument selection, confirmation and refusal before integrating the wire codec, closed catalog and sealed benchmark. Require measurable gains over rules-only and model-off controls (#139 to #142, #144, #157). |
| ML 4. Specialist models | Test [picture relation binding](docs/models/planner-relations.md). Refine pictures, speech and Japanese text, music, dialogue and pitches, decisions, on-console learners and pad prediction. Compare each against its current baseline with task-specific sealed data, player or listener evaluation where applicable, and the relevant cartridge parity (#73 to #83, #148, #151, #152). |
| ML 5. Flagship and dense writer | Compare recurrent and routed architectures, freeze the shape after measured board and kernel budgets, then refine grounding, memory, facts and overnight recovery. Verify both board sizes and run the sealed flagship and dense-writer evaluations (#130 to #133, #143, #145 to #150). |
| ML 6. Publication | Complete the refinement and release gates across the model suite. Assemble model cards, tokenizer and checkpoint digests, rights manifests, evaluation receipts and reproduction commands. Publish to Hugging Face after the final review (#49, #153, #171). |

### Harbor Almanac tiers

Fast, Quality and Overnight are working names for the assistant play styles. They share the pad interface, the closed tool catalog and the ROM fact cards. A tier can use a smaller checkpoint or a different route through the experts. Decide that from replay, timing and player evidence.

| Tier | Cartridge experience | What to prove |
| --- | --- | --- |
| Fast | Hold a short conversation with the harbor clerk, look up a fact card or leave a note. Start with a stock-shape cartridge and compare it with the recurrent Harbor-2 candidate. | Measure controller confirm to first visible token and full-turn time at several prompt lengths. Keep the pad responsive and beat the authored or rules-only baseline on short turns. |
| Quality | Work through a longer question, combine grounded facts and file a useful answer. This is the full routed assistant on 4 MiB HiROM and 6 MiB ExHiROM. | Show the quality gain over Fast on matched prompts and report the additional time. Exercise exact numbers, tool dispatch and abstention on the sealed agent benchmark. |
| Overnight | Request the best long-form answer the cartridge can produce, such as a carefully revised Morning Ferry letter or almanac entry. Allow hours or a full day and resume from battery RAM. | Compare wide routing and the dense writer with the Quality tier on the same tasks. Require a quality gain at the longer budget. Verify progress display, interruption and recovery, and measure the longest replay after a restart. |

### Model and cartridge refinement loop

For every model in the [model roster](docs/models/model-program.md#4-the-model-types) and its [cartridge](docs/models/cartridge-slate.md), keep an authored or rules baseline. Train against development data, pack the candidate for its board class, and check integer outputs and save state on Snes9x and Mesen-S. Play the cartridge with a controller and record task completion, failed actions and latency. Refine data, model, kernels or interaction from development cases, then rebuild and replay. Use the sealed set for promotion after the candidate is fixed. Compare it with the baseline, record parity and hardware scope, and retain the last verified build if the new candidate misses its gates.

## Waves

Waves describe release gates. Run host experiments and playtest existing cartridges early. Land new cartridge capabilities once their prerequisites pass.

Waves 12 to 22 are code and CI complete. Their landed PRs, remaining gates and the December cartridge queue are in [docs/roadmap-history.md](docs/roadmap-history.md#waves-12-to-22-and-the-december-cartridge-queue). Their open gates are listed above under the GPU machine, the owner, people and a console.

### Waves 23 to 26

- **23. Dependencies.** Daily grouped updates cover both crates and Actions (#285). CI checks both lockfiles against RustSec. Review the [LLVM follow-up](docs/verification.md#dependency-checks) before the next trainer refresh.
- **24. Assistant reliability.** A failed reply leaves the timer, dice and notes intact. All 20 routing fixtures count. Verified traces use the trainer's protected text guard. These fixtures precede the full X3 and X4 comparisons.
- **25. Trainer.** Exercise both AdamW layouts, deferred readback and the scaling backtest on CPU. Compare the same controls on an idle training machine before choosing a schedule.
- **26. Regions and display.** The [regional diagnostic](docs/verification.md#cape-orion-regional-replay) tests authored EN and JA on both emulators. The [host showcase](docs/previews/README.md#host-showcase) keeps Rune's pixels fixed inside three room views.

### Waves 27 to 31

The [context replay](docs/verification.md#context-policy-512-position-sram-lane-and-super-midnight-desk-18-24-25-26-1-6) checks 32 continuations after a cold fill, warm reuse and reload with synthetic weights. The [held-out comparison](docs/context-study.md) now measures two checkpoints and equal-budget windows on the host. It leaves the Qwen activation and memory decisions open.

- **Wave 28.** [Morning Ferry](docs/playtest.md#morning-ferry) has six authored letters and a separate recoverable fixture. Replace the fixture only after a trained checkpoint can repeat those recovery tests.
- **Wave 29.** [Voice Workshop](docs/voice-and-portrait.md) can now rotate and score blinded listening kits. Human results are pending.
- **Wave 30.** [Low Water](docs/playtest.md#low-water) has 31 playable histories. Both cores can replay a [screen-only input movie](docs/route-finder.md) for a chosen ledger. Live rumors and player studies remain open.
- **Wave 31.** The rights check now verifies the preview inventory too. An [interrupted Linux CPU training run](docs/models/training-playbook.md#save-between-evaluations) reproduced the uninterrupted checkpoints. Source releases remain separate from binary distribution and 1.0.

| Wave | What to decide | Required evidence |
| --- | --- | --- |
| 27 | Which memory and model layouts fit | Matched prefix continuations, interrupted state recovery, budgeted routing and integer training controls |
| 28 | Which assistant tiers improve the task | Paired quality and time comparisons on both boards, long-run recovery and user trials |
| 29 | Which creative models to keep | Held-out pictures, listener transcription, arrangement preferences and stable audio events |
| 30 | Which games and authoring routes hold up | Counterfactual play, second visits, player decisions and an independent authoring trial |
| 31 | Which artifacts can ship | Recorded hardware tests, rights inventory and owner decisions. Keep releases source only until those pass. |

### Waves 32 to 36

- **Wave 32.** Chat transcripts are drawn in [mixed case](docs/models/chat-v1.md) with a lowercase font, and the three chat receipts are bound to that revision (`#262`).
- **Wave 33.** An evidence audit withdrew results that were fixture constants or training-set fits reported as held-out scores. The [verification notes](docs/verification.md) now say what each check computes. `recipes-check` records no trained result. The Station router, Bell Below classifier and pitch critic report fit and structural checks only. The speech duration and Japanese timing tables are fitted to synthetic fixtures, not recordings. Package digests cover the real symbol sets and data. Waves 15 through 19 remain code and CI complete; their model quality claims are open until measured. A second pass asserted or relabelled the remaining game, tool and trainer results, and the host stage now fails when a ROM digest quoted in the notes differs from the built cartridge (`rom-digests --check-docs`).
- **Wave 34.** A [colour math measurement](docs/verification.md#colour-math-experiment-on-the-finished-scene-263) on the finished Scene Composer frame explains every pixel on both cores. Both glows lower text contrast on six of eight captions, so no variant is adopted (`#263`).
- **Wave 35.** On the CC BY 4.0 pilot corpus, [cooldown branches](docs/models/assistant.md#schedule-comparison-on-the-pilot-corpus-128) from one warmup-stable trunk scored below matched cosine runs at four budgets on two seeds, by 0.015 float bits per byte at the full length, and a fit on three branch points predicted the final score within 0.0003 (`#128`). A scratch [stock-shape student](docs/models/assistant.md#stock-shape-student-on-the-pilot-corpus-39) on the same corpus has an integer score and a T2 replay on both cores and mappings (`#39`). Both stay host experiments.
- **Wave 36.** A [banded glow](docs/verification.md#colour-math-experiment-on-the-finished-scene-263) uses a colour window moved by one HDMA channel to keep the signature and the panel out of the blend. Text edge contrast equals the stock frame on all eight captions on both cores (`#263`). The converter rejects a damaged checkpoint in a unit test (`#39`). The fraction settings chosen on the chat students leave no clamp on the two pilot checkpoints (`#121`), and the two corpus loaders and a mid-interval resume write identical checkpoints (`#126`). Distillation from the 3.5M pilot checkpoint stayed under the 0.02 BPB bar on both seeds. The [one-hour check](docs/models/assistant.md#one-hour-budget-on-saved-runs) favoured distillation on only one of two seeds in both float and host integer scores. Match cooldowns before enlarging the teacher (`#135`).
- **Wave 36 trainer checks.** [Readback repeats](docs/models/assistant.md#loss-readback-and-optimizer-layout-125) reproduced both CUDA checkpoints exactly within each cadence (`#125`). The threaded and sequential QAT runs agreed at update 510, but [all three int8 runs](docs/models/assistant.md#why-the-first-qat-runs-diverged-122-123) saturated. The trainer now checks the CLI's logits and scores the exported integer codes separately. A [60-update rerun](docs/models/assistant.md#short-rerun-with-calibrated-fractions-122) reproduced saturation at 11,11,11 and removed it at 8,8,9. Check longer paired runs before the ternary study (`#122`, `#123`). Both `#129` sweeps remain pending.
- **Wave 36 assistant replay.** The [fixed panel](docs/models/pilot-panel.md) covers dialogue, state, arithmetic, abstention and repetition. The authored lookup scored 5/5 on both cores. The three learned cartridges matched the integer reference and transcript pixels at T1/T2 on both cores but scored 0/5 at 32 positions. The 1.1M and 3.5M students each scored 0/5 on the host integer path only (`#86`, `#137`).

### Wave 37

- **Calibrated training.** [Three paired int8 runs](docs/models/assistant.md#three-calibrated-pairs-at-250-updates-122) cleared the clamp check at 250 updates. Only one beat ordinary conversion (#122). In the [frozen ternary comparison](docs/models/assistant.md#frozen-development-scores), restoring the FFN value path helped both float checkpoints and hurt the checkpoint already exposed to ternary training. Train matched arms before selecting a format (#123).
- **Readback controls.** The trainer can [hold clipping fixed](docs/models/assistant.md#loss-readback-and-optimizer-layout-125) while varying the read interval. Explicit settings are checked on resume. The [compute plan](docs/models/training-playbook.md) budgets from measured corpus rates (#125).

- **Recall and lookup.** [Window state](docs/verification.md#recall-at-the-window-boundary) survives a split across eviction. The short recall controls always abstained, including when a correct answer was available (#130, #145). Packed scoring now applies learned normalization and compares both routers at the same input (#131, #133). Neither late [lookup interval](docs/verification.md#paired-lookup-cooldowns) excludes zero (#132).
- **Scene Composer.** The optional [finishes build](docs/games.md#scene-composer) switches between the original painting, drying ink and coastal reflections after the signature. The ordinary cartridge is unchanged (#263).

## How a wave lands

1. Its acceptance checks run in CI, and CI is green. New tests are judged by CI, not by the author.
2. Every defect found gets a regression test. Planted failures stay planted.
3. A security pass: no shell-string commands, capped reads, SHA-256 before a model is trusted, no new crate without a stated need, no `cancel-in-progress`.
4. Docs change in the same commit. A math or table change updates [docs/math.md](docs/math.md). Screenshots and recordings are regenerated by the same command CI runs.
5. The next wave does not start against a red `main`.

## The parity ladder

1. **T0 kernel parity:** each 65816 kernel matches the Rust integer reference bit for bit on random and edge-case vectors.
2. **T1 layer parity:** per-layer activations from the built ROM match the reference.
3. **T2 token parity:** generated token IDs and the running CRC-16 match for every receipt prompt.
4. **T3 model fidelity:** the integer reference against the float reference on a fixed corpus, with zero saturation.

No speed number without its parity tier beside it. No real-hardware claim without a recorded real-hardware run.

## Open owner decisions

- Where larger model packages are published (Hugging Face proposed), and whether small generated tables may be committed as source (proposed: yes, under a size cap).
- The storage code for ternary weights, which decides whether 6 MiB holds about 22M or about 27M weights, or 16.5M if the four-per-byte kernel measures poorly (#133, with #87). ExHiROM itself is decided (D24).
- Whether weights trained on share-alike text (Wikipedia and its rewrites) may ship or be published; the first pretraining mix includes it (#171).
- The cartridge slate's inputs, save sizes and clock, with recommended defaults (#171).
- SA-1 stays an optional, separately labeled track.
