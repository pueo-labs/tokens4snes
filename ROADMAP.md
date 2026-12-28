# Tokens4SNES roadmap

Tokens4SNES runs machine-learning models on a stock Super Nintendo: original 65816 code on the 5A22 of a plain cartridge, native SPC700 sound and Rust host tools. Waves 1 to 11 built the platform and proved it with the published `stories260K` model. The waves below turn it into a family of models made for the console, each one verified byte for byte and used in a game worth playing.

The evidence and decision history for Waves 1 to 11 is in [docs/roadmap-history.md](docs/roadmap-history.md). Each `Tokens4NES` feature and its SNES counterpart is in [docs/feature-parity.md](docs/feature-parity.md). Model roster and order: [docs/models/README.md](docs/models/README.md). The plan for every model type at both cartridge sizes: [docs/models/model-program.md](docs/models/model-program.md).

## What to work on next

The [issue plan](docs/issue-plan.md) lists the next change and evidence for each of 96 open issues. See the [delivery queue](docs/delivery-plan.md#next-evidence-by-wave) for dependencies across waves. The [live tracker](https://github.com/pueo-labs/tokens4snes/issues) is authoritative for later changes. Waves 23 through 26 add dependency checks, correct assistant evaluation, improve trainer validation and exercise regional controller replays.

Start with the reproducible work in the queue, including the [LLVM compatibility follow-up](https://github.com/pueo-labs/tokens4snes/issues/259) due by 2027-01-07. Four kinds of evidence require more than automated tests.
1. **Local RTX 4090 multi-100M training runs** (`#39`, `#122`, `#123`, `#125`, `#126`, `#128` to `#135`, `#142`, `#143`, `#76`, `#149`, `#150`, `#90`) and owner judge labels (`#137`).
2. **Human playtest, blind listening, and second-author usability trials** across the playable catalog (`#40` to `#43`, `#55`, `#73` to `#80`, `#83`, `#20`, `#157` to `#170`, `#222`).
3. **Recorded physical SNES hardware qualification** across NTSC-J, NTSC-U, and PAL 50 Hz (`#68`, `#82`). The S-DSP reference (`#99`) is closed. A physical audio comparison still belongs to `#68`.
4. **Explicit owner decisions** on publishing host, share-alike policy, 4-vs-5 ternary packing, peripherals, Quick Draw, and edition defaults (`#171`, `#133`, `#49`, `#23`, `#72`, `#154`, `#156`).

## Where things stand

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

## Cartridge work while training runs elsewhere

These increments fit inside Waves 12 to 20. They let the kit, instruments and games advance with authored inputs, fixtures and the pinned checkpoint. The trainer owns data, training, judge changes and candidate exports. A draft or a new checkpoint does not change the default cart. Fetch before starting and again before integration. If main moves, rerun the affected checks on the combined revision. Leave active training branches with their author.

| Increment | What to build next | Evidence before moving on |
| --- | --- | --- |
| 12A. Reproducible gallery (#100, #98) | Run the [twenty-two capture routes](docs/verification.md#playable-scene-captures) locally and in CI. The shared kernel jobs now check their coverage table. Extend the same checks to the remaining receipts and checkpoint provenance. | A changed ROM with an unchanged PNG fails. A changed file reports the first differing byte. Public CI fetches pinned stock `stories260K` via `ci models` (#282); chat and custom checkpoints stay local. |
| 12B. Controller and boot baseline (#101, #102, #103) | Find the first committed ID in the terminal on each core. Replay B one field earlier, on that field and one later. Repeat in both live story carts, Action Desk and Ferry Post. Record reset to first visible and first controllable fields separately. | Draft, transcript and saved IDs agree at each boundary. Hold through transitions and reverse chord order. Corrupt a bank before considering a faster boot check. |
| 13A. Compute and memory (#87, #45, #94, #96) | Extend the [measured rows and table builds](docs/verification.md#native-ternary-projections) to slow-bank reads and a complete recurrent token. Include setup, tails, live WRAM, display, audio and cancellation. Compare to the stock control. | T0 on both cores and an independent bus accounting. Use both lookup receipts and the expert proxy for the storage decision (#133) before committing to a model shape. Keep rounding changes separate with T1, T2 and T3 receipts. |
| 13B. Loader and boards (#104, #105, #16) | Agree on package fields with the trainer. Exercise synthetic packages first. Check offsets, lengths, bank crossings, hashes, SRAM and map mode before building. | Reject truncated, oversized and wrong-family fixtures. Replay a legal one per family on both cores. Check ExHiROM up to 6 MiB and retain the 4 MiB HiROM fallback under [D24](docs/decisions.md#d24-exhirom-up-to-6-mib-is-a-period-board). |
| 14 to 16. Creative tools (#44, #82, #99, #43) | Start with a Postcard Harbor recipe that a PC reader can reconstruct. Then cover speech timing and a kept song arrangement with the same save discipline where applicable. | Interrupt every store. Recover the old or new complete recipe. Compare rebuilt pixels or note events. Keep recorded audio comparisons separate from blind listening. |
| 17 to 19. Games and maker (#55, #19, #20, #97, #26) | Give the maker one reusable cancel and resume route. Port it to an edited village and a second genre. [Rune](docs/rune.md) follows prompt positions and postcard edits. Measure his cost and test a layer indicator in the terminal. | An edited scene survives cancellation and reload. Check opponent legality, clue truth and player control with inference off. Compare IDs, NMI peak and controller response with the indicator on and off. |
| 20. Qualification (#68, #49) | Freeze image digests and rights inventory. Test region independently from language. Record physical board, console, video standard and controller. | Compare physical IDs and CRC to the same revision. Keep releases source only until the rights gate is met. |

For #82 and #102, Postcard Harbor, Pulse Deck Jam and Afterimage Sessions now protect each other's [version 1 saves](docs/save-format.md) and require a separate save press. Both [TURTLE](docs/turtle.md) editions now refuse those three formats and require Start alone, including during a thought. The three creative games recognize pond journals in return. L and R now turn numbered pages without changing the draft. Next check the museum, club and ferry layouts. The Vanishing Act (#55) now accepts a move and an action together. At curtain call the [replay](docs/playtest.md#the-vanishing-act) lets you compare the last catch with the winning cue. Try to explain the catch before switching views.

### Listening and playtests during training

1. Compare the two [club rooms](docs/intermission-club.md) (#9). Check the opening cue, punchline, miss and room cut on the same volume setting. In [Afterimage](docs/afterimage-sessions.md) (#52), press Select for a blind test of the two kick returns. Compare the first and last guesses, then ask which part players solo in Glass Ferry. After a full set, keep the mix with Up and try exchanging the exported battery and MIDI (#82).
2. [Pulse Deck Jam](docs/pulse-deck.md#jam) (#13) answers a bar of taps while the bass stays pinned. Try the two speakers separately and check whether players discover how to loop a reply. Select keeps one reply. Try exchanging the exported MIDI and single-reply battery (#82). Next compare player-made melodies over House and Break and test whether players want a longer chain.
   [Night Bus](docs/night-bus.md) gives the same player three complete arrangements to compare. Ask which track they replay unaided and whether they can bring the drums back on the beat. The [four-bar break](docs/night-bus.md#play-a-four-bar-break) pairs a queued cut and build with live controls on the same score. Tap Right for a [different fill on each record](docs/night-bus.md#trade-a-bar-with-the-drummer). Try following a cut with a fill, then see whether the player can cancel a cue unaided.
3. [The Last Waltz](docs/playtest.md#the-last-waltz) now opens from the East Pier receipt. Check whether new players discover both leaders and replay a crossing voluntarily. Select opens Moon Post at East Pier. Try delivering parcels in a different order across cold boots. Next ask whether players can learn the locks with sound off and spot the three calls inside the finale.

After each increment, check both GitHub workflows on the resulting main commit. A source patch release makes sense for a reproducible user-facing fix. Group internal checks with the next such release. Preserve older tags and label emulator-only results.

### Research behind the order (2026-12-12)

- [elya-snes](https://github.com/Scottcjn/elya-snes/tree/544ccea550a9923b5d6ff41c9f87c684f2415301) reports a stock platformer with dialogue. [snes-gpt](https://github.com/vabruzzo/snes-gpt/tree/5c082eb009ac9ccb6d3837f99432a168e35142c4) generates names. Neither result establishes the cost of our kernels. The useful platform test is whether a second author can change a game, replay it and recover a save without editing the inference engine.
- [SNESdev on controller reading](https://snes.nesdev.org/wiki/Controller_reading) describes the gap between VBlank starting and automatic input polling. For #101 record the sampled pad and commit separately. An input callback alone cannot establish which ID the player stopped.
- [Libretro's Snes9x guide](https://docs.libretro.com/library/snes9x/) lists different PAL and NTSC field rates and different heights with overscan cropping. For #68 retain field counts, region and crop settings with the capture. Recheck music and input at each rate.
- [StarCharM's modding study](https://arxiv.org/abs/2507.13951) describes creators testing a character in play and returning to revise it. For #20 have a new author change one clue, play it, revise it and open the saved result. Record where they needed help. This is a proposed usability test, not evidence of SNES player preference.

## Waves

Waves describe release gates. Run host experiments and playtest existing cartridges early. Land new cartridge capabilities once their prerequisites pass.

### Wave 12: release 0.2 and a trustworthy baseline (code/CI complete)
- Landed PRs `#209` through `#215` (closing `#5`, `#19`, `#44`, `#98`, `#100`, `#101`, `#102`, `#103`, `#207`), published [v0.2.0](https://github.com/pueo-labs/tokens4snes/releases/tag/v0.2.0), and recorded slate review (`#156`).
- **Remaining:** human playtest and visual/listening passes on `#40`, `#41`, `#43`, `#55`, and ongoing `#156` review.

### Wave 13: the custom-model foundation (code/CI complete)
- Landed PRs `#216` through `#226` (closing `#45`, `#87`, `#88`, `#94`, `#96`, `#104`, `#105`, `#111`, `#112`, `#124`, `#127`, `#180`): 4 MiB HiROM and 6 MiB ExHiROM boards, `t4s-pkg-v1` 7-family runtime, 65816 ternary recurrent go/no-go kernel, paired-KV/low-rank studies, bit-exact int8/ternary QAT, mmap corpus, WSD/sweeps, distillation, tokenizer v2, recurrent/MoE/lookup trainer, and P1/P2 packing bounds.
- **Remaining:** local 4090 multi-100M training runs (`#39`, `#123`, `#125`, `#126`, `#128` to `#135`), alternate GPU hardware (`#71`), owner judge labels (`#137`), `#133`/`#171` packing decision, and `#23` disposition.

### Wave 14: pictures (code/CI complete)
- Landed PRs `#227` through `#231`: fast pairwise relation planner (`#73`), exact checklist + T3 critic (`#75`), `.shp` writer + native 4bpp rasterizer (`#74`), unified `T4S Slot v1` save journal + PC CLI (`#82`), Prompt Painter pad/kana parity (`#7`, `#39`), Parlor Sketch 4M/6M (`#168`), and NES/SNES graphics lessons (`#72`).
- **Remaining:** human 2AFC/recognizability studies, flash-cart save test, `#171` Quick Draw approval, and cross-repo `#72` posting.

### Wave 15: speech (code/CI complete)
- Landed PR `#232` and the Wave 15 speech suite: independent Apache-2.0 32 kHz Rust S-DSP + SPC700 runner (`#99`), `<= 16 KiB` English lexicon/CART-LTS/duration front end (`#77`), `<= 4 KiB` ARAM Option A concurrent Signal Voice (`#8`), and JSUT-free Japanese kana-to-mora/accent front end (`#80`).
- **Remaining:** blinded human intelligibility, native Japanese speaker review, Kokoro corpus alignment, and hardware audio cross-check.

### Wave 16: music (code/CI complete)
- Landed PRs `#234` and `#235`: 64 KiB APURAM budget reporter (`#152`), Woodshed 4M/6M blues trio (`#161`), Pulse Deck and Afterimage live/long-set checks (`#13`, `#52`), `t4s-pkg-v1` family 6 song writer and blind-listening pack builder (`#83`, `#42`), A Good Measure Read-it-back hook (`#200`), Singing Telegram (`#169`), and opt-in `T4S Slot v1` battery favorites (`#198`, preserving the volatile base ROM).
- **Remaining:** blinded human listening studies (`#42`, `#83`, `#161`, `#169`) and `#198`/`#171` edition default decision.

### Wave 17: decisions, learning and tools (code/CI complete)
- Landed PRs `#236` through `#238`: unified decision benchmark (`#78`), multiplication-free 65816 Tsetlin learners (`#151`), Jackdaw (`#159`), Riposte (`#160`), typed turn machine and sealed benchmark (`#139`), Wire Format v2 (`#140`), closed tool catalog (`#141`), execution-first traces (`#138`), a rules-first tool-choice fixture with a hand-written keyword table and a fixed margin threshold, nothing fitted or calibrated from data (`#144`, `#27`), Super Agent Studio (`#14`), shared ROM fact cards (`#146`), Lantern Quiz (`#162`), and Copy Desk (`#170`).
- **Remaining:** human playtesting (`#159`, `#160`, `#162`, `#170`) and real-cartridge SRAM endurance drills (`#68`).

### Wave 18: assistant reliability and flagship (code/CI complete)
- Landed PRs `#239` through `#242`: Quill predictive keyboard and typing overlap (`#148`, `#147`), three-thread T4S Chat (`#205`), Harbor Almanac 4M/6M (`#157`), 256-position long context, ROM prefixes, context policy, host evals, 512-position HiROM/SRAM KV proof and Super Midnight Desk (`#18`, `#25`, `#26`, `#24`, `#1`, `#6`), SFT/post-training recipes (`#142`, `#143`), recurrent-state SRAM runtime (`#145`), Harbor-2 / flagship / dense writer / Elite plumbing (`#76`, `#149`, `#150`, `#90`), Morning Ferry power-cut trial (`#158`), and Night School, Fair Copy, Night Line, and The Sealed Storybook (`#163`, `#164`, `#166`, `#167`).
- **Remaining:** local RTX 4090 multi-100M training runs (`#76`, `#142`, `#143`, `#149`, `#150`, `#90`), human usability/retention trials, and overnight physical battery runs (`#68`).

### Wave 19: the games, finished (code/CI complete)
- Landed PRs `#243` through `#245`: reusable Wait Companion kit, Notice Board regeneration, and Signal Watch second Game Maker genre (`#15`, `#3`, `#20`, `#97`); The Bell Below (`#222`) and Wave 19B catalog second-visit audit (`#2`, `#4`, `#9`, `#10`, `#11`); Route Finder (`#70`), Idea Machine + Pitch Coherence Critic (`#69`, `#79`), and Bindery 4M/6M (`#165`).
- **Remaining:** human playtest across the catalog, blind club-tag and pitch-ranking studies, and second-author modding trial (`#20`).

### Wave 20: preflight, auditor, rights, and publication readiness (code/CI complete; hardware/owner gates open)
- Landed PRs `#246` and `#247`: extended SNES preflight (`#16`, `preflight-check`), 3-way 65816 hardware/instruction cross-check (`#17`, `cpu-audit-check`), digest-verified rights inventory (`#49`, `rights-check`), and model cards plus local publication dry run (`#153`, `model-card`, `publish-dryrun`).
- **Remaining:** recorded physical NTSC-J/NTSC-U/PAL hardware qualification (`#68`), explicit owner decisions (`#171`), and parked rented-compute gate (`#154`). Tag `v1.0.0` only after `#68` and `#171` close.

### Wave 21: bug hunt, security hardening, and documentation refresh (code/CI complete)
- Landed PRs `#248` through `#250`: full-tree 65816/SPC700 bug hunt, real-hardware PPU/S-DSP init hardening, and controller/HUD polish across 32 assembly/SPC700 files (`#248`); Rust CLI/trainer security/panic hardening, unified `SealedBinding` manifest parity, `--force` consistency, refreshed `--help`, and zero strict Rust 1.96 `clippy -D warnings` issues (`#249`); refreshed roadmap/delivery plan/catalog/verification docs and opt-in 61-cartridge `playtest-kit --extended` (`#250`).
- After merge `e80770b`, issues `#15`, `#16`, `#17`, `#97`, `#99`, `#141`, `#151`, and `#153` were closed. That revision recorded those closures, with 94 issues still open, including `#252`.
- **Exit met:** source tag `v0.11.0` at `c5d767c`. `#252` phase 1 followed as source tag `v0.11.1` at `fa43eef`. `v1.0.0` remains reserved for physical SNES hardware qualification (`#68`) and owner sign-off (`#171`).

### Wave 22: README gallery and portable host CI (both host jobs passed)
- README shows Super Midnight Signal and T4S Chat only. Turtle and Night Bus, with their captions, live on [docs/previews/README.md](docs/previews/README.md) (`#254`).
- Capture routes recognize `snes9x_libretro` and `mesen-s_libretro` by file stem, so `.dll` and `.dylib` libraries take the same screenshots as `.so`.
- `.github/workflows/host-portable.yml` builds pinned cc65 V2.19 and runs `cargo test`, strict clippy, and a release build of both host crates on `windows-latest` and `macos-latest`. The workflow is schedule and `workflow_dispatch` only. It does not run on pull requests or pushes, and it does not build libretro cores (`#252` phase 2).
- The shape writer softmax uses an IEEE series instead of libm `exp`, and trains for 300 epochs. APFS refusing a non-UTF-8 file name is a passing hygiene result. Both host jobs passed in run `50105628966`, tree `3581493e3532cd7b9e384dff551dd273896ec14b`, merge `fb5e8e5`.
- **Remaining:** multi-100M training, human playtests, physical console qualification, and owner decisions, on the four gates above. `v1.0.0` is still reserved for `#68` and `#171`.

### Waves 23 to 26

- **23. Dependencies.** Weekly updates cover both crates and Actions. CI checks both lockfiles against RustSec. Review the [LLVM follow-up](docs/verification.md#dependency-checks) before the next trainer refresh.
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
