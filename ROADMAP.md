# Tokens4SNES roadmap

Tokens4SNES runs machine-learning models on a stock Super Nintendo: original 65816 code on the 5A22 of a plain cartridge, native SPC700 sound and Rust host tools. Waves 1 to 11 built the platform and proved it with the published `stories260K` model. The waves below turn it into a family of models made for the console, each one verified byte for byte and used in a game worth playing.

The evidence and decision history for Waves 1 to 11 is in [docs/roadmap-history.md](docs/roadmap-history.md). Each `Tokens4NES` feature and its SNES counterpart is in [docs/feature-parity.md](docs/feature-parity.md). Model roster and order: [docs/models/README.md](docs/models/README.md). The plan for every model type at both cartridge sizes: [docs/models/model-program.md](docs/models/model-program.md).

## What to work on next

The [issue-by-issue delivery plan](docs/delivery-plan.md) maps the 121 open issues reviewed on 2026-12-14 to Waves 12 through 20. Start with one return visit in TURTLE, one strategic rematch in Comet Dispatch and one complete two-thread task in T4S Chat. Use the [released-pad checks](docs/watch-check.md) on the pond and A Good Measure as controls. In parallel, protect the training inputs and queue, then measure one complete native recurrent token before settling the model sizes.

## Where things stand

