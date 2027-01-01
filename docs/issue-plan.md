# Open issue work plan

Snapshot of all **96 open issues** on 2026-12-18, with the five opened after it added under [Opened since the snapshot](#opened-since-the-snapshot) on 2027-01-01, for 101 open issues. Each issue appears once below in its next working wave. The linked issue retains its full acceptance criteria. The [delivery history](delivery-plan.md) tracks earlier implementations. The first screen of the [roadmap](../ROADMAP.md) gives the current order. Check the [live tracker](https://github.com/pueo-labs/tokens4snes/issues) before starting a new batch.

## Order of work

1. Keep dependency checks active while freezing tool, corpus and judge inputs. Preserve a reproducible failure alongside each passing control.
2. Exercise regional input and interrupted saves on existing cartridges while the context and precision experiments run. Carry only measured layouts into the candidate builds.
3. Reuse the same prompts, budgets and player tasks for each candidate. Label authored controls, trained models and deterministic test fixtures separately.
4. Verify games and return visits in both emulators before player studies. Obtain rights, hardware records and owner decisions for any wider release. Source releases can document intermediate results.

| Wave | Open | Start here |
|---|---:|---|
| 23 | 1 | [Build health](#wave-23) |
| 24 | 9 | [Assistant tools and cards](#wave-24) |
| 25 | 12 | [Training and evaluation](#wave-25) |
| 26 | 2 | [Regional and save compatibility](#wave-26) |
| 27 | 13 | [Context and model costs](#wave-27) |
| 28 | 9 | [Assistant applications](#wave-28) |
| 29 | 22 | [Pictures, speech and music](#wave-29) |
| 30 | 21 | [Games and maker tools](#wave-30) |
| 31 | 5 | [Release decisions](#wave-31) |

## Wave 23

### Build health

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#259](https://github.com/pueo-labs/tokens4snes/issues/259) | Update both dependency graphs and reproduce the LLVM failure against the latest CubeCL release by 2027-01-07. | Clean lock resolution, both audits and all four GPU engine builds. Retain the upstream link until resolved. |

## Wave 24

### Tool traces

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#138](https://github.com/pueo-labs/tokens4snes/issues/138) | Generate executable traces from a frozen task split and inject a wrong argument into each positive. | Publish split hashes, replay counts, rejection reasons and wrong writes by tool. |
| [#139](https://github.com/pueo-labs/tokens4snes/issues/139) | Seal turn transcripts before changing the dispatcher. Include interruption, refusal and resume. | Compare each emitted event, state digest and mutation with the Rust turn machine. |
| [#140](https://github.com/pueo-labs/tokens4snes/issues/140) | Round-trip every speaker, slot and tool through wire v2 on cart and host. | Zero decode differences. Reject truncation, reserved IDs and surplus arguments before dispatch. |
| [#144](https://github.com/pueo-labs/tokens4snes/issues/144) | Feed the same ambiguous requests to rules, first-token and hybrid routing. | Report paired accuracy, abstentions and unintended mutations at equal prompt cost. |
| [#27](https://github.com/pueo-labs/tokens4snes/issues/27) | Contrast first-token ranking with full action phrase likelihood on held-out collision cases. | Publish disagreements by action plus a direct-answer and rules baseline. |

### Cards and shortcuts

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#14](https://github.com/pueo-labs/tokens4snes/issues/14) | Replay the frozen calls in Agent Studio under active display and pad input. | Record H/V latches, accepted arguments, recovered errors and screen evidence on both cores. |
| [#146](https://github.com/pueo-labs/tokens4snes/issues/146) | Rebuild the card collection from a pinned eligible Wikidata slice. Insert stale, conflicting and absent facts. | Repeatable index hash, ROM bytes, top-k recall, citations and unsupported answer rate. |
| [#147](https://github.com/pueo-labs/tokens4snes/issues/147) | Edit a typed prefix during a speculative read, including a cursor move and cancellation. | Cold and reused next IDs agree. Count discarded work and measure time to a useful answer. |
| [#148](https://github.com/pueo-labs/tokens4snes/issues/148) | Give the same transcription prompts to four keyboard layouts in counterbalanced order. | Report corrections, pad presses, completion and observed player preference against typing-sim. |

## Wave 25

### Training inputs

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#39](https://github.com/pueo-labs/tokens4snes/issues/39) | Build a small student from a local corpus and import the result into a fresh stock build. | Archive the recipe and digest. Replay fixed IDs after export and reject a damaged checkpoint. |
| [#71](https://github.com/pueo-labs/tokens4snes/issues/71) | Repeat a fixed training step and checkpoint restart across GPU engines and a second vendor. | Report device, memory, loss tolerance, restart differences and fallback behavior. |
| [#86](https://github.com/pueo-labs/tokens4snes/issues/86) | Pick one small export and one failing input per model family and link them to the product test. | Every promoted family has an owner decision, data provenance and a reproduced integer score. |
| [#121](https://github.com/pueo-labs/tokens4snes/issues/121) | Run shape and activation extremes through the generic integer reference and exporter. | Layer and logit digest agreement for every supported shape, with saturations counted. |
| [#125](https://github.com/pueo-labs/tokens4snes/issues/125) | [CUDA repeats](models/assistant.md#loss-readback-and-optimizer-layout-125) match within each cadence. Hold clipping arithmetic fixed and vary synchronization alone. | Compare checkpoint hashes, per-step distributions and peak memory with identical weights and optimizer state. |
| [#126](https://github.com/pueo-labs/tokens4snes/issues/126) | Stream mapped windows across shard ends and resume partway through a batch. | Match sample order and hashes to an eager loader. Reject truncated and stale indices. |
| [#128](https://github.com/pueo-labs/tokens4snes/issues/128) | Branch cooldowns from the same warmup-stable checkpoint at several budgets. | Compare predicted ranking to completed runs and reproduce the optimizer trace after resume. |
| [#129](https://github.com/pueo-labs/tokens4snes/issues/129) | The overnight queue stopped before either sweep. Run successive halving with a 375-update first rung and a full 3,000-update control on the same seeded candidates. | Record eliminated winners, shared process memory and final rank correlation. |

### Corpus and tokenizer

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#134](https://github.com/pueo-labs/tokens4snes/issues/134) | Deduplicate eligible sources before assigning split, quality weight and rewrite status. | Publish split overlap audit, source licenses, per-source ablations and held-out loss. |
| [#135](https://github.com/pueo-labs/tokens4snes/issues/135) | The [one-hour comparison](models/assistant.md#one-hour-budget-on-saved-runs) favoured distillation on only one of two seeds in both float and host integer scores. Match supervised and distilled cooldowns within the same time budget before expanding the teacher. | Log seed variance, teacher digest, student BPB and sealed task deltas. |
| [#136](https://github.com/pueo-labs/tokens4snes/issues/136) | Train chat merges against fixed English, Japanese and wire fixtures. Exercise all control IDs. | Round-trip input bytes, compare token lengths and account for every cartridge table change. |
| [#137](https://github.com/pueo-labs/tokens4snes/issues/137) | The [fixed panel](models/pilot-panel.md) found no correct learned answers in 32 positions. Check longer replies separately and validate any judge independently before promotion. | Record both presentation orders and ties for pairs. Report integer answers, visible text, elapsed fields and failures on both cores. |

## Wave 26

### Display and regions

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#68](https://github.com/pueo-labs/tokens4snes/issues/68) | Replay DMA, speech, busy input and overscan at both timings, then repeat on identified regional consoles. | Per-region video, language and save results with board, console and capture setup. |
| [#263](https://github.com/pueo-labs/tokens4snes/issues/263) | [Finished pictures](verification.md#colour-math-experiment-on-the-finished-scene-263) now have a dark-floor guard for ink and water-only reflections. Try the band during active picture inference. | Check inference parity, field cost and legibility on both cores. Collect blind preferences before adoption. |
| [#82](https://github.com/pueo-labs/tokens4snes/issues/82) | Move a picture, song, text and pitch between supported slots and across language builds. | Per-store cut recovery, stale version rejection, no cross-slot writes and physical SRAM receipts. |

## Wave 27

### Context and memory

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#1](https://github.com/pueo-labs/tokens4snes/issues/1) | At positions 0, 84 and 255 compare SlowROM and FastROM layers and tokens. Fill both the 256 and 512 lanes. | Two-core T1/T2 receipts, clean full indicators, audited HDMA targets and measured confirm-to-fragment waits. |
| [#6](https://github.com/pueo-labs/tokens4snes/issues/6) | Restore the persona after interruption and drive a full 256-position conversation against cold replay. | Compare the prefix IDs and final screen. A foreign build must reject the cache and keep the character in scope. |
| [#18](https://github.com/pueo-labs/tokens4snes/issues/18) | Repeat long-position DRY sampling after restoring only saved IDs and sampler state. | Match the Rust continuation and reconstructed KV byte for byte. Label the reset work as replay. |
| [#24](https://github.com/pueo-labs/tokens4snes/issues/24) | The candidate comparison (`eval --candidate-float`) now prints a paired by-story interval. Extend the [300-story comparison](context-study.md) with longer tails and Qwen sampler controls. | Publish BPB, per-bin counts, KL and candidate hashes. Separate activation math and ceilings for each checkpoint. |
| [#25](https://github.com/pueo-labs/tokens4snes/issues/25) | DMA a digest-bound prefix for each scene and deliberately swap the model, tokenizer and position rule. | Verify 32 next IDs against cold fill on both cores. Reject every stale binding. |
| [#26](https://github.com/pueo-labs/tokens4snes/issues/26) | Use the [equal-byte controls](context-study.md) to test turn eviction in chat, scene, ledger and tool modes. | Check anchors, protected outputs, state card survival and memory peaks on overflow. |
| [#145](https://github.com/pueo-labs/tokens4snes/issues/145) | Replace the fixture anchor with a digest-bound learned state. Re-run the [Ferry cuts](verification.md#assistant-recipes-recurrent-state-sram-and-morning-ferry-142-143-145-76-149-150-90-158) with versioned notes. | Record recall and invented facts separately, full state parity after undo and replay from each torn write. |

### Candidate costs

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#122](https://github.com/pueo-labs/tokens4snes/issues/122) | [Three 250-update pairs](models/assistant.md#three-calibrated-pairs-at-250-updates-122) cleared the clamp check. Only one favoured QAT. Complete the 0 and 1,000 update controls at 8,8,9. | Require CLI logit and export parity. Compare host integer BPB, clamp counts and paired family intervals before native replay. |
| [#123](https://github.com/pueo-labs/tokens4snes/issues/123) | The [frozen controls](models/assistant.md#ternary-controls-for-the-next-study-123) isolate the output, FFN value path and gate. Follow with matched cold and warm training after #122. | Match token count, seed, order and shape. Check exported integer scores and clamps, then measure native packing, scale reads and bank costs. |
| [#130](https://github.com/pueo-labs/tokens4snes/issues/130) | [Boundary tests](verification.md#recall-at-the-window-boundary) cover split state and 16 or 64 slots. All short-run arms abstained. Train longer and add a cleared game dialogue. | Compare exact, stale and unseen answers, fixed-point saturation, native cost and continuation equality. |
| [#131](https://github.com/pueo-labs/tokens4snes/issues/131) | Run X1 at matched active cost and ROM, then X2 with frozen and trainable routing after quantization. | Publish expert usage, collapse cases, fallback rank and per-task loss against dense and lookup controls. |
| [#132](https://github.com/pueo-labs/tokens4snes/issues/132) | Both late [toy cooldown intervals](verification.md#paired-lookup-cooldowns) include zero. At fixed training budget exchange expert bytes for projections, lookup experts or n-gram tables. | Give per-family intervals and choose memory allocations from measured accuracy and read costs. |
| [#133](https://github.com/pueo-labs/tokens4snes/issues/133) | Run P1 and P2 for four and five trits per byte at equal ROM, including constrained accumulator training. | Show T0 table setup and per-row costs on both cores, slow-bank reads, quality and the owner's choice. |

## Wave 28

### Assistant candidates

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#76](https://github.com/pueo-labs/tokens4snes/issues/76) | Train Harbor-2 on cleared dialogue with a frozen validation split and one sealed evaluation. | Model card, signed-off source list, paired-fact results and exact packed replay on both cores. |
| [#90](https://github.com/pueo-labs/tokens4snes/issues/90) | Recompute the elite budget from measured kernels, then search viable wider and deeper shapes. | Verify the mirror and WRAM limits, blind preference over Fast and one playable ambient use. |
| [#142](https://github.com/pueo-labs/tokens4snes/issues/142) | Run the reply-mask study through known-fact filtering and contradictory-card examples. | Show loss on calls, zero loss on injected results and paired faithfulness by ablation. |
| [#143](https://github.com/pueo-labs/tokens4snes/issues/143) | Apply verifier rejection sampling before preference training and controlled GRPO. | Compare held-out effects with random labels and rewards. Record likelihood displacement and retain failed arms. |
| [#149](https://github.com/pueo-labs/tokens4snes/issues/149) | Freeze the routing, storage and tokenizer decisions before building both flagship siblings. | Full-turn parity including calls, identical save semantics and Fast versus Quality results on the same sealed tasks. |
| [#150](https://github.com/pueo-labs/tokens4snes/issues/150) | Compare the dense recurrent writer with routed Quality and authored replies at matched length. | Account for plans, discarded tokens, restarts and saves in the overnight budget. Blind-rank the results. |
| [#157](https://github.com/pueo-labs/tokens4snes/issues/157) | Collect twenty real desk tasks against paper plus calculator and replay each tool path with generation disabled. | Whole-turn T2, correct completion times, false stamps and refusals, plus unprompted returns after day three. |
| [#158](https://github.com/pueo-labs/tokens4snes/issues/158) | Use the six [authored letters](playtest.md#morning-ferry) as controls for trained replies. Run the seven-night battery trial. | Check all resumed IDs, zero invented facts, blind matching of at least 70% and a fourth letter from at least 60%. |
| [#205](https://github.com/pueo-labs/tokens4snes/issues/205) | Connect Rune to real generation and tool events. Scroll back during a long answer and interrupt it. | Stable viewport, visible new-text indicator, correct draft return and synchronized progress in both modes. |

## Wave 29

### Pictures

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#7](https://github.com/pueo-labs/tokens4snes/issues/7) | Start another painting during the idle turn and interrupt a gallery save at every byte. | Check mode before multiply, equal canvas CRCs for fixed seeds and complete pictures after cold replay. |
| [#72](https://github.com/pueo-labs/tokens4snes/issues/72) | Write the sibling-project comparison after both Fast and Quality caption suites are frozen. | Publish reproducible failures and a reviewed cross-project reference when authorized. |
| [#73](https://github.com/pueo-labs/tokens4snes/issues/73) | Train a one-pass planner on cleared captions with held-out spatial relations. | Model card, sealed placement accuracy, exact packed plans on both cores and authored baseline. |
| [#74](https://github.com/pueo-labs/tokens4snes/issues/74) | Withhold subjects from the object library and train a bounded shape writer. | Reproduce raster CRCs, reject invalid operations, measure blind recognition and log licenses. |
| [#75](https://github.com/pueo-labs/tokens4snes/issues/75) | Give the critic matched and swapped captions including count, color and relation errors. | Report per-error recall and ties against the rules checklist. Replay packed scores on both cores. |
| [#168](https://github.com/pueo-labs/tokens4snes/issues/168) | Run one-pad drawing and guessing rounds on both board sizes with approved sketch data. | Measure early naming at 60%, top-three recognition at 70% and rematches in three of four groups. |

### Speech

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#8](https://github.com/pueo-labs/tokens4snes/issues/8) | Overlap a real five-layer reply and speech, then repeat muted and cancel mid-line. | T2 IDs, caption equality, playback overlap and blind transcripts with the [rotated kits](voice-and-portrait.md). |
| [#77](https://github.com/pueo-labs/tokens4snes/issues/77) | Train phone, stress and duration prediction using cleared alignments and hold out unfamiliar words. | Lexicon coverage, per-word errors, exact packed output and uncued transcriptions including unknowns. |
| [#80](https://github.com/pueo-labs/tokens4snes/issues/80) | Freeze a Japanese split including long vowels, doubled consonants, digits and mixed scripts. | Native-speaker review of reading, accent and duration, plus byte-level replay on both cores. |
| [#166](https://github.com/pueo-labs/tokens4snes/issues/166) | Dial the bakery without captions. Compare silence and fillers and interrupt each playback stage. | Audit every output word, B cancellation, 75% transcription, 70% task completion and repeat calls. |

### Composition

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#13](https://github.com/pueo-labs/tokens4snes/issues/13) | Change genre, cancel and restart while the seeded sequencer and inference run together. | No lost beat across cores, matching token stream and checked sample space per pack. |
| [#40](https://github.com/pueo-labs/tokens4snes/issues/40) | Follow a fresh player from the first riff through their first backyard set. | Record unscripted completion, return to editing and recognition of the player's riff in the set. |
| [#41](https://github.com/pueo-labs/tokens4snes/issues/41) | Capture studio, transition and yard at native resolution and with overscan. | Check legibility and uninterrupted audio, then ask players which cues explained the transition. |
| [#42](https://github.com/pueo-labs/tokens4snes/issues/42) | Render matched-length rule, template and learned guitar takes at equal loudness. | Randomized rankings, repeat consistency, motif retention and logged out-of-range rejection. |
| [#43](https://github.com/pueo-labs/tokens4snes/issues/43) | Exercise editing, performance, return and reset in the volatile edition during playback. | Verify no SRAM use, repeatable event hashes and continuous beat at every state change. |
| [#52](https://github.com/pueo-labs/tokens4snes/issues/52) | Run an unattended set through each energy and transition state and record the mix. | Compare repetition and transition defects to a fixed arrangement in blind listening. |
| [#83](https://github.com/pueo-labs/tokens4snes/issues/83) | Compare topic, title and lick inputs with a template under the same scansion rules. | Cleared data, sealed meter and hook results, blind preference, packed replay and a model card. |
| [#152](https://github.com/pueo-labs/tokens4snes/issues/152) | Exercise every style pack with bar-line cues and a fixed random stream under CPU load. | Account for all 64 KiB of APURAM and match SPC700 note events to Rust across cores. |
| [#161](https://github.com/pueo-labs/tokens4snes/issues/161) | Run ten minutes under load, then counterbalance practice with a fixed loop for at least twelve musicians. | No lost beat or repeated four-bar bass line. Report preference, blinded authorship and week-two return. |
| [#169](https://github.com/pueo-labs/tokens4snes/issues/169) | Rebuild saved telegrams and compare learned and authored verses with recipients. | Exact events and tokens. Report name and occasion recognition with lyrics and by ear separately. |
| [#198](https://github.com/pueo-labs/tokens4snes/issues/198) | Test a second-press overwrite and every intervening SRAM store on the battery edition. | Old or new complete favorite, identical yard event hash, explicit edition decision and updated guides. |
| [#200](https://github.com/pueo-labs/tokens4snes/issues/200) | Log every candidate score while recording notebook poses, timeout and B fallback. | Two-core selected-ID parity, truthful status on each commit, rule-only control and blind listening. |

## Wave 30

### Interactive decisions

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#55](https://github.com/pueo-labs/tokens4snes/issues/55) | Repeat the same trick with predictive, distracted and fixed volunteers using hidden choice schedules. | Compare legal reveals, surprise, player explanation and requests to try again. |
| [#78](https://github.com/pueo-labs/tokens4snes/issues/78) | Evaluate helpers and opponents on identical seeds against fixed and random policies. | Publish legality, success and exploitability by game with exact integer decision traces. |
| [#159](https://github.com/pueo-labs/tokens4snes/issues/159) | Teach one response, reverse the rewards, power off mid-lesson and revisit the bird. | Compare visible lesson history with SRAM, recovery, reversal and a player explanation. |
| [#160](https://github.com/pueo-labs/tokens4snes/issues/160) | Repeat an opening until the rival adapts, then reverse and start a new bout. | Check legal counters, adaptation and reset against a fixed rival. Record rematches. |
| [#162](https://github.com/pueo-labs/tokens4snes/issues/162) | Use both pads with simultaneous answers, an unavailable question and a disputed card. | Verify tie order, uninterrupted pacing, scores and the exact evidence behind each ruling. |
| [#170](https://github.com/pueo-labs/tokens4snes/issues/170) | Plant correct, stale, contradicted and unsupported copy, then challenge it with matching cards. | Record caught errors, false challenges and whether players can justify each correction. |

### Return visits

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#2](https://github.com/pueo-labs/tokens4snes/issues/2) | Extend the bilingual night watch beyond the short relay. Interrupt a live line and return at dawn. | Match both endings, filed IDs and second-visit callbacks with the authored run. Test clue recall. |
| [#264](https://github.com/pueo-labs/tokens4snes/issues/264) | Bake eight views of the bell loft into a shared tile set and compare the turn with a static view on the same clue. | CHR, VRAM and DMA bytes per turn, worst frame, input-to-reveal latency and a controller replay on both cores. |
| [#4](https://github.com/pueo-labs/tokens4snes/issues/4) | Give a new case to a player who inspected exhibits in a different order. Turn the object between steps. | Check unique solutions, archived clues and guard behavior after a reboot and during live generation. |
| [#9](https://github.com/pueo-labs/tokens4snes/issues/9) | Alternate rooms, save competing sets, then play the same introductions with longer live tags. | Prove room isolation and timing. Blind-rank club tags against the authored takes. |
| [#10](https://github.com/pueo-labs/tokens4snes/issues/10) | Add a cancellable live rumor to the [31-history village](playtest.md#low-water). Contradict spring on purpose. | Keep all 155 authored views and 310 cut checks green. Reject the lie and blind-test speaker and season recall. |
| [#11](https://github.com/pueo-labs/tokens4snes/issues/11) | Connect a spoken segment to the music bed and append to the broadcast log during inference. | Reproduce the counter and codes, T2 under playback, all torn appends and a second listening session. |
| [#163](https://github.com/pueo-labs/tokens4snes/issues/163) | Schedule a forgotten word after several visits and interrupt its spoken prompt. | Record recall versus fixed spacing, no answer leakage and exact restored due cards. |
| [#164](https://github.com/pueo-labs/tokens4snes/issues/164) | Counterbalance a fifty-word diary entry on the grid and predictive desk. Export after revisions. | Verify text bytes and consent on every rewrite. Measure time, chip acceptance and perceived authorship. |
| [#167](https://github.com/pueo-labs/tokens4snes/issues/167) | Replay a saved tale after altering a token, seal or build binding, including a clean second viewing. | Show the damaged state before reuse, regenerate exactly and test whether viewers understand the seal. |
| [#222](https://github.com/pueo-labs/tokens4snes/issues/222) | Have fresh players enter a clue, leave, then return and cross-examine witnesses in a different order. | Verify witness scores, retained evidence and endings. Record unsupported accusations and unaided solves. |

### Maker and routes

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#3](https://github.com/pueo-labs/tokens4snes/issues/3) | Have an independent maker relocate a Notice Board clue and change the waiting activity. | Rebuild offline, reroute by screen and verify both endings with unchanged inference code. |
| [#20](https://github.com/pueo-labs/tokens4snes/issues/20) | Run a second-author trial from a clean scaffold through lineage import, local edits and packaging. | Save the source diff, repeatable build hashes, diagnostics for a broken clue and an unaided replay. |
| [#69](https://github.com/pueo-labs/tokens4snes/issues/69) | Generate several pitches for the same constraints and take one through the maker. | Blind-rank usefulness and novelty, then reproduce the selected pitch in a working project. |
| [#70](https://github.com/pueo-labs/tokens4snes/issues/70) | Extend the [declarative movie test](route-finder.md) beyond Low Water to the remaining catalog, including held-out edits. | For each ROM, verify a fresh two-core replay, annotate frames and compare the scripted path under the TAS label. |
| [#79](https://github.com/pueo-labs/tokens4snes/issues/79) | Train a pitch model on cleared source material with duplicate themes held out. | Compare against templates blind, report copied concepts and match the packed model on both cores. |
| [#165](https://github.com/pueo-labs/tokens4snes/issues/165) | Extend the five-scene book to six scenes and plant unreachable, inconsistent and endless branches. | Reject all three faults, round-trip SRAM and measure independent author and reader completion in 45 minutes. |

## Wave 31

### Release decisions

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#23](https://github.com/pueo-labs/tokens4snes/issues/23) | Budget the [packed Qwen control](context-study.md) with bank padding, scratch and integer activations, then replay one layer. | Show loss and mismatch by operation, maximum WRAM and ROM, and a clear fit decision before a cartridge claim. |
| [#49](https://github.com/pueo-labs/tokens4snes/issues/49) | Review every new asset against its source license and the separate publication checklist. | Inventory and preview checks pass. Require explicit rights and distribution approval before attaching a binary. |
| [#154](https://github.com/pueo-labs/tokens4snes/issues/154) | Extend the [local CPU resumption trial](models/training-playbook.md#save-between-evaluations) to a local Linux GPU, including a verified corpus and tune-cache bundle. Keep rental parked. | Uninterrupted and resumed hashes, device and driver record, no teacher text in the bundle and no spend. |
| [#156](https://github.com/pueo-labs/tokens4snes/issues/156) | Map every model family to one playable application on each board, with a model-off control. | Report used bytes, supported modes, replay links and owner-reviewed gaps in the slate. |
| [#171](https://github.com/pueo-labs/tokens4snes/issues/171) | Present the measured packing, controller, data, edition, publication and hardware choices to the owner. | Record each decision and its evidence. Keep 1.0 pending regional hardware and owner sign-off. |

## Opened since the snapshot

| Issue | Next change or experiment | Evidence to collect |
|---|---|---|
| [#281](https://github.com/pueo-labs/tokens4snes/issues/281) | Research sweep. Its three proposals are filed as #282 (closed), #283 and #284. | None of its own. Track the children. |
| [#283](https://github.com/pueo-labs/tokens4snes/issues/283) | The `T4SR` v1 bench and `console-receipt` verifier are on main. Capture a `.srm` from a physical console with a flash cart. | A verified receipt under the console receipts section of the verification notes, with console, region, cart and firmware recorded. |
| [#284](https://github.com/pueo-labs/tokens4snes/issues/284) | Add the shared-gain RMSNorm option and its tests. Queue the matched pair beside the #123 arms. | Three seeds per arm, integer scores and the 0.02 BPB bar. Runs wait for the GPU machine. |
| [#286](https://github.com/pueo-labs/tokens4snes/issues/286) | The animated Bell Below scene and `animated-mystery-check` are on main. Add a normal-speed capture with audio. | Capture route and digest, then a short player comparison of the static and animated scenes. |
| [#287](https://github.com/pueo-labs/tokens4snes/issues/287) | Build one Mode 7 perspective floor driven by the committed Pulse Deck sequencer position. | Worst-frame HDMA and DMA bytes, unchanged audio events on both cores and a reduced-motion mode. |
