# Delivery plan for the open issues

Audit of [main at 7328fb5](https://github.com/pueo-labs/tokens4snes/tree/7328fb5) on 2026-12-14, covering **121 open issues and 64 comments**. Each issue has one primary row below. The row gives the next piece of evidence to obtain. The linked issue keeps its full acceptance criteria. Read [the roadmap](../ROADMAP.md#waves) for the release gates and [the model program](models/model-program.md) for the two board profiles.

## What to do first

1. **Make a return visit matter.** Use [the unattended replay](watch-check.md) on the current pond and songwriter. First change one pond encounter. A distant call comes from a place the player can find. Moving slowly lets the player see the animal responsible. Scaring it sends the animal somewhere else and leaves a readable clue. Return later, find its trail and change the outcome. Give the same information visually with sound off. Leave the rest of the pond alone until someone can explain the encounter without coaching.
2. **Make one active game worth replaying.** Give Comet Dispatch a forecast, competing deliveries, a consequence visible on the next orbit and a recovery route. Require a second viable strategy before extending the campaign. Keep the old perfect route as a control. A readable loss and a voluntary second try matter more here than adding another ending.
3. **Make one tool worth keeping.** In T4S Chat, ask Rune for a calculation, switch to a different conversation with Rune and start a note. Back out, recover the draft, confirm the note once and pick up the original calculation. Test mistaken operands, unsupported requests and conflicting context. Preserve the direct calculator. Give a learned proposal credit only when it improves correct completed tasks.
4. **Protect the experiments.** In parallel with those player tests, repair judge resume and export filtering, prove queue recovery and freeze family splits. Then spend the next local training slot on one failing case family with a matched control. Do the slow-bank token experiment before a large architecture sweep.

Treat these as a queue. Keep one player change and one independent measurement or tool change in review at a time. The cartridge side owns controls, presentation and scene state. The ML side owns Rust references, fixtures, challenger policies and measured comparisons. Agree on one input trace and one observable consequence before changing both sides. Merge small green revisions, replay on the integrated tree, post the evidence on the issue and retire only the acceptance items it covers.

## What counts as progress

| Experience | Counterfactual to run | Evidence needed before expansion |
| --- | --- | --- |
| Active play | Same scene, seed, challenge and sound. Swap only the learned decision for strong authored play and for the model-off fallback. | A new player can predict a consequence, recover and choose to play again. Count distinct successful strategies, avoidable losses and retries. Review where the policy changed a decision and the next visible state. |
| Utility | Same task and pad, direct controls versus rules versus a proposed action. | Compare final state, wrong writes, refusals, presses, time to useful result and cancellation. Any unconfirmed persistent change blocks promotion. Test independent conversations with one speaker as well as different speakers. |
| Long viewing | Same seed, unattended and with a visitor. Pair the current score or event rules with one learned choice and an ablation that forgets earlier events. | Check clocks and output first, then review spaced samples and full transitions blind. Ask what returned, what changed, why and whether the viewer would leave it running. Different bytes alone do not establish variety. |

The [MDA framework](https://aaai.org/papers/ws04-04-001-mda-a-formal-approach-to-game-design-and-game-research/) links rules, behavior and player experience. Record all three for a change. [Generative Agents](https://arxiv.org/abs/2304.03442) tested the contribution of memory and planning. On the pond, compare a tiny record of the last encounter with a cleared record while holding the seed fixed. [Music Transformer](https://magenta.tensorflow.org/music-transformer) illustrates motif recurrence at multiple scales. For the songwriter, compare phrases, returns with a changed arrangement and exact repeated scores separately. These are experiment designs for this console. None of those papers establishes an SNES result.

**A proposed unattended trial.** Start with one whole concert or one encounter. Then run 20 minutes, 2 hours, 8 hours, 24 hours and 72 hours continuously, offline, on each core. Stop at the first failed stage. Keep a digest, worst gaps and small clips around transitions. Inspect a 16-bit clock wrap, an interrupted event, a visit near a transition and a reset. On battery titles interrupt each save phase and check the previous or new complete state. On session titles expect a clean restart. Record seeds, ROM and core hashes, region, controller history, actual emulated time and wall time. No clock chip or host service is required. Continuous execution, a convincing performance and enjoyment are separate results.

**A proposed evaluation rule.** Write down the primary outcome, smallest useful improvement, hard failure cases, baseline and split before training. Keep siblings, rewrites, seeds and paraphrases in the same family. Tune on development families. Report counts, paired changes and uncertainty by held-out family, including ties and failures. A tiny panel can reveal a design problem. Reserve claims of superiority for an adequately powered comparison. As in [tau-bench](https://arxiv.org/abs/2406.12045), test the resulting state and repeated success. For example, 9 of 10 correct one-off actions can hide a single task that fails every time. Report per-task repeat reliability alongside the pooled result. A failed sealed run stays in the record. Move to a new holdout after inspecting its cases.

## Wave 12. Make the current cartridges testable

These are baseline and playtest tasks on existing titles. A passing route is the starting point for each comparison. Prototype changes now, then qualify model replacements in their family wave.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#100](https://github.com/pueo-labs/tokens4snes/issues/100) | Receipt freshness | Check the Comet guide against the canonical row and replay. Extend planted stale-ROM, unchanged-picture and stale-coverage failures across the remaining guides. |
| [#98](https://github.com/pueo-labs/tokens4snes/issues/98) | Local CI | Port remaining workflow logic into the Rust runner, preserve both independent core jobs and report per-case costs and first failures. |
| [#19](https://github.com/pueo-labs/tokens4snes/issues/19) | Playtest harness | Add continuous released-pad runs, then join and leave during an event. Extend mixed-pad routes and game-specific Mode 7 checks beyond the existing fixtures. |
| [#102](https://github.com/pueo-labs/tokens4snes/issues/102) | Controls | Extend opening coverage to late screens, destructive chords, held inputs through transitions, cancellation and recovery on every cart. |
| [#101](https://github.com/pueo-labs/tokens4snes/issues/101) | Commit races | Press B one field before, on and after token commit. Compare transcript, cache and saved IDs on every live path. |
| [#103](https://github.com/pueo-labs/tokens4snes/issues/103) | Cold boot | Separate reset to visible from reset to controllable. Plant a corrupt bank before shortening validation. |
| [#44](https://github.com/pueo-labs/tokens4snes/issues/44) | Scene budgets | Measure worst simultaneous sprites, scanline overflow, VRAM transfers and audio service on actual transitions with inference active. |
| [#207](https://github.com/pueo-labs/tokens4snes/issues/207) | TURTLE | Slow first movement and held repeat. Map an audible call and a silent clue to a discovery, persistent consequence within the session and re-entry. Compare a small policy to pond rules. |
| [#5](https://github.com/pueo-labs/tokens4snes/issues/5) | Comet Dispatch | Extend the short perfect route into competing orders and recovery. Replay an advisory change that affects the next choice. Qualify the orbital display against arithmetic traffic. |
| [#55](https://github.com/pueo-labs/tokens4snes/issues/55) | Vanishing Act | Teach the cue without text or sound, allow recovery, then compare volunteers blind on unseen tricks. Preserve a solution with every policy. |
| [#40](https://github.com/pueo-labs/tokens4snes/issues/40) | A Good Measure | Observe a first riff through an encore and a voluntary return. Check interruptions, comfortable rests and whether the player recognizes their contribution. |
| [#41](https://github.com/pueo-labs/tokens4snes/issues/41) | Studio and concert | Review the guitarist, gestures, readable lyrics and studio to yard transition at native resolution and viewing distance. Replay the busiest change. |
| [#43](https://github.com/pueo-labs/tokens4snes/issues/43) | Song session | Verify the volatile songbook, band timing, pause, encore, rest and cold reset through multiple sets. Keep the base edition session-only. |
| [#156](https://github.com/pueo-labs/tokens4snes/issues/156) | Slate review | Compare T4S Chat (#205), Comet Dispatch (#5) and TURTLE (#207) before multiplying editions. Require a reproducible controller route, evidence for the model's role and a reason to return for each proposed title. |

## Wave 13. Establish the costs before choosing a shape

**Run discipline.** Use the Rust tools, one local 4090 job at a time, data and training artifacts under `E:\ML`. Keep corpus identities, commands and results in receipts. Use CPU references and both emulators for independent checks. Train new game models from eligible material. Preserve the published story model as a diagnostic control. Quarantine earlier share-alike mixtures from shipping pending the recorded decision. Keep commercial reference screens out of training, fixtures and redistribution.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#86](https://github.com/pueo-labs/tokens4snes/issues/86) | Model index | Keep one status per family with current artifact, control, worst observed failure, evidence tier and next experiment. Separate host candidates from cartridge builds. |
| [#39](https://github.com/pueo-labs/tokens4snes/issues/39) | Model maker | Turn the existing trainer decision into a repeatable opt-in recipe from an eligible source through packing, scoring and replay. |
| [#71](https://github.com/pueo-labs/tokens4snes/issues/71) | Rust GPU backends | Use CUDA as the measured local baseline. Verify loss and update agreement on actual alternate hardware before claiming equivalent support. |
| [#124](https://github.com/pueo-labs/tokens4snes/issues/124) | Serial queue | Kill a runner with a surviving child. Require exclusion until the child releases the lock, reconcile the full journal and test explicit restart without duplicate work. |
| [#127](https://github.com/pueo-labs/tokens4snes/issues/127) | Run provenance | Record hardware, segment ancestry, corpus, tokenizer, code, seed and outputs. Reconstruct a resumed run and reject mismatched manifests. |
| [#126](https://github.com/pueo-labs/tokens4snes/issues/126) | Mapped corpus | Compare exact windows, masks and losses before changing shuffle order. Measure resident memory and cold reads. |
| [#125](https://github.com/pueo-labs/tokens4snes/issues/125) | GPU overhead | Profile a real forward, backward and AdamW update. Isolate transfers and launches. Require matched loss and optimizer state. |
| [#128](https://github.com/pueo-labs/tokens4snes/issues/128) | Schedules | Fork cooldowns from one saved state at matched work, validate restart equivalence and learning-rate history. |
| [#129](https://github.com/pueo-labs/tokens4snes/issues/129) | Small sweeps | Only after restart and scheduling work, compare successive halving against full controls, including winners wrongly discarded. |
| [#88](https://github.com/pueo-labs/tokens4snes/issues/88) | Sealed sets | Pin family IDs, digests, leakage checks, scoring rules and sample-size rationale separately for every model family. |
| [#111](https://github.com/pueo-labs/tokens4snes/issues/111) | Judge resume | Key decisions by content and judge settings. Reject reordered, missing, duplicate and malformed results. Resume a killed run exactly. |
| [#112](https://github.com/pueo-labs/tokens4snes/issues/112) | Teacher exports | Parse whole facts and game constraints. Plant true prefixes followed by false claims, invalid slots and wrong-language output. |
| [#134](https://github.com/pueo-labs/tokens4snes/issues/134) | Assistant mix | Inventory each source first. Compare weighting, rewrites and cooldown on the same eligible base with protected development families. |
| [#137](https://github.com/pueo-labs/tokens4snes/issues/137) | Judge validation | Compare blinded local judgments to owner labels, including disagreement and abstention, before using the judge to select data. |
| [#135](https://github.com/pueo-labs/tokens4snes/issues/135) | Distillation | Compare a shared-vocabulary local teacher with hard targets at equal student work. Verify stored targets and score the integer student. |
| [#136](https://github.com/pueo-labs/tokens4snes/issues/136) | Tokenizer | Compare bytes, merges, coverage, total tokens per turn and round trips on both languages. Reserve provisional wire symbols, then freeze with the codec. |
| [#121](https://github.com/pueo-labs/tokens4snes/issues/121) | Integer reference | Reproduce stock logits, cache and scoring. Extend shapes with boundary, tail and overflow cases before new training objectives. |
| [#122](https://github.com/pueo-labs/tokens4snes/issues/122) | Int8 training | Gate simulated quantization against the integer path with zero mismatches on the agreed vectors, including rounding ties. |
| [#123](https://github.com/pueo-labs/tokens4snes/issues/123) | Ternary and two-bit | Compare float warm starts with matched low-bit runs. Check packing, activation limits and the integer loss delta. |
| [#94](https://github.com/pueo-labs/tokens4snes/issues/94) | Single rounding | Implement the native path beside the existing control, prove signed boundaries and compare T1, T2 and T3 before changing defaults. |
| [#96](https://github.com/pueo-labs/tokens4snes/issues/96) | Stage attribution | Ablate float, quantization, reference and cartridge stages on paired cases. Publish family intervals and first divergence. |
| [#104](https://github.com/pueo-labs/tokens4snes/issues/104) | Package ABI | Start with synthetic and stock-shape fixtures. Reject bad family, range, offset, alignment, digest, truncation and bank-crossing cases. |
| [#105](https://github.com/pueo-labs/tokens4snes/issues/105) | Board maps | Build real 4 MiB HiROM and 6 MiB ExHiROM layouts. Verify reset vectors, mirrored windows, checksum, SRAM and far-bank reads. |
| [#87](https://github.com/pueo-labs/tokens4snes/issues/87) | Native kernel | Extend isolated T0 tables and projections to one complete interruptible recurrent token, including setup, routing, tails, audio and display. |
| [#45](https://github.com/pueo-labs/tokens4snes/issues/45) | Paired queries | Compare reused K/V loads at identical logits and cache bytes. Include packing, tails and bank traffic in the measured result. |
| [#130](https://github.com/pueo-labs/tokens4snes/issues/130) | Recurrent family | Train a small gated recurrence. Match state bytes through long sequences, resets and integer saturation before scaling. |
| [#131](https://github.com/pueo-labs/tokens4snes/issues/131) | Routing | Run X1 and X2 on a small provisional four-weight proxy. Measure expert balance, active work, route flips and quality with two seeds on deciding arms. |
| [#133](https://github.com/pueo-labs/tokens4snes/issues/133) | Packing decision | Use that proxy for P1 and P2 and the native measurement for cost. Decide at equal ROM budgets before freezing either final model. |
| [#180](https://github.com/pueo-labs/tokens4snes/issues/180) | Low-rank binary | Compare rank, intermediate precision, setup, active bytes, error and total clocks against the measured ternary row. Stop if dominated. |
| [#132](https://github.com/pueo-labs/tokens4snes/issues/132) | Capacity alternatives | Price indexed projections, lookup experts and n-grams including index bytes, miss paths and coverage. Advance only a useful gain at fixed budget. |
| [#23](https://github.com/pueo-labs/tokens4snes/issues/23) | Historical Qwen proposal | Keep as a research comparator under D18 and D25. Close by recorded disposition or require an actual mapped build and supported-context replay before promotion. |

**Why this order.** [Integer-only inference](https://openaccess.thecvf.com/content_cvpr_2018/papers/Jacob_Quantization_and_Training_CVPR_2018_paper.pdf) motivates testing the deployed arithmetic during training. [BitNet b1.58](https://arxiv.org/abs/2402.17764) motivates the ternary alphabet. [Switch Transformers](https://jmlr.org/beta/papers/v23/21-0998.html) motivates measuring stored and active parameters separately. The local [capacity derivation](models/capacity-math.md) controls this design. Five trits have 243 patterns and fit as codes in one byte. A direct byte offset into a 16-bit table reaches only 128 aligned entries. Four trits need 81 entries, five need 243. At width 192 the four-trit table alone needs `48 * 81 * 2 = 7,776` bytes of the 8,192-byte mirror. Measure live scratch and the cost of rebuilding before choosing a format. Keep three as a fallback. A larger parameter count has no independent pass criterion.

**Hardware gate.** [SNES timing](https://snes.nesdev.org/wiki/Timing) and [multiplier registers](https://snes.nesdev.org/wiki/Multiplication) constrain scheduling. Use the same ROM and trace on both cores. Check controller service, VBlank transfers and PPU register ownership while inference runs. Count active bytes, setup, classifier and state update separately. Report full useful-turn latency with its parity tier, including cancellation. A row benchmark cannot establish it.

## Wave 14. Make pictures answer the prompt

First replay the current authored composer. Score subject, relative placement, count, palette and failures on fresh combinations before asking which picture looks better.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#7](https://github.com/pueo-labs/tokens4snes/issues/7) | Prompt Painter | Check relation binding, layer order, turntable and gallery recovery. Compare the same prompts with and without the learned cells. |
| [#73](https://github.com/pueo-labs/tokens4snes/issues/73) | Fast planner | Beat keywords on held-out compositional captions and replay the typed plan byte for byte. |
| [#75](https://github.com/pueo-labs/tokens4snes/issues/75) | Picture critic | Start with exact scene predicates and planted wrong relations. Measure correct repairs and regressions before adding a learned ranking. |
| [#74](https://github.com/pueo-labs/tokens4snes/issues/74) | Shape writer | Validate the bounded drawing grammar, reject unsafe or oversized programs and compare unseen subjects against the shape library. |
| [#82](https://github.com/pueo-labs/tokens4snes/issues/82) | Save slots | Start with a persistent picture recipe and a PC round trip. Interrupt every store, then extend to text, pitches and eligible songs. |
| [#168](https://github.com/pueo-labs/tokens4snes/issues/168) | Parlor Sketch | Prototype with authored drawings. Swap in the verified planner and critic and compare guesses, recognizable reveals and rematches. |
| [#72](https://github.com/pueo-labs/tokens4snes/issues/72) | NES and SNES lessons | Pair the same original prompt and scene on both consoles. Publish measured transfer wins, limits and example code once both paths exist. |

## Wave 15. Make speech useful

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#77](https://github.com/pueo-labs/tokens4snes/issues/77) | Speech model | Compare pronunciation, stress and duration with the authored front end on unseen words, then test intelligibility blind. |
| [#8](https://github.com/pueo-labs/tokens4snes/issues/8) | Signal Voice | Play a line while the main CPU works. Check underruns, legal native assembly, text alignment and response to cancellation. |
| [#99](https://github.com/pueo-labs/tokens4snes/issues/99) | S-DSP reference | Start with isolated voices, envelopes, looping, mixing and echo. Compare independently captured PCM with written tolerances. |
| [#80](https://github.com/pueo-labs/tokens4snes/issues/80) | Japanese | Clear source provenance, test kana coverage and held-out generation with readers, then qualify it separately from region timing. |

## Wave 16. Compose something worth hearing again

Keep authored performance, procedural composition and a learned choice distinguishable. A first useful experiment replaces one notebook decision with both the rules and the learner available on the same song. Compare the result at matched listening levels with the same instruments.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#200](https://github.com/pueo-labs/tokens4snes/issues/200) | Notebook | Expose one real model choice on a page. Show its consequence in the performed answer and restore the rule path on cancellation. |
| [#42](https://github.com/pueo-labs/tokens4snes/issues/42) | Composition | Check bounded harmony, phrasing, revision and returns. Compare rule, authored and learned renditions in randomized blind order. |
| [#83](https://github.com/pueo-labs/tokens4snes/issues/83) | Song writer | Fit the existing recipe interface. Verify the compiled score and lyrics, then measure whole-song preference and recurring mannerisms. |
| [#13](https://github.com/pueo-labs/tokens4snes/issues/13) | Pulse Deck | Test a one-bar live intervention with the eight-voice sequencer and echo under load. Check recovery on the following downbeat. |
| [#52](https://github.com/pueo-labs/tokens4snes/issues/52) | Afterimage Sessions | Evaluate sections, build, release and thematic returns over full unattended sets with the same short-loop control. |
| [#152](https://github.com/pueo-labs/tokens4snes/issues/152) | SPC700 models | Budget driver, samples, echo, code, scratch and model together. Compare event deadlines and audible output under worst-case traffic. |
| [#161](https://github.com/pueo-labs/tokens4snes/issues/161) | Woodshed | Have the trio answer a played phrase and recover after a missed beat. Replay timing and listen blind against simple accompaniment. |
| [#169](https://github.com/pueo-labs/tokens4snes/issues/169) | Singing Telegram | Use the speech timing and band contracts to align one original message to syllables, then check intelligibility and cancellation. |
| [#198](https://github.com/pueo-labs/tokens4snes/issues/198) | Battery favorites | Keep this an explicit edition decision. If accepted, save only selected recipes, test torn writes and replay the exact favorite. Preserve the session edition. |

## Wave 17. Decisions, learning and tools

Start the host task runner in Wave 13 alongside the sealed sets. Use the direct rule path as the first working agent. Make a single proposed action auditable before attempting chains. For every new model, replay a case where the proposal changes what the player sees.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#78](https://github.com/pueo-labs/tokens4snes/issues/78) | Game decisions | Evaluate the existing volunteer challenger against matched strong policies. Report legality, predictability, counterplay and blind choices. |
| [#151](https://github.com/pueo-labs/tokens4snes/issues/151) | On-console learners | Build a Rust twin, test forgetting, overflow, recovery and SRAM limits, and compare learning with fixed policies before committing to a circuit. |
| [#159](https://github.com/pueo-labs/tokens4snes/issues/159) | Jackdaw | Teach a preference with praise, reverse it, then erase it. Check that a new player cannot inherit the old learner after reset by request. |
| [#160](https://github.com/pueo-labs/tokens4snes/issues/160) | Riposte | Use repeated patterns and a mid-bout reversal to test adaptation and exploitable counters. Preserve fair tells and a fixed opponent. |
| [#14](https://github.com/pueo-labs/tokens4snes/issues/14) | Agent Studio | Show a constrained tool trace, linked kernel receipt and worst-case scanline work. Validate every displayed value against replay. |
| [#27](https://github.com/pueo-labs/tokens4snes/issues/27) | Tool selection | Score first-token, phrase and abstaining variants on the same ambiguous orders. Report coverage and incorrect confident calls. |
| [#139](https://github.com/pueo-labs/tokens4snes/issues/139) | Turn machine | Define initial state, typed transition and expected final state in Rust before encoding text. Freeze independent tasks and run direct and rules-only baselines. |
| [#140](https://github.com/pueo-labs/tokens4snes/issues/140) | Wire codec | Round-trip one speaker, a slot, calculator arguments and a result. Reject truncated, ambiguous and out-of-range messages. Finalize vocabulary with the tokenizer. |
| [#141](https://github.com/pueo-labs/tokens4snes/issues/141) | Tool catalog | Define bounded effects and errors. Replay a pure calculation then a confirmed note, including cancellation, duplicate submission and refusal. |
| [#138](https://github.com/pueo-labs/tokens4snes/issues/138) | Tool data | Generate valid traces by executing those references. Label impossible requests, missing arguments and rejected effects. Separate train and test templates. |
| [#144](https://github.com/pueo-labs/tokens4snes/issues/144) | Policy margin | Calibrate abstention and compare to strict rules with identical tools. Score selected action, arguments and final state separately. |
| [#146](https://github.com/pueo-labs/tokens4snes/issues/146) | Fact cards | Build a small rights-tracked offline index for Quiz. Measure exact answer support, ambiguous keys, missing facts and coverage per byte before scaling for Chat. |
| [#162](https://github.com/pueo-labs/tokens4snes/issues/162) | Lantern Quiz | Use the shared fact cards to referee answers without stalling. Test equivalent responses, ambiguity, challenge and rematch before party inputs. |
| [#170](https://github.com/pueo-labs/tokens4snes/issues/170) | Copy Desk | After Quiz verifies the card contract, mix supported and plausible false copy. Measure corrections, missed errors and whether the explanation teaches. |

## Wave 18. Make the assistant reliable before making it larger

Use [the current cast](models/chat-cast.md) for tool and conversation tests now. The topic classifier, authored lines, direct tools, free writer and future routed assistant have different responsibilities. Keep separate scores. A solved calculation says nothing about free-form answer quality.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#205](https://github.com/pueo-labs/tokens4snes/issues/205) | T4S Chat | Give one contact two threads, independent history and scrollback. Recover a cancelled draft, check exact note effects, unseen phrasing and unsupported answers. |
| [#157](https://github.com/pueo-labs/tokens4snes/issues/157) | Assistant cart | First complete a stock-board Rune thread with a verified tool proposal, cancellation and recovery. Then compare Fast, Quality and Overnight on matched tasks at both board sizes. |
| [#148](https://github.com/pueo-labs/tokens4snes/issues/148) | Quill | Run typing simulation before integration. Measure presses, errors and corrections on held-out text with a simple predictor first. |
| [#147](https://github.com/pueo-labs/tokens4snes/issues/147) | Typing overlap | Verify anchors and memo hits against live output. Compare speculation and reranking after Quill has an independent baseline. Reject stale prefixes after edits. |
| [#142](https://github.com/pueo-labs/tokens4snes/issues/142) | Assistant training | Use the failed voice and grounding runs as controls. Test one repair at a time with reply-only loss, retained conversation quality and false accepts. |
| [#143](https://github.com/pueo-labs/tokens4snes/issues/143) | Post-training | Only after supervised gains, compare rejection sampling then preference training. Reject regressions in grounding, calibration or task completion. |
| [#24](https://github.com/pueo-labs/tokens4snes/issues/24) | Host scoring | Pin the same held-out bytes and contexts. Run the historical 300-story and sampler comparison as a diagnostic alongside task-specific evaluations. |
| [#18](https://github.com/pueo-labs/tokens4snes/issues/18) | Long context | Complete 256-position stress, repetition and prefix tests with integer cache receipts, interrupted turns and save restoration. |
| [#25](https://github.com/pueo-labs/tokens4snes/issues/25) | ROM prefixes | Compare DMA-restored K/V to a fresh prefill at every supported boundary. Charge ROM, WRAM and load costs. |
| [#26](https://github.com/pueo-labs/tokens4snes/issues/26) | Context policy | Compare rolling context, retained anchors and state cards against full history. Save token IDs and prove equivalent continuation where guaranteed. |
| [#1](https://github.com/pueo-labs/tokens4snes/issues/1) | Terminal | Keep the live 256-position diagnostic usable. Verify scrolling, cache display, stop, restart and long transcript against token receipts. |
| [#6](https://github.com/pueo-labs/tokens4snes/issues/6) | Midnight Desk | Recall an earlier in-character fact after several edits and a cold reboot. Preserve contact isolation and document intentional forgetting. |
| [#76](https://github.com/pueo-labs/tokens4snes/issues/76) | Dialogue model | Beat the text control on paired facts and domain tasks. Pack a legal build and replay a full optional scene against the Rust integer reference. |
| [#145](https://github.com/pueo-labs/tokens4snes/issues/145) | Recurrent runtime | Check anchor restoration, snapshots, cancellation, long histories and interrupted writes. Resume deterministically with bounded work loss. |
| [#149](https://github.com/pueo-labs/tokens4snes/issues/149) | Routed flagship | Freeze only after packing, routing, runtime and board measurements. Measure stored versus active weights, useful turns and sealed tasks on both builds. |
| [#150](https://github.com/pueo-labs/tokens4snes/issues/150) | Dense writer | Compare the same long letters with the routed model at equal board budgets. Require sustained coherence, visible progress and deterministic resume. |
| [#158](https://github.com/pueo-labs/tokens4snes/issues/158) | Morning Ferry | Start the power-cut trial with the current kernels. Interrupt a 120-token letter, reopen it and verify continuity before integrating the winning writer. |
| [#90](https://github.com/pueo-labs/tokens4snes/issues/90) | Elite comparison | Keep optional. Promote only if a stronger measured result justifies the additional waiting and storage against the best existing tier. |
| [#163](https://github.com/pueo-labs/tokens4snes/issues/163) | Night School | Combine verified words and speech. Check retention, mistaken answers, reset and learner deletion by session before considering real dates. |
| [#164](https://github.com/pueo-labs/tokens4snes/issues/164) | Fair Copy | Use Quill and verified saves on a pad-only edit, accept, undo and export task. Count recovered errors and unwanted completions. |
| [#166](https://github.com/pueo-labs/tokens4snes/issues/166) | Night Line | Let two callers react differently to a shared event. Verify remembered facts, speaker separation and interruptible voice in a return call. |
| [#167](https://github.com/pueo-labs/tokens4snes/issues/167) | Sealed Storybook | Check each memoized continuation against its live source. Replay a changed choice and verify correct invalidation and saved branches. |

## Wave 19. Finish the games and let others build them

Start the reusable route in Wave 12. Each game needs a reason to continue after the verified opening, a comprehensible failure and a satisfying way back. Audit the full catalog, including titles without an open implementation ticket, before calling this wave done.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#15](https://github.com/pueo-labs/tokens4snes/issues/15) | Kit | Keep the accepted lifecycle and relocatable direct page intact. Exercise a DMA-safe extension with real cancellation, restore and a second consumer. |
| [#3](https://github.com/pueo-labs/tokens4snes/issues/3) | Notice Board | Edit the template, replay all evidence and ending combinations and prove changes survive regeneration and reload. |
| [#20](https://github.com/pueo-labs/tokens4snes/issues/20) | Game maker | Generate a second genre from an edited project. Verify standalone build, lineage differences, cancel and resume with no source patching. |
| [#70](https://github.com/pueo-labs/tokens4snes/issues/70) | Route finder | First discover a route in an original title from public screen observations. Reproduce it from a cold boot and held-out edit before generalizing. |
| [#97](https://github.com/pueo-labs/tokens4snes/issues/97) | Wait companion | Expose verified model steps, compare worst NMI cost and input response with the companion off, and keep IDs identical. |
| [#2](https://github.com/pueo-labs/tokens4snes/issues/2) | Midnight Signal | Keep clues and both endings sound through longer live lines, old log redisplay and a second visit in each language. |
| [#4](https://github.com/pueo-labs/tokens4snes/issues/4) | Museum | Link an inspected detail to a later case decision. Check rotation while computation yields, evidence integrity and battery recovery. |
| [#9](https://github.com/pueo-labs/tokens4snes/issues/9) | Intermission Club | Carry a set list across visits, give the crowd a readable response and blind-test the later tag against an authored control. |
| [#10](https://github.com/pueo-labs/tokens4snes/issues/10) | Low Water | Give a tide choice a later consequence. Test seasonal ledger recovery and rumors that respect the player's actual history. |
| [#11](https://github.com/pueo-labs/tokens4snes/issues/11) | Nowhere AM | Change an edition in response to a previous call. Test the bed during inference, listener log recovery and recognition after returning. |
| [#69](https://github.com/pueo-labs/tokens4snes/issues/69) | Idea Machine | Define the pitch record and export one useful idea into a buildable maker project before training a pitch writer. |
| [#79](https://github.com/pueo-labs/tokens4snes/issues/79) | Pitch model | Compare playable, distinct and feasible plans against templates. Reject pitches that fail validation or produce an unbuildable project. |
| [#165](https://github.com/pueo-labs/tokens4snes/issues/165) | Bindery | Combine verified keyboard, planner and saves. Create, branch, reopen and export a short sound novel within a measured SRAM budget. |

## Wave 20. Qualify and release

Begin audit checks and provenance with the first fixture. Put owner decisions in the decision log as they are made. Keep physical hardware and optional experiments on their own evidence paths.

| Issue | Area | Next evidence |
| --- | --- | --- |
| [#16](https://github.com/pueo-labs/tokens4snes/issues/16) | Preflight | Extend the existing header and multiplier checks to dynamic hazards, real far-bank accesses and SRAM aliasing. Plant each failure. |
| [#17](https://github.com/pueo-labs/tokens4snes/issues/17) | Native auditor | Cross-check remaining instruction, mapping and timing cases used by live kernels against independent cores. Publish scope and disagreements. |
| [#68](https://github.com/pueo-labs/tokens4snes/issues/68) | Qualification | Run one bilingual route under each regional timing first. Record physical board, console, controller, video, IDs and CRC for every advertised profile. |
| [#49](https://github.com/pueo-labs/tokens4snes/issues/49) | Rights | Inventory assets, code, data, checkpoints and redistribution evidence by digest. Keep source releases separate from any binary decision. |
| [#153](https://github.com/pueo-labs/tokens4snes/issues/153) | Publication | Require model cards, licenses, held-out scores, controls, reproduction, board receipts and release review for every promoted model. Hugging Face comes last. |
| [#171](https://github.com/pueo-labs/tokens4snes/issues/171) | Decisions | Record explicit choices on source eligibility, memory, peripherals, forgetting and edition changes before dependent work. Silence leaves those decisions open. |
| [#154](https://github.com/pueo-labs/tokens4snes/issues/154) | Rented compute | Parked. Keep the local path reproducible. No rental, external job or spend without a separate explicit decision. |

## Dependencies that can otherwise stall work

| Start independently | Join when ready | Defer until then |
| --- | --- | --- |
| Stock and synthetic package tests, provisional expert proxy, measured kernel | Compare routing and packing on the same workloads | Final dimensions, parameter and latency promises |
| Deterministic task states and direct tool effects | Round-trip one action through the codec, then generate traces from execution | Learned multi-step tool chains and claims of general competence |
| Pad simulation and integer memo verification | Compare the predictor with and without speculative reranking | Background compute on every edit |
| Authored composer, checked quiz index, ordinary controller | Bring in the tested planner, expanded card catalog and speech separately | Party peripherals, optional boards and extra languages |
| Volatile songbook and a separate persistent picture recipe | Trial a selected favorite only if the edition decision changes | Any default change to song persistence |

For new work, give each issue a primary wave and one falsifiable next check. Refresh this snapshot after a wave or material decision. Keep closed experiments and negative results linked from the [model index](models/README.md) and [verification notes](verification.md).