| Area | State | Evidence |
| --- | --- | --- |
| Stock transformer | `stories260K` int8, all five layers, 256-position WRAM cache, SlowROM and FastROM | T1 and T2 token and cache parity on Snes9x and Mesen-S ([verification](docs/verification.md)) |
| Kit and maker | Relocatable lifecycle ABI, Notice Board consumer, offline maker | Shared ABI cases on two direct pages and two cores ([kit guide](docs/kit-guide.md)) |
| Games | Midnight Signal (EN, JA), Notice Board, Museum, Comet Dispatch, Turtle, Intermission Club, Vanishing Act, Postcard Harbor, Pulse Deck, Afterimage Sessions, A Good Measure, Scene Composer, terminal, Action Desk, Ferry Post, voice carts | Controller replays and byte-exact captures in CI ([catalog](docs/games.md)) |
| Small learned models | 32-byte gaze policy, 128-byte duration model, picture cell decoder, learned bass answer | Native replay on both cores ([model lab](docs/model-lab.md)) |
| Custom-model pipeline | Rust CPU and CUDA trainer, serial queue, bounded held-out scoring, checked float and integer development scores | Four scratch-trained [chat models](docs/models/chat-v1.md) match T1/T2 on both cores for controller turns. The 1.1M and 3.5M students have two-seed host dev results. [Native table builds and projections](docs/verification.md#native-ternary-projections) match at T0 on both cores for widths 64 and 192. Live ternary full-token costs remain open. ([assistant](docs/models/assistant.md), [verification](docs/verification.md), [playbook](docs/models/training-playbook.md)) |
| Physical console | Not run | Emulator receipts only. A console claim needs a recorded run. |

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
| Facts and memo | Authored cards in the story kit | ROM fact cards with a retrieval index and a fact guard; replies and persona states precomputed by the integer reference | #146, #147, #25 | Lantern Quiz, The Sealed Storybook |
| Pictures | Keyword planner, seeded tile solver, exact critic | Fast caption-to-plan planner, learned critic, shape-program writer | #73, #75, #74, #7 | Scene Composer, Postcard Harbor |
| Speech | BRR units with a 128-byte duration model | Text to phones, stress and timing for any English word, then kana | #77, #8, #80 | Voice Workshop, Signal Voice |
| Music | Rule songwriter, learned bass answer | Song writer model that fills the same recipe fields | #83, #42, #52, #13 | A Good Measure, Pulse Deck, Afterimage |
| Decisions | 32-byte gaze policy with a [fourth volunteer trial](docs/model-lab.md#a-fourth-volunteer-for-rehearsal), legal-action scoring | Small policies for opponents and helpers; logic-gate networks with no multiplies | #78, #27, #55, #151 | Vanishing Act, Station Shift, Comet Dispatch, Riposte |
| On-console learning | None | Learners that update in SRAM, replayed to the same bytes by the Rust reference (training parity) | #151 | Jackdaw |
| Pitches | None | Idea Machine pitch model | #79, #69 | Idea Machine |

The stock checkpoint has 260,032 parameters. Its FastROM bus-model measurement is 7.21 seconds per token at position 1 and 27.73 at position 255, with T1/T2 parity on both emulator cores. The routed assistant target is about 2M active weights per token and 18M to 22M stored on 6 MiB. The 27M figure is a storage stretch goal that requires five-per-byte packing. Roughly 4 to 10 seconds per token for the routed assistant and 30 to 90 seconds with all weights active in the dense writer are planning estimates with no parity tier. [Stock measurements](docs/models/assistant.md#what-it-can-be-on-a-snes) · [Capacity and storage](docs/models/capacity-math.md) · [Model roster](docs/models/model-program.md#4-the-model-types)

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
| 12A. Reproducible gallery (#100, #98) | Run the [twenty-two capture routes](docs/verification.md#playable-scene-captures) locally and in CI. The shared kernel jobs now check their coverage table. Extend the same checks to the remaining receipts and checkpoint provenance. | A changed ROM with an unchanged PNG fails. A changed file reports the first differing byte. Keep model-dependent replays local. |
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

### Wave 12: release 0.2 and a trustworthy baseline (now)
- A Good Measure playtest pass: Matt, the guitar rack and cozy mode (#106), then a listening pass (#41, #42).
- Published the restructured README and roadmap with [v0.2.0](https://github.com/pueo-labs/tokens4snes/releases/tag/v0.2.0).
- The T3 saturation fix landed (#95). Fail CI when a receipt, screenshot or coverage table drifts (#100).
- **Exit:** one green `main`, a tagged source release whose notes list each claim with its parity tier.

### Wave 13: the custom-model foundation
- Cartridge side: ternary and recurrent kernel receipts (#87), sealed sets (#88), model package and generic runtime (#104), 4 MiB HiROM board (#105), single-rounding quantizer (#94), intervals and stage ablation (#96).
- Training side: model maker and GPU trainer (#39, #71), teachers and data recipes (#108), and a stock-shape text student that needs no new kernels and already replays on both cores. Trainer foundation from the [program](docs/models/model-program.md) section 9, track A: an integer reference for any shape with integer scoring (#121), the bit-exact quantization contract (#122), a one-job queue (#124) and run manifests (#127).
- **Exit:** a synthetic package of every family runs byte for byte on both cores in CI. #87 has a go or no-go. The trainer has the sealed digests.

### Wave 14: pictures
- Fast planner (#73) and critic (#75) behind the Scene Composer's typed captions. Postcard Harbor learns tile shapes (#7). Save slots store recipes, not pixels (#82).
- **Exit:** the planner beats the keyword baseline on the sealed caption strata and composes a typed caption on the cartridge with T2-style parity on both cores.

### Wave 15: speech
- Speech front end (#77) for any English word. Signal Voice speaks while the 5A22 keeps thinking (#8). A Rust S-DSP renderer gives audio its own reference (#99).
- **Exit:** a held-out word list rendered on the cartridge, with timing error against the sealed speech set, listener scores and S-DSP agreement within written tolerances.

### Wave 16: music
- A song writer model that fills the A Good Measure recipe (#83). Blind listening against the rule writer (#42). Pulse Deck and Afterimage producers (#13, #52).
- **Exit:** the model's songs win or tie the rule writer in a blind listening test, and the cartridge replays them byte for byte.

### Wave 17: decisions and agents
- Decision policies (#78), first-token tool choice (#27), the agent studio (#14), more Vanishing Act tricks (#55), museum and orbit control comparisons (#4, #5). The host reference of the assistant's turn machine and its sealed agent benchmark (#139). Multiplication-free models and on-console learners (#151).
- **Exit:** each policy beats its authored control in a matched controller replay, with solutions and scores unchanged with the model off.

### Wave 18: the text flagship
- Harbor-2 chat (#76), then the Elite tier (#90) with the flagship assistant at both board sizes (#149, D25): shape frozen only after the kernel receipts and the routing bake-off (#131). Context policy, ROM prefixes and long-context evals (#25, #26, #18). Midnight Desk (#6). Japanese text (#80).
- **Exit:** Harbor-2 beats `stories260K` on the sealed paired-fact and domain sets, runs on the HiROM board at a measured speed with its parity tier, and Midnight Signal ships it as an option beside the stock model.
- **Flagship gate:** Harbor Almanac passes the sealed agent benchmark on the integer model with rules-only and model-off controls. Both board sizes pass cartridge parity on both cores (#139, #149, #157, D25).

### Wave 19: the games, finished
- The remaining Super games (#9, #10, #11), the maker and playtest kit (#19, #20), the Idea Machine (#69), a wait companion (#97), the controls pass (#102), cancel races (#101) and boot time (#103).
- **Exit:** every cartridge in the catalog has a controller replay, a byte-exact capture, a save-cut test where it saves, and a playtest script.

### Wave 20: hardware, regions and release
- A recorded physical console run of the frozen images. Japan, North America and PAL qualification (#68). Preflight and native auditor (#16, #17). The release gate (#49). CI as a Rust verb (#98).
- A second bug hunt, a second security review and a measured optimization pass. Each speed has its parity tier.
- **Exit:** physical token IDs and CRC match the emulator receipts on a recorded setup, and `v1.0.0` is tagged.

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
