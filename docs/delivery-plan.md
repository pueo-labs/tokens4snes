# Delivery plan for the open issues

Refreshed on 2026-12-15 against `main` plus the Wave 15 PRs (`#232` and the Wave 15 speech suite), covering **all 101 open issues** (`#1` through `#222`, including `#222` added after the 2026-12-14 snapshot) and recording the **21 issues closed** across Waves 12 and 13 (`#5`, `#19`, `#44`, `#45`, `#87`, `#88`, `#94`, `#96`, `#98`, `#100`, `#101`, `#102`, `#103`, `#104`, `#105`, `#111`, `#112`, `#124`, `#127`, `#180`, `#207`).

Each open issue has exactly one primary row below, mapped to a wave, a concrete PR slice, its landed receipts, and the exact remaining gate (`Code + dual-core CI`, `Local 4090 GPU`, `Human playtest / blind listening`, `Physical SNES hardware`, or `Owner decision`). The linked issue keeps its full acceptance criteria. Read [the roadmap](../ROADMAP.md#waves) for release gates and [the model program](models/model-program.md) for the two board profiles.

## Wave dashboard

| Wave | Focus | Closed | Open | Code and dual-core CI state | Remaining non-CI gates |
| --- | --- | ---: | ---: | --- | --- |
| Wave 12 | Baseline, controls, budgets, playable controls | 9 | 5 | Complete (`#209` to `#215`) | Human playtest / listening (`#40`, `#41`, `#43`, `#55`), slate review (`#156`) |
| Wave 13 | Custom-model foundation, trainer, boards, kernels | 12 | 19 | Complete (`#216` to `#226`, `#231`) | Local 4090 GPU runs, alternate GPU hardware, owner judge labels, `#133`/`#171` packing decision |
| Wave 14 | Pictures, critic, shape writer, save slots, Parlor Sketch | 0 | 7 | Complete (`#227` to `#231`) | Human 2AFC / recognizability, NES cross-repo link (`#72`), flash-cart save test, Quick Draw approval (`#171`) |
| Wave 15 | Independent S-DSP, English/JA speech, Signal Voice | 0 | 4 | Complete (`#232` + speech suite) | Blinded human intelligibility, native JA review, Kokoro corpus alignment, live 5-layer listening |
| Wave 16 | Music, SPC700 models, Woodshed, Singing Telegram | 0 | 9 | Next active wave (PRs `16A`, `16B`) | Blind listening (`#42`, `#83`, `#161`), edition decision (`#198`/`#171`) |
| Wave 17 | Decisions, on-console learners, tools, fact cards | 0 | 14 | Planned (PRs `17A`, `17B`, `17C`) | Human playtest (`#159`, `#160`, `#162`, `#170`), real-cart SRAM drills |
| Wave 18 | Assistant reliability, Quill, Harbor-2, flagship & games | 0 | 22 | Planned (PRs `18A`, `18B`, `18C`, `18D`) | 4090 flagship/dense training runs, human usability, overnight physical battery trial |
| Wave 19 | Finish games, The Bell Below, kit, maker, route finder | 0 | 14 | Planned (PRs `19A`, `19B`, `19C`) | Human playtest across catalog, second-author modding trial (`#20`), blind club tags (`#9`) |
| Wave 20 | Preflight, auditor, rights, publication, hardware | 0 | 7 | Planned (PRs `20A`, `20B` + owner/HW) | Physical NTSC-J / NTSC-U / PAL runs (`#68`), owner decisions (`#171`), parked compute (`#154`) |
| **Total** | **Waves 12 through 20** | **21** | **101** | **35/101 code-complete; 66 queued** | **Separated clearly per issue below** |

## Execution order and rules

1. **Keep `main` green and stack cleanly.** Build Waves 16 through 20 in focused, CI-sized PR slices (`16A` through `20B`). Merge only after `cargo clippy --all-targets -- -D warnings`, `cargo test --locked`, `ci host`, `hygiene`, `audit`, `ci receipts --check-git-freshness`, and both independent libretro core jobs (Snes9x 1.63 and Mesen-S) pass.
2. **Honest status and no fake closure.** Land native 65816/SPC700 code, Rust integer references, deterministic replays, and planted negative controls with `Refs #N` whenever human listening/playtest, local GPU training, physical SNES hardware, or an owner decision remains open. Use `Closes #N` only when every acceptance criterion in the issue is satisfied.
3. **Hard pause gates.** Do not execute paid or cloud compute (`#154`), flip shipping defaults or license/peripheral policy (`#171`), open external cross-repository issues (`#72`), or claim physical console results (`#68`) without explicit owner sign-off and recorded evidence.
4. **Preserve shipped controls.** Keep the default 256 KiB A Good Measure ROM volatile (`$FFD6=$00, $FFD8=$00`), keep `stories260K` intact as the stock diagnostic control, keep JSUT/JVS/JSSS/ReazonSpeech excluded from shipped timing tables, and never weaken or delete a check to get green.

## What counts as progress

| Experience | Counterfactual to run | Evidence needed before expansion |
| --- | --- | --- |
| Active play | Same scene, seed, challenge and sound. Swap only the learned decision for strong authored play and for the model-off fallback. | A new player can predict a consequence, recover and choose to play again. Count distinct successful strategies, avoidable losses and retries. Review where the policy changed a decision and the next visible state. |
| Utility | Same task and pad, direct controls versus rules versus a proposed action. | Compare final state, wrong writes, refusals, presses, time to useful result and cancellation. Any unconfirmed persistent change blocks promotion. Test independent conversations with one speaker as well as different speakers. |
| Long viewing | Same seed, unattended and with a visitor. Pair the current score or event rules with one learned choice and an ablation that forgets earlier events. | Check clocks and output first, then review spaced samples and full transitions blind. Ask what returned, what changed, why and whether the viewer would leave it running. Different bytes alone do not establish variety. |

The [MDA framework](https://aaai.org/papers/ws04-04-001-mda-a-formal-approach-to-game-design-and-game-research/) links rules, behavior and player experience. Record all three for a change. [Generative Agents](https://arxiv.org/abs/2304.03442) tested the contribution of memory and planning. On the pond, compare a tiny record of the last encounter with a cleared record while holding the seed fixed. [Music Transformer](https://magenta.tensorflow.org/music-transformer) illustrates motif recurrence at multiple scales. For the songwriter, compare phrases, returns with a changed arrangement and exact repeated scores separately. These are experiment designs for this console. None of those papers establishes an SNES result.

**Unattended trial ladder.** Start with one whole concert or one encounter. Then run 20 minutes, 2 hours, 8 hours, 24 hours and 72 hours continuously, offline, on each core. Stop at the first failed stage. Keep a digest, worst gaps and small clips around transitions. Inspect a 16-bit clock wrap, an interrupted event, a visit near a transition and a reset. On battery titles interrupt each save phase and check the previous or new complete state. On session titles expect a clean restart. Record seeds, ROM and core hashes, region, controller history, actual emulated time and wall time. No clock chip or host service is required.

**Evaluation discipline.** Write down the primary outcome, smallest useful improvement, hard failure cases, baseline and split before training. Keep siblings, rewrites, seeds and paraphrases in the same family. Tune on development families. Report counts, paired changes and uncertainty by held-out family, including ties and failures. Reserve claims of superiority for an adequately powered comparison. As in [tau-bench](https://arxiv.org/abs/2406.12045), test resulting state and repeated success alongside pooled scores. A failed sealed run stays in the record. Move to a new holdout after inspecting its cases.

## Wave 12. Make the current cartridges testable

**Closed in Wave 12 (9 issues):** `#98` (PR `#209`), `#100` (PR `#210`), `#207` (PR `#211`), `#5` (PR `#212`), `#101`, `#102`, `#103` (PR `#214`), `#19`, `#44` (PR `#215`).

**Remaining open (5 issues, code/CI complete; awaiting human playtest and review):**

| Issue | Area | Landed receipts | Next evidence and remaining gate |
| --- | --- | --- | --- |
| [#55](https://github.com/pueo-labs/tokens4snes/issues/55) | Vanishing Act | PR `#213` (brief bell envelope, head/pupil tells, OAM overlays, L undo, silent reveal) | **Human playtest + Wave 17 `#78`:** compare volunteers blind on unseen tricks; preserve a solution under every policy. |
| [#40](https://github.com/pueo-labs/tokens4snes/issues/40) | A Good Measure | PR `#215` (session/encore/return automation, budget check) | **Human playtest:** observe first riff through encore and voluntary return; check interruptions and contribution recognition. |
| [#41](https://github.com/pueo-labs/tokens4snes/issues/41) | Studio and concert | PR `#215` (studio-to-yard VBlank/sprite budget replay) | **Human review:** inspect guitarist, gestures, readable lyrics and room transition at native resolution and viewing distance. |
| [#43](https://github.com/pueo-labs/tokens4snes/issues/43) | Song session | PR `#215`, PR `#230` (volatile `$FFD6/$FFD8=0` cold-reset proof) | **Long-run / human check:** multi-set unattended timing, pause, encore, rest and cold reset while keeping default volatile. |
| [#156](https://github.com/pueo-labs/tokens4snes/issues/156) | Slate review | PR `#215` (`docs/slate-review.md` comparing `#205`, `#5`, `#207`) | **Owner review:** track each proposed title against controller route, model role and return-visit evidence before multiplying editions. |

## Wave 13. Establish the costs before choosing a shape

**Closed in Wave 13 (12 issues):** `#88`, `#111`, `#112`, `#124`, `#127` (PR `#216`), `#94`, `#96` (PR `#219`), `#105` (PR `#221`), `#87` (PR `#223`), `#104` (PR `#224`), `#45`, `#180` (PR `#225`).

**Run discipline.** Use the Rust tools, one local 4090 job at a time, data and training artifacts under `E:\ML`. Keep corpus identities, commands and results in receipts. Use CPU references and both emulators for independent checks. Quarantine earlier share-alike mixtures pending `#171`.

**Remaining open (19 issues, CPU/trainer/kernel code landed in PRs `#216` to `#226` and `#231`; awaiting local 4090 runs, alternate hardware, owner labels, and packing decision):**

| Issue | Area | Landed receipts | Next evidence and remaining gate |
| --- | --- | --- | --- |
| [#86](https://github.com/pueo-labs/tokens4snes/issues/86) | Model index | PRs `#216` to `#232` (ongoing family updates) | **Living index:** keep one status per family with current artifact, control, worst failure, evidence tier and next run through Wave 20. |
| [#39](https://github.com/pueo-labs/tokens4snes/issues/39) | Model maker | PR `#216`, PR `#231` (localized kana pad entry + opt-in pipeline) | **Local 4090 run:** end-to-end opt-in student training from eligible source through packing, scoring and cartridge replay. |
| [#71](https://github.com/pueo-labs/tokens4snes/issues/71) | Rust GPU backends | PR `#217` (CUDA/ROCm/Vulkan/Metal CI compile checks) | **Alternate GPU hardware:** verify loss and update parity on non-CUDA hardware beyond local RTX 4090 baseline. |
| [#126](https://github.com/pueo-labs/tokens4snes/issues/126) | Mapped corpus | PR `#217` (mmap corpus, mapped windows, bitset reply mask) | **Local 4090 benchmark:** measure resident RAM and cold-read throughput on multi-100M-token corpora. |
| [#125](https://github.com/pueo-labs/tokens4snes/issues/125) | GPU overhead | PR `#217` (loop overhead reductions, matched CPU checks) | **Local 4090 profile:** isolate transfers and kernel launches on real forward, backward and AdamW steps with matched state. |
| [#128](https://github.com/pueo-labs/tokens4snes/issues/128) | Schedules | PR `#217` (WSD schedule, cooldown fork, restart check) | **Local 4090 run:** fork real cooldown branches from a shared 100M+ checkpoint and fit scaling curves. |
| [#129](https://github.com/pueo-labs/tokens4snes/issues/129) | Small sweeps | PR `#217` (packed multi-model sweep, successive halving, `model fit`) | **Local 4090 run:** compare successive halving against full controls and audit discarded candidates. |
| [#134](https://github.com/pueo-labs/tokens4snes/issues/134) | Assistant mix | PR `#218` (quality weighting, diff sampling, cooldown mix) | **Local 4090 run:** inventory eligible sources and compare mix ablations on protected dev families. |
| [#137](https://github.com/pueo-labs/tokens4snes/issues/137) | Judge validation | PR `#217` (`judge-validate` Cohen kappa / precision / abstention) | **Owner labels:** collect blinded owner labels and verify agreement before using the local judge to filter data. |
| [#135](https://github.com/pueo-labs/tokens4snes/issues/135) | Distillation | PR `#218` (same-vocab logit distillation + top-k store) | **Local 4090 run:** compare distilled student vs hard-target control at equal work and score integer outputs. |
| [#136](https://github.com/pueo-labs/tokens4snes/issues/136) | Tokenizer v2 | PR `#218` (chat merges, reclaimed bytes, wire symbols) | **Freeze with `#140`:** finalize vocabulary sweep on EN+JA alongside Wave 17 wire codec v2. |
| [#121](https://github.com/pueo-labs/tokens4snes/issues/121) | Integer reference | PR `#220` (generic-shape integer ref + scoring + gen) | **Scale check:** verify boundary/overflow cases on larger recurrent/routed shapes before flagship freeze. |
| [#122](https://github.com/pueo-labs/tokens4snes/issues/122) | Int8 QAT | PR `#220` (bit-exact QAT + tie rounding, 0 mismatches) | **Local 4090 run:** verify zero mismatch across multi-million-step GPU QAT checkpoints. |
| [#123](https://github.com/pueo-labs/tokens4snes/issues/123) | Ternary and 2-bit | PR `#220` (float warm-start + ternary/2-bit QAT) | **Local 4090 run:** measure integer loss delta on full warm-started ternary vs 2-bit runs. |
| [#130](https://github.com/pueo-labs/tokens4snes/issues/130) | Recurrent family | PR `#226` (`recurrent-check`, E4 recall arms, `T4SRST01`, `t4s-pkg-v1`) | **Local 4090 run:** train E4 recall arms (`none`, `gated-delta`, `window-attn`) at full scale and verify state bytes. |
| [#131](https://github.com/pueo-labs/tokens4snes/issues/131) | Routed experts | PR `#226` (`moe-bakeoff` X1/X2 arms, nested dropout 2/4/8) | **Local 4090 run:** two-seed X1/X2 bake-off measuring expert balance, active work, route flips and held-out loss. |
| [#132](https://github.com/pueo-labs/tokens4snes/issues/132) | Capacity alternatives | PR `#226` (`rom-capacity-study` E5 arms a through f) | **Local 4090 run:** 100M+ token E5 study pricing index bytes, miss paths and coverage at fixed ROM budget. |
| [#133](https://github.com/pueo-labs/tokens4snes/issues/133) | Packing decision | PR `#223`, PR `#226` (`pack-study` t3/t4/t5-p1/t5-p2 bounds + 65816 clocks) | **4090 proxy + `#171` decision:** pick 4-per-byte vs 5-per-byte at equal 6 MiB budget before freezing flagship shape. |
| [#23](https://github.com/pueo-labs/tokens4snes/issues/23) | Historical Qwen | Comparator under D18/D25 | **Owner disposition:** close as superseded by `#149`/`#150` or require mapped build and supported-context replay. |

## Wave 14. Make pictures answer the prompt

**All 7 issues have landed code, integer references, and dual-core Snes9x/Mesen-S CI receipts (PRs `#227` to `#231`); remaining gates are human evaluations, hardware saves, cross-repo posting, and Quick Draw approval:**

| Issue | Area | Landed receipts | Next evidence and remaining gate |
| --- | --- | --- | --- |
| [#73](https://github.com/pueo-labs/tokens4snes/issues/73) | Fast planner | PR `#227` (`planner-check`, pairwise scorer `58.5%` vs `36.6%`, T0 exact `<= 11f`) | **Human 2AFC (`169` pairs) + sealed scoring** once candidate freezes. |
| [#75](https://github.com/pueo-labs/tokens4snes/issues/75) | Picture critic | PR `#228` (`critic-check`, `14/14` planted defects, `12/12` held-out pairs, T0 exact) | **Human caption-fit agreement and pairwise look test.** |
| [#74](https://github.com/pueo-labs/tokens4snes/issues/74) | Shape writer | PR `#229` (`shape-check`, `.shp` grammar, native 4bpp rasterizer, `9/9` semantic witnesses vs `1/9` retrieval) | **Large-corpus holdout training + human forced-choice recognizability.** |
| [#82](https://github.com/pueo-labs/tokens4snes/issues/82) | Save slots | PR `#230`, PR `#232` (`save-slots-check`, `T4S Slot v1`, 16/16 torn writes, `saves` CLI + WAV export) | **Flash-cart and real-cartridge power-cut verification (`#68`).** |
| [#7](https://github.com/pueo-labs/tokens4snes/issues/7) | Prompt Painter | PR `#231` (`picture-pad-check`, unmodified ROM pad entry, 64-byte cap, Mode-7 guard, SRAM reload) | **Human comparison** of same prompts with and without learned cells. |
| [#168](https://github.com/pueo-labs/tokens4snes/issues/168) | Parlor Sketch | PR `#231` (`parlor-check`, 4 MiB HiROM + 6 MiB ExHiROM, MOSAIC reveal, buzz, Fix It, SRAM) | **Human recognizability (`>= 60%`) + `#171` Quick Draw approval** for sketch guesser. |
| [#72](https://github.com/pueo-labs/tokens4snes/issues/72) | NES/SNES lessons | PR `#231` (`docs/models/text-to-console-graphics-lessons.md`) | **Owner approval** to post cross-repo paired transfer notes on `pueo-labs/Tokens4NES`. |

## Wave 15. Make speech useful

**All 4 issues have landed code, integer references, and dual-core Snes9x/Mesen-S CI receipts (PR `#232` + Wave 15 speech suite); remaining gates are blinded human listening, native Japanese review, and real-corpus alignment runs:**

| Issue | Area | Landed receipts | Next evidence and remaining gate |
| --- | --- | --- | --- |
| [#99](https://github.com/pueo-labs/tokens4snes/issues/99) | S-DSP reference | PR `#232` (`sdsp-check`, Apache-2.0 32 kHz S-DSP + SPC700 runner, `r >= 0.980`, 3/3 planted defects, WAV export) | **Hardware audio cross-check** on recorded physical SNES output (`#68`). |
| [#77](https://github.com/pueo-labs/tokens4snes/issues/77) | Speech front end | Wave 15 PR 2 (`speech-fe-check`, `3,677 B <= 16 KiB`, `99.0%` OOV CART vs `59.6%` rules, `7.75 ms` MAE, T0 exact) | **Sealed evaluation + blinded human listening** on held-out English words. |
| [#8](https://github.com/pueo-labs/tokens4snes/issues/8) | Signal Voice | Wave 15 PR 2 (`signal-voice-check`, `2,500 B <= 4 KiB` ARAM Option A formant voice, `0f` onset, `1f` NMI mouth skew, mute/cancel/fault) | **Blinded human word transcription + full 5-layer `stories260K` live listening integration.** |
| [#80](https://github.com/pueo-labs/tokens4snes/issues/80) | Japanese | Wave 15 PR 2 (`speech-ja-check`, JSUT/JVS/JSSS/ReazonSpeech rejected, 128 B mora timing, 24/24 kana lines, 92-pc mora-BPE, T0 exact) | **Native Japanese speaker review + real Kokoro/Common Voice JA corpus alignment runs.** |

## Wave 16. Compose something worth hearing again

Keep authored performance, procedural composition and a learned choice distinguishable. Preserve the default 256 KiB A Good Measure ROM as volatile session-only (`$FFD6=$00, $FFD8=$00`) unless `#171` flips the edition default.

| PR slice | Issue | Area | Concrete deliverable and verification gate |
| --- | --- | --- | --- |
| `16A` | [#152](https://github.com/pueo-labs/tokens4snes/issues/152) | SPC700 models | **Code + dual-core CI (`spc-model-check`):** 64 KiB APURAM budget reporter (driver, samples, echo, scratch, resident model `<= 16 KiB`) + deadline slack under worst-case 65816 bus traffic. |
| `16A` | [#161](https://github.com/pueo-labs/tokens4snes/issues/161) | Woodshed | **Code + dual-core CI (`woodshed-check`):** playable 12-bar blues trio (`examples/woodshed/woodshed.s` + `src/audio/woodshed_trio.spcasm`), resident SPC700 bass/drums/comping model, chord chart, tempo, trading-fours call/response, missed-beat recovery; then **blind listening**. |
| `16A` | [#13](https://github.com/pueo-labs/tokens4snes/issues/13) | Pulse Deck | **Code + dual-core CI:** extend Pulse Deck replay with live one-bar fill/undo intervention under 8-voice echo load and verified downbeat recovery. |
| `16A` | [#52](https://github.com/pueo-labs/tokens4snes/issues/52) | Afterimage Sessions | **Code + dual-core CI:** unattended multi-section build, release and thematic return evaluation against a fixed short-loop control. |
| `16B` | [#83](https://github.com/pueo-labs/tokens4snes/issues/83) | Song writer | **Code + dual-core CI (`song-writer-check`):** `t4s-pkg-v1` family `6` (`song-writer`) filling A Good Measure recipe fields with automatic scansion, rhyme, novelty and copying checks + byte-exact score replay; then **blind listening**. |
| `16B` | [#42](https://github.com/pueo-labs/tokens4snes/issues/42) | Composition | **Code + dual-core CI:** bounded harmony/phrasing/return metrics and equal-loudness randomized blind-listening pack builder (`reveal.tsv`) comparing rule, authored and learned renditions via `sdsp.rs`; then **human blind listening**. |
| `16B` | [#200](https://github.com/pueo-labs/tokens4snes/issues/200) | Notebook choice | **Code + dual-core CI:** expose one real learned lyric-fix candidate choice on A Good Measure's Read-it-back page, driving Matt's animation on runtime steps (`#97`), with clean B-cancel/timeout fallback to the rule writer. |
| `16B` | [#169](https://github.com/pueo-labs/tokens4snes/issues/169) | Singing Telegram | **Code + dual-core CI (`telegram-check`):** playable cartridge (`examples/singing_telegram/telegram.s`) where 65816 writes a 4-line verse while SPC700 vamps, then sings syllable-aligned melody via Option A formant voice with clean B-cancel and replay. |
| `16B` | [#198](https://github.com/pueo-labs/tokens4snes/issues/198) | Battery favorites | **Code + dual-core CI (opt-in `--favorites` edition):** 2 battery SRAM favorite slots (`T4S Slot v1`), double-press overwrite confirm, torn-write recovery, `saves export` round-trip while keeping default ROM strictly volatile pending `#171`. |

## Wave 17. Decisions, learning and tools

Start with deterministic task states, direct tool effects and strong rule baselines. Every learned decision or tool proposal must beat or tie its authored control on matched traces with zero unconfirmed persistent writes.

| PR slice | Issue | Area | Concrete deliverable and verification gate |
| --- | --- | --- | --- |
| `17A` | [#78](https://github.com/pueo-labs/tokens4snes/issues/78) | Game decisions | **Code + dual-core CI (`decisions-check`):** unified decision benchmark comparing learned challengers against authored/model-off policies across Vanishing Act, Comet Dispatch and TURTLE (legality, predictability, counterplay). |
| `17A` | [#151](https://github.com/pueo-labs/tokens4snes/issues/151) | On-console learners | **Code + dual-core CI (`learners-check`):** multiplication-free logic-gate / Tsetlin learner in 65816 + bit-exact Rust twin verifying online updates, forgetting, overflow, SRAM bounds and training parity. |
| `17A` | [#159](https://github.com/pueo-labs/tokens4snes/issues/159) | Jackdaw | **Code + dual-core CI (`jackdaw-check`):** playable praise-taught bird (`examples/jackdaw/`) with readable SRAM learner, preference reversal, and verified clean-slate reset so a new player inherits nothing. |
| `17A` | [#160](https://github.com/pueo-labs/tokens4snes/issues/160) | Riposte | **Code + dual-core CI (`riposte-check`):** playable fencing salle (`examples/riposte/`) with fair tells, fixed-policy rival and adaptive rival tested on repeated patterns and mid-bout reversals. |
| `17B` | [#139](https://github.com/pueo-labs/tokens4snes/issues/139) | Turn machine | **Code + CI:** typed Rust turn machine (`initial state -> action -> final state`), frozen independent task benchmark, and direct + rules-only baseline scores. |
| `17B` | [#140](https://github.com/pueo-labs/tokens4snes/issues/140) | Wire codec v2 | **Code + dual-core CI:** speaker, tool, slot and mode codec round-tripping calculator/note frames and rejecting truncated, ambiguous or out-of-range frames; aligns with `#136`. |
| `17B` | [#141](https://github.com/pueo-labs/tokens4snes/issues/141) | Tool catalog | **Code + dual-core CI:** closed tool catalog with effect classes (`Pure`, `Session`, `ConfirmPersist`), Rust references, 65816 kernels, cancel, duplicate-submit and refusal tests. |
| `17B` | [#138](https://github.com/pueo-labs/tokens4snes/issues/138) | Tool data | **Code + CI:** execution-first verified trace generator producing train/test template-disjoint traces including impossible requests, missing arguments and rejected effects. |
| `17B` | [#144](https://github.com/pueo-labs/tokens4snes/issues/144) | Policy margin | **Code + dual-core CI:** calibrated first-token action margin with abstention vs strict rules scoring action, arguments and resulting state separately. |
| `17B` | [#27](https://github.com/pueo-labs/tokens4snes/issues/27) | Tool selection | **Code + dual-core CI:** first-token vs full-phrase tie-break vs abstaining selector on ambiguous orders reporting coverage and wrong confident calls. |
| `17B` | [#14](https://github.com/pueo-labs/tokens4snes/issues/14) | Agent Studio | **Code + dual-core CI:** scanline-accurate studio ROM showing constrained tool trace, linked Wave 1 kernel receipt and verified worst-case scanline work. |
| `17C` | [#146](https://github.com/pueo-labs/tokens4snes/issues/146) | Fact cards | **Code + dual-core CI (`fact-cards-check`):** rights-tracked offline fact-card builder, impact-ordered ROM index, exact fact guard and abstention metrics (coverage/byte, ambiguity, missing facts). |
| `17C` | [#162](https://github.com/pueo-labs/tokens4snes/issues/162) | Lantern Quiz | **Code + dual-core CI (`quiz-check`):** playable quiz cartridge (`examples/lantern_quiz/`) refereed by shared ROM fact cards with zero-stall pacing, equivalent-answer handling, challenge and rematch. |
| `17C` | [#170](https://github.com/pueo-labs/tokens4snes/issues/170) | Copy Desk | **Code + dual-core CI (`copydesk-check`):** playable fact-checking desk (`examples/copy_desk/`) mixing supported and plausible false copy against shared fact cards, scoring catches, misses and explanations. |

## Wave 18. Make the assistant reliable before making it larger

Keep separate scores for topic classification, direct tools, memo/anchors, free-form writing and routed assistants. A solved calculation never substitutes for free-form grounding.

| PR slice | Issue | Area | Concrete deliverable and verification gate |
| --- | --- | --- | --- |
| `18A` | [#148](https://github.com/pueo-labs/tokens4snes/issues/148) | Quill keyboard | **Code + dual-core CI (`quill-check`):** `typing-sim` benchmark + 65816 predictive pad keyboard with next-word chips measuring presses, errors and corrections vs plain pad on held-out text. |
| `18A` | [#147](https://github.com/pueo-labs/tokens4snes/issues/147) | Typing overlap | **Code + dual-core CI:** anchor/memo verification against live integer output, stale-prefix invalidation on edit, and speculative vs non-speculative latency comparison. |
| `18A` | [#205](https://github.com/pueo-labs/tokens4snes/issues/205) | T4S Chat | **Code + dual-core CI:** two independent threads for Rune, scrollback, draft cancel/recover, confirmed note effects, unseen phrasing and explicit refusal of unsupported requests. |
| `18A` | [#157](https://github.com/pueo-labs/tokens4snes/issues/157) | Harbor Almanac | **Code + dual-core CI (`almanac-check`):** assistant cartridge (`examples/harbor_almanac/`) with stock-board Rune thread, verified tool proposals, fact cards, cancel/recover, and 4 MiB / 6 MiB tier hooks (Fast/Quality/Overnight). |
| `18B` | [#18](https://github.com/pueo-labs/tokens4snes/issues/18) | Long context | **Code + dual-core CI:** full 256-position stress, on-cart DRY repetition guard, interrupted turns and SRAM prefix cache restoration with exact integer cache receipts. |
| `18B` | [#25](https://github.com/pueo-labs/tokens4snes/issues/25) | ROM prefixes | **Code + dual-core CI:** DMA-restored ROM K/V prefixes compared byte for byte to fresh prefill across supported boundaries with ROM, WRAM and load cycle accounting. |
| `18B` | [#26](https://github.com/pueo-labs/tokens4snes/issues/26) | Context policy | **Code + dual-core CI:** sink-plus-window eviction, retained anchors and state cards compared to full history; save token IDs and prove exact continuation where guaranteed. |
| `18B` | [#24](https://github.com/pueo-labs/tokens4snes/issues/24) | Host scoring | **Code + CI:** pinned held-out bits-per-byte suite, context sweep, sampler bake-off and historical 300-story diagnostic for both modes. |
| `18B` | [#1](https://github.com/pueo-labs/tokens4snes/issues/1) | Story terminal | **Code + dual-core CI:** live 256-position instrument verification covering scrolling, 5-layer cache page, B-stop, restart, long transcript receipts and optional 64 KiB SRAM 512-position lane. |
| `18B` | [#6](https://github.com/pueo-labs/tokens4snes/issues/6) | Midnight Desk | **Code + dual-core CI:** full-session 256-position memory recall across edits and cold SRAM reboot with strict contact isolation and documented intentional forgetting. |
| `18C` | [#142](https://github.com/pueo-labs/tokens4snes/issues/142) | Assistant SFT | **Code + trainer CI + 4090 runs:** reply-only loss, late-pretraining format mix, known-fact filter and faithfulness repairs measured against failed voice/grounding controls. |
| `18C` | [#143](https://github.com/pueo-labs/tokens4snes/issues/143) | Post-training | **Code + trainer CI + 4090 runs:** rejection sampling, then KTO/ORPO, then GRPO with grounding/calibration regression gates. |
| `18C` | [#145](https://github.com/pueo-labs/tokens4snes/issues/145) | Recurrent runtime | **Code + dual-core CI (`recurrent-rt-check`):** 65816 recurrent-state runtime with ROM anchors, snapshot ring, two-copy SRAM journal and deterministic power-off resume with bounded work loss. |
| `18C` | [#76](https://github.com/pueo-labs/tokens4snes/issues/76) | Harbor-2 chat | **Code + dual-core CI + 4090 run:** dialogue model pack + full optional scene replay against Rust integer reference beating `stories260K` on paired facts. |
| `18C` | [#149](https://github.com/pueo-labs/tokens4snes/issues/149) | Routed flagship | **Code + dual-core CI + 4090 run:** 6 MiB ExHiROM routed-expert flagship + 4 MiB HiROM sibling packing, active-vs-stored budget, and sealed agent benchmark after `#131`/`#133`/`#171`. |
| `18C` | [#150](https://github.com/pueo-labs/tokens4snes/issues/150) | Dense writer | **Code + dual-core CI + 4090 run:** dense overnight writer pack compared to routed flagship on identical long letters at matched board budgets with deterministic resume. |
| `18C` | [#90](https://github.com/pueo-labs/tokens4snes/issues/90) | Elite comparator | **Code + CI (optional tier):** head-to-head quality vs wait/storage gate; promote only if measured sealed gains justify extra latency. |
| `18C` | [#158](https://github.com/pueo-labs/tokens4snes/issues/158) | Morning Ferry | **Code + dual-core CI (`ferry-powercut-check`):** playable pen-pal cartridge with power-cut trial mid-120-token letter, battery journal recovery and verified continuation continuity. |
| `18D` | [#163](https://github.com/pueo-labs/tokens4snes/issues/163) | Night School | **Code + dual-core CI (`nightschool-check`):** playable tutor combining verified words and Option A speech with retention tracking, mistake handling, session reset and learner deletion. |
| `18D` | [#164](https://github.com/pueo-labs/tokens4snes/issues/164) | Fair Copy | **Code + dual-core CI (`faircopy-check`):** playable pad-only writing desk combining Quill chips, margin notes, undo, `T4S Slot v1` saves and PC export. |
| `18D` | [#166](https://github.com/pueo-labs/tokens4snes/issues/166) | Night Line | **Code + dual-core CI (`nightline-check`):** playable telephone drama where two callers react differently to a shared event with remembered facts, speaker isolation and interruptible voice. |
| `18D` | [#167](https://github.com/pueo-labs/tokens4snes/issues/167) | Sealed Storybook | **Code + dual-core CI (`storybook-check`):** playable memoized tale cartridge checking every memoized continuation against its live integer source, invalidating cleanly on changed choices and saving branches. |

## Wave 19. Finish the games and let others build them

Every game needs a reason to continue after the verified opening, a readable failure state and a clean way back. Audit the full catalog before closing this wave.

| PR slice | Issue | Area | Concrete deliverable and verification gate |
| --- | --- | --- | --- |
| `19A` | [#15](https://github.com/pueo-labs/tokens4snes/issues/15) | 65816 kit | **Code + dual-core CI:** keep relocatable direct-page lifecycle intact; exercise a DMA-safe extension with real cancellation, restore and second consumer. |
| `19A` | [#3](https://github.com/pueo-labs/tokens4snes/issues/3) | Notice Board | **Code + dual-core CI:** edit template, replay all evidence/ending combinations and prove edits survive regeneration and SRAM reload. |
| `19A` | [#20](https://github.com/pueo-labs/tokens4snes/issues/20) | SNES game maker | **Code + dual-core CI:** generate a second genre from an edited project and NES-to-SNES lineage plan; verify standalone build, cancel and resume with zero source patching; then **second-author usability trial**. |
| `19A` | [#97](https://github.com/pueo-labs/tokens4snes/issues/97) | Wait companion | **Code + dual-core CI:** expose verified model-step hooks in the kit, compare worst NMI cost and input response with companion off vs on, and prove identical token IDs. |
| `19B` | [#2](https://github.com/pueo-labs/tokens4snes/issues/2) | Midnight Signal | **Code + dual-core CI:** verify clues, both EN/JA endings, longer live lines, SRAM logbook redisplay from token IDs and a second visit in each language. |
| `19B` | [#4](https://github.com/pueo-labs/tokens4snes/issues/4) | Super Museum | **Code + dual-core CI:** link an inspected Mode-7 turntable detail to a later case decision, verify yielding rotation, evidence integrity and SRAM case-file recovery. |
| `19B` | [#9](https://github.com/pueo-labs/tokens4snes/issues/9) | Intermission Club | **Code + dual-core CI:** carry a set list across SRAM visits, verify readable crowd sprite response; then **blind-test later tags** against authored controls. |
| `19B` | [#10](https://github.com/pueo-labs/tokens4snes/issues/10) | Super Low Water | **Code + dual-core CI:** give a tide choice a later consequence, verify seasonal SRAM ledger recovery and history-aware rumors. |
| `19B` | [#11](https://github.com/pueo-labs/tokens4snes/issues/11) | Super Nowhere AM | **Code + dual-core CI:** change an edition from a prior call, verify SPC700 music bed during inference, listener log SRAM recovery and return recognition. |
| `19B` | [#222](https://github.com/pueo-labs/tokens4snes/issues/222) | The Bell Below | **Code + dual-core CI (`bell-below-check`):** playable layered-town mystery (`examples/bell_below/`) with pad keyboard + verb/object strip, shoulder focus switching, SPC700 return-visit bell motif, bounded 65816 witness juxtaposition with authored fallback, and visible-screen/pad agent harness. |
| `19C` | [#70](https://github.com/pueo-labs/tokens4snes/issues/70) | Route finder | **Code + dual-core CI:** agentic host toolset discovering a playable route in an original title strictly from public screen observations, replaying from cold boot and a held-out edit. |
| `19C` | [#69](https://github.com/pueo-labs/tokens4snes/issues/69) | Idea Machine | **Code + dual-core CI (`idea-machine-check`):** define the `IdeaPitch` record (`T4S Slot v1` type 4) and export a console-generated pitch directly into a buildable `#20` maker project. |
| `19C` | [#79](https://github.com/pueo-labs/tokens4snes/issues/79) | Pitch model | **Code + dual-core CI:** compact pitch writer scored on playable, distinct and feasible plans vs templates, rejecting pitches that fail validation or fail to build. |
| `19C` | [#165](https://github.com/pueo-labs/tokens4snes/issues/165) | Bindery | **Code + dual-core CI (`bindery-check`):** playable sound-novel maker combining Quill keyboard, picture planner, Option A cues and `T4S Slot v1` saves to create, branch, reopen and export within measured SRAM. |

## Wave 20. Qualify and release

Keep audit checks, rights provenance, owner decisions and physical console verification on clear, independent tracks.

| PR slice | Issue | Area | Concrete deliverable and verification gate |
| --- | --- | --- | --- |
| `20A` | [#16](https://github.com/pueo-labs/tokens4snes/issues/16) | SNES preflight | **Code + CI:** extend header and multiplier checks to dynamic hazards, real far-bank accesses (`$40-$7D`/`$C0-$FF`) and SRAM aliasing, each with a planted failure test. |
| `20A` | [#17](https://github.com/pueo-labs/tokens4snes/issues/17) | Native auditor | **Code + dual-core CI:** cross-check remaining 65816 instructions, memory mappings and timing cases used by live kernels against Snes9x and Mesen-S; publish scope and any disagreements. |
| `20B` | [#49](https://github.com/pueo-labs/tokens4snes/issues/49) | Rights gate | **Code + CI (`rights-check`):** digest-verified inventory of every asset, source file, dataset, table and checkpoint; keep source releases strictly separate from any binary decision. |
| `20B` | [#153](https://github.com/pueo-labs/tokens4snes/issues/153) | Publication | **Code + CI (`publish-dryrun`):** model cards, licenses, held-out scores, controls, reproduction commands, board receipts and dry-run bundle validator; Hugging Face upload comes last after `#171`. |
| `Gate` | [#68](https://github.com/pueo-labs/tokens4snes/issues/68) | Hardware & regions | **Physical SNES hardware gate (pause for console run):** run bilingual routes under NTSC-J, NTSC-U and PAL 50 Hz; record board, console, controller, video, token IDs and CRC for every profile. |
| `Gate` | [#171](https://github.com/pueo-labs/tokens4snes/issues/171) | Owner decisions | **Owner decision gate (pause before flipping defaults):** record explicit choices on publishing host, share-alike eligibility, 4-vs-5 ternary packing, peripherals, Quick Draw, and edition defaults. |
| `Gate` | [#154](https://github.com/pueo-labs/tokens4snes/issues/154) | Rented compute | **Parked owner-spend gate:** keep local 4090 path reproducible; zero rental, external job or spend without explicit approval. |

## Dependencies that can otherwise stall work

| Start independently | Join when ready | Defer until then |
| --- | --- | --- |
| Stock and synthetic package tests, provisional expert proxy, measured kernel | Compare routing and packing on the same workloads | Final dimensions, parameter and latency promises |
| Deterministic task states and direct tool effects | Round-trip one action through the codec, then generate traces from execution | Learned multi-step tool chains and claims of general competence |
| Pad simulation and integer memo verification | Compare the predictor with and without speculative reranking | Background compute on every edit |
| Authored composer, checked quiz index, ordinary controller | Bring in the tested planner, expanded card catalog and speech separately | Party peripherals, optional boards and extra languages |
| Volatile songbook and a separate persistent picture recipe | Trial a selected favorite only as an explicit opt-in edition | Any default change to song persistence |

For new work, give each issue a primary wave, a PR slice and one falsifiable next check. Refresh this snapshot after each wave or material decision. Keep closed experiments and negative results linked from the [model index](models/README.md) and [verification notes](verification.md).
