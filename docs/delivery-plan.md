# Delivery plan for the open issues

The 2026-12-17 review found 94 open issues through #258. The release completes #258 and adds a dependency follow-up, #259. That leaves **94 open issues**. The dashboard counts closures in this plan. Earlier closures are outside its totals.

Start with the [94 issue work plan](issue-plan.md) for individual experiments and tests. See the [next evidence by wave](#next-evidence-by-wave). For the original requirements follow each issue link in the delivery history. See the [roadmap](../ROADMAP.md#waves) and the [two board profiles](models/model-program.md).

## Wave dashboard

| Wave | Focus | Closed | Open | Code and dual-core CI state | Remaining non-CI gates |
| --- | --- | ---: | ---: | --- | --- |
| Wave 12 | Baseline, controls, budgets, playable controls | 9 | 5 | Complete (`#209` to `#215`) | Human playtest / listening (`#40`, `#41`, `#43`, `#55`), slate review (`#156`) |
| Wave 13 | Custom-model foundation, trainer, boards, kernels | 12 | 19 | Complete (`#216` to `#226`, `#231`) | Local 4090 GPU runs, alternate GPU hardware, owner judge labels, `#133`/`#171` packing decision |
| Wave 14 | Pictures, critic, shape writer, save slots, Parlor Sketch | 0 | 7 | Complete (`#227` to `#231`) | Human 2AFC / recognizability, NES cross-repo link (`#72`), flash-cart save test, Quick Draw approval (`#171`) |
| Wave 15 | Independent S-DSP, English/JA speech, Signal Voice | 1 | 3 | Complete (`#232`, `#233`); `#99` closed | Blinded human intelligibility, native JA review, Kokoro corpus alignment, live 5-layer listening |
| Wave 16 | Music, SPC700 models, Woodshed, Singing Telegram | 0 | 9 | Complete (`#234`, `#235`) | Blind listening (`#42`, `#83`, `#161`, `#169`), edition decision (`#198`/`#171`) |
| Wave 17 | Decisions, on-console learners, tools, fact cards | 2 | 12 | Complete (`#236` to `#238`); `#141` and `#151` closed | Human playtest (`#159`, `#160`, `#162`, `#170`), real-cart SRAM drills |
| Wave 18 | Assistant reliability, Quill, Harbor-2, flagship & games | 0 | 22 | Complete (`#239` to `#242`) | 4090 flagship/dense training runs, human usability, overnight physical battery trial |
| Wave 19 | Finish games, The Bell Below, kit, maker, route finder | 2 | 12 | Complete (`#243` to `#245`); `#15` and `#97` closed | Human playtest across catalog, second-author modding trial (`#20`), blind club tags (`#9`), pitch ranking (`#69`/`#79`) |
| Wave 20 | Preflight, auditor, rights, publication, hardware | 3 | 4 | Code/CI complete (`#246`, `#247`); `#16`, `#17`, and `#153` closed | Physical NTSC-J / NTSC-U / PAL runs (`#68`), owner decisions (`#171`), parked compute (`#154`), release sign-off (`#49`) |
| Wave 21 | Full-tree 65816/SPC700 bug hunt, Rust security/clippy, docs & extended playtest kit | - | - | Complete (`#248`, `#249`, `#250`) | Source tag `v0.11.0` at `c5d767c`; `#252` phase 1 is `v0.11.1`; `v1.0.0` waits on `#68` + `#171` |
| Wave 22 | README gallery, host library suffixes, scheduled Windows and macOS host jobs | 2 | 0 | `#254` and `#252` closed. Both host jobs passed in run `50105628966` | Training, playtest, hardware, and owner gates |
| Waves 23 to 26 | Dependency coverage, assistant checks, trainer and regional replay, host showcase | 1 | 1 | #258 complete. Existing issue work remains counted in its original wave. | LLVM recheck (#259) |
| **Total** | **Waves 12 through 26** | **32** | **94** | **See the queue below** | **Training, evaluation, compatibility and decisions** |

## Next evidence by wave

Each issue has one primary row in this queue. The numbers in the first column are follow-up waves. The original delivery rows below identify what actually shipped. A working fixture does not close a request for a trained checkpoint, a blind trial or a hardware run.

| Wave | Work | Issues | Exit evidence |
| --- | --- | --- | --- |
| 23 | Build health | `#259` | Refresh both lockfiles, run RustSec and compile all four GPU engines. Recheck the LLVM conflict by 2027-01-07. |
| 24 | Tool traces | `#138`, `#139`, `#140`, `#144`, `#27` | Freeze the wire vocabulary and a held-out digest. Compare text and compact traces at matched work. Publish errors by tool, wrong writes, abstentions and paired results for the direct, rules and hybrid controls. |
| 24 | Cards and shortcuts | `#14`, `#146`, `#147`, `#148` | Replay missing, contradictory and stale card queries, verify cached tokens on both cores, then compare four keyboard designs and time to the first useful response with players. |
| 25 | Training inputs | `#39`, `#71`, `#86`, `#121`, `#125`, `#126`, `#128`, `#129` | Keep one artifact and failure case per family. Reproduce the integer score from raw inputs. Compare loader hashes, memory, optimizer traces, cooldown backtests and successive halving with full runs. Repeat on a second GPU vendor. |
| 25 | Corpus and tokenizer | `#134`, `#135`, `#136`, `#137` | Freeze eligible text and splits. Obtain blinded owner labels before promoting a judge. Compare weighted data, the two-seed teacher and EN/JA tokenizers, including wire slots and cartridge touch points. |
| 26 | Display and regions | `#68`, `#82` | Repeat the authored diagnostic on both cores, then exercise live speech, busy input, DMA and overscan at both timings. Audit locale and save compatibility separately. Record flash-cart cuts and console setups for each region. |
| 27 | Context and memory | `#1`, `#6`, `#18`, `#24`, `#25`, `#26`, `#145` | Replay cold, ROM prefix and resumed states through overflow. Compare 32 continuation IDs for each prefix, long-position errors, SRAM interruptions, sampler results and bits per byte by context length. |
| 27 | Candidate costs | `#122`, `#123`, `#130`, `#131`, `#132`, `#133` | Run one eligible local job at a time. Check float warm starts, integer mismatch counts, exact resume, recall heads, expert balance and lookup costs. Compare four and five weights per byte at equal ROM size before the owner chooses a layout. |
| 28 | Assistant candidates | `#76`, `#90`, `#142`, `#143`, `#149`, `#150`, `#157`, `#158`, `#205` | Train the selected chat, routed and dense candidates. Measure Fast, Quality and Overnight on the same tasks. Verify turns, cache and restart on both boards, then run the seven-night battery and player study. |
| 29 | Pictures | `#7`, `#72`, `#73`, `#74`, `#75`, `#168` | Compare planner, shape writer, critic and authored fallback on held-out captions. Run blinded recognition and preference trials, including unknown subjects. Share lessons with the sibling project only after evaluation and approval. |
| 29 | Speech | `#8`, `#77`, `#80`, `#166` | Check letter-to-sound, stress, kana timing, dialing, cancellation and audio during inference. Use cleared recordings and blinded transcription before claiming intelligibility. |
| 29 | Composition | `#13`, `#40`, `#41`, `#42`, `#43`, `#52`, `#83`, `#152`, `#161`, `#169`, `#198`, `#200` | Match note events under load for ten minutes and interrupt every favorite write. Compare club and backyard recordings blind, include hidden duplicates, test lyric selection and retain volatile defaults pending the edition decision. |
| 30 | Interactive decisions | `#55`, `#78`, `#159`, `#160`, `#162`, `#170` | Replay the same seeds against fixed policies. Verify lesson SRAM, reversal, opponent legality, two-pad scoring and false card challenges. Observe whether fresh players can explain the result and choose a rematch. |
| 30 | Return visits | `#2`, `#4`, `#9`, `#10`, `#11`, `#163`, `#164`, `#167`, `#222` | Replay all endings and second visits with controls. Test room isolation, village ledger cuts, live radio and cracked seals. Measure recall, drafting effort, mystery completion and listening with fresh participants. |
| 30 | Maker and routes | `#3`, `#20`, `#69`, `#70`, `#79`, `#165` | Ask a second author to edit and rebuild a clue offline. Round-trip a saved branching book, rank pitches blind and replay screen-only routes at fixed seeds on both cores. |
| 31 | Release decisions | `#23`, `#49`, `#154`, `#156`, `#171` | Record the comparison scope, slate, publication host, data rights, peripheral and edition decisions. Keep rented compute parked. Review the full asset inventory before any binary release. Require physical evidence and owner sign-off before 1.0. |

### Waves 23 through 27

| Issue | Change in this source release | Follow-up |
| --- | --- | --- |
| [#259](https://github.com/pueo-labs/tokens4snes/issues/259) | Wave 23 adds weekly trainer updates and [audits both lockfiles](verification.md#dependency-checks). | Recheck [CubeCL #2522](https://github.com/tracel-ai/cubecl/issues/2522) by 2027-01-07. |
| [#258](https://github.com/pueo-labs/tokens4snes/issues/258) | Wave 26 adds [three host showcase views](previews/README.md#host-showcase). The native capture remains canonical. | **Closed** by the pixel and depth tests. This adds no native parallax claim. |

Wave 24 exercises the [assistant fixture](verification.md#turn-machine-wire-format-v2-tool-kernels-and-agent-studio-139-140-141-138-144-27-14). The template split, protected data check, subtraction order and transactional rollback are now tested. Wave 25 covers [benchmark and curve input validation](models/training-playbook.md#before-comparing-trainer-runs). Wave 26 adds [JP, US and EU emulator probes](verification.md#cape-orion-regional-replay). The original issues stay open for the larger comparisons listed above.

Wave 27 replaces canned path results with a five-layer integer replay, a two-generation scene save and 60 window checks. The [verification notes](verification.md#context-policy-512-position-sram-lane-and-super-midnight-desk-18-24-25-26-1-6) separate these fixtures from the held-out model measurements.

For Waves 27 through 31 see the [model measurements](context-study.md), [Ferry save trials](playtest.md#morning-ferry), [listening protocol](voice-and-portrait.md), [village replay](verification.md#low-water-village) and [movie format](route-finder.md). The [issue plan](issue-plan.md) separates these results from remaining decisions.

## Wave 22 closure notes

| Issue | Area | State |
| --- | --- | --- |
| [#252](https://github.com/pueo-labs/tokens4snes/issues/252) | Windows and macOS host tools | **Closed.** Phase 1 is `v0.11.1` at `fa43eef`. Phase 2 is `.github/workflows/host-portable.yml`. `windows-latest` and `macos-latest` both passed in run `50105628966` (tree `3581493e3532cd7b9e384dff551dd273896ec14b`). The jobs do not run on pull requests or pushes, and they do not build libretro cores. |
| [#254](https://github.com/pueo-labs/tokens4snes/issues/254) | README previews | **Closed in Wave 22.** The README shows Cape Orion and the T4S Chat HELLO reply. Turtle and Night Bus, with their captions, are on [docs/previews/README.md](previews/README.md). |

## Execution order and rules

1. **Keep `main` green and stack cleanly.** Group changes by the evidence they need. Merge only after `cargo clippy --all-targets -- -D warnings`, `cargo test --locked`, `ci host`, `hygiene`, `audit`, `ci receipts --check-git-freshness`, and both independent libretro core jobs (Snes9x 1.63 and Mesen-S) pass.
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
| [#39](https://github.com/pueo-labs/tokens4snes/issues/39) | Model maker | PR `#216`, PR `#231` (localized kana pad entry + opt-in pipeline) | A scratch stock-shape student on the CC BY 4.0 pilot corpus was scored in integer form and replayed on both cores and mappings ([results](models/assistant.md#stock-shape-student-on-the-pilot-corpus-39)). The recipe is archived beside the results and the converter rejects a damaged checkpoint in a unit test. **Next:** the localized import and render replay in the issue. |
| [#71](https://github.com/pueo-labs/tokens4snes/issues/71) | Rust GPU backends | PR `#217` (CUDA/ROCm/Vulkan/Metal CI compile checks) | **Alternate GPU hardware:** verify loss and update parity on non-CUDA hardware beyond local RTX 4090 baseline. |
| [#126](https://github.com/pueo-labs/tokens4snes/issues/126) | Mapped corpus | PR `#217` (mmap corpus, mapped windows, bitset reply mask) | **Local 4090 benchmark:** measure resident RAM and cold-read throughput on multi-100M-token corpora. |
| [#125](https://github.com/pueo-labs/tokens4snes/issues/125) | GPU overhead | PR `#217` (loop overhead reductions, matched CPU checks) | **Local 4090 profile:** isolate transfers and kernel launches on real forward, backward and AdamW steps with matched state. |
| [#128](https://github.com/pueo-labs/tokens4snes/issues/128) | Schedules | PR `#217` (WSD schedule, cooldown fork, restart check) | On two seeds, warmup-stable-decay with cooldown branches beat matched cosine runs by 0.015 float bits per byte at 923M tokens, and a three-point fit predicted the final score within 0.0003 ([results](models/assistant.md#schedule-comparison-on-the-pilot-corpus-128)). **Next:** repeat at 2B tokens and on a second shape before changing the trainer default. |
| [#129](https://github.com/pueo-labs/tokens4snes/issues/129) | Small sweeps | PR `#217` (packed multi-model sweep, successive halving, `model fit`) | **Local 4090 run:** compare successive halving against full controls and audit discarded candidates. |
| [#134](https://github.com/pueo-labs/tokens4snes/issues/134) | Assistant mix | PR `#218` (quality weighting, diff sampling, cooldown mix) | **Local 4090 run:** inventory eligible sources and compare mix ablations on protected dev families. |
| [#137](https://github.com/pueo-labs/tokens4snes/issues/137) | Judge validation | PR `#217` (`judge-validate` Cohen kappa / precision / abstention) | **Owner labels:** collect blinded owner labels and verify agreement before using the local judge to filter data. |
| [#135](https://github.com/pueo-labs/tokens4snes/issues/135) | Distillation | PR `#218` (same-vocab logit distillation + top-k store) | **Local 4090 run:** compare distilled student vs hard-target control at equal work and score integer outputs. |
| [#136](https://github.com/pueo-labs/tokens4snes/issues/136) | Tokenizer v2 | PR `#218` (chat merges, reclaimed bytes, wire symbols) | **Freeze with `#140`:** finalize vocabulary sweep on EN+JA alongside Wave 17 wire codec v2. |
| [#121](https://github.com/pueo-labs/tokens4snes/issues/121) | Integer reference | PR `#220` (generic-shape integer ref + scoring + gen) | **Scale check:** verify boundary/overflow cases on larger recurrent/routed shapes before flagship freeze. |
| [#122](https://github.com/pueo-labs/tokens4snes/issues/122) | Int8 QAT | PR `#220` (bit-exact QAT + tie rounding, 0 mismatches) | **Local 4090 run:** verify zero mismatch across multi-million-step GPU QAT checkpoints. |
| [#123](https://github.com/pueo-labs/tokens4snes/issues/123) | Ternary and 2-bit | PR `#220` (float warm-start + ternary/2-bit QAT) | **Local 4090 run:** measure integer loss delta on full warm-started ternary vs 2-bit runs. |
| [#130](https://github.com/pueo-labs/tokens4snes/issues/130) | Recurrent family | PR `#226` (`recurrent-check`, E4 recall arms, `T4SRST01`, `t4s-pkg-v1`) | **Local 4090 run:** train E4 recall arms (`none`, `gated-delta`, `window-attn`) at full scale and verify state bytes. |
| [#131](https://github.com/pueo-labs/tokens4snes/issues/131) | Routed experts | PR `#226` (`moe-bakeoff` X1/X2 arms, nested dropout 2/4/8; a toy smoke test only) | **Local 4090 run:** two-seed X1/X2 bake-off measuring expert balance, active work, route flips and held-out loss. |
| [#132](https://github.com/pueo-labs/tokens4snes/issues/132) | Capacity alternatives | PR `#226` (`rom-capacity-study` E5 arms a through f; a toy smoke test only) | **Local 4090 run:** 100M+ token E5 study pricing index bytes, miss paths and coverage at fixed ROM budget. |
| [#133](https://github.com/pueo-labs/tokens4snes/issues/133) | Packing decision | PR `#223`, PR `#226` (`pack-study` t3/t4/t5-p1/t5-p2 bounds + 65816 clocks) | **4090 proxy + `#171` decision:** pick 4-per-byte vs 5-per-byte at equal 6 MiB budget before freezing flagship shape. |
| [#23](https://github.com/pueo-labs/tokens4snes/issues/23) | Historical Qwen | Comparator under D18/D25 | **Owner disposition:** close as superseded by `#149`/`#150` or require mapped build and supported-context replay. |

## Wave 14. Make pictures answer the prompt

**All 7 issues have landed code, integer references, and dual-core Snes9x/Mesen-S CI receipts (PRs `#227` to `#231`); remaining gates are human evaluations, hardware saves, cross-repo posting, and Quick Draw approval:**

| Issue | Area | Landed receipts | Next evidence and remaining gate |
| --- | --- | --- | --- |
| [#73](https://github.com/pueo-labs/tokens4snes/issues/73) | Fast planner | PR `#227` (`planner-check`, pairwise scorer `58.5%` vs `36.6%`, T0 exact `<= 11f`) | **Human 2AFC (`169` pairs) + sealed scoring** once candidate freezes. |
| [#75](https://github.com/pueo-labs/tokens4snes/issues/75) | Picture critic | PR `#228` (`critic-check`, `14/14` planted defects, `12/12` held-out pairs, T0 exact) | **Human caption-fit agreement and pairwise look test.** |
| [#74](https://github.com/pueo-labs/tokens4snes/issues/74) | Shape writer | PR `#229` (`shape-check`, `.shp` grammar, native 4bpp rasterizer, `9/9` semantic witnesses vs `1/9` retrieval) | **Large-corpus holdout training + human forced-choice recognizability.** |
| [#82](https://github.com/pueo-labs/tokens4snes/issues/82) | Save slots | PR `#230`, PR `#232` (`save-slots-check`, `T4S Slot v1`, 15 distinct host-synthesised torn SRAM images recovered on the core, `saves` CLI + WAV export) | **Flash-cart and real-cartridge power-cut verification (`#68`).** |
| [#7](https://github.com/pueo-labs/tokens4snes/issues/7) | Prompt Painter | PR `#231` (`picture-pad-check`, unmodified ROM pad entry, 64-byte cap, Mode-7 guard, SRAM reload) | **Human comparison** of same prompts with and without learned cells. |
| [#168](https://github.com/pueo-labs/tokens4snes/issues/168) | Parlor Sketch | PR `#231` (`parlor-check`, 4 MiB HiROM + 6 MiB ExHiROM, MOSAIC reveal, buzz, Fix It, SRAM) | **Human recognizability (`>= 60%`) + `#171` Quick Draw approval** for sketch guesser. |
| [#72](https://github.com/pueo-labs/tokens4snes/issues/72) | NES/SNES lessons | PR `#231` (`docs/models/text-to-console-graphics-lessons.md`) | **Owner approval** to post cross-repo paired transfer notes on `pueo-labs/Tokens4NES`. |

## Wave 15. Make speech useful

**`#99` is closed. The other 3 issues have landed code, integer references, and dual-core Snes9x/Mesen-S CI receipts (PR `#232` + Wave 15 speech suite). Their remaining gates are blinded human listening, native Japanese review, and real-corpus alignment runs:**

| Issue | Area | Landed receipts | Next evidence and remaining gate |
| --- | --- | --- | --- |
| [#99](https://github.com/pueo-labs/tokens4snes/issues/99) | S-DSP reference | PR `#232` (`sdsp-check`, Apache-2.0 32 kHz S-DSP + SPC700 runner, `r >= 0.980`, 3/3 planted defects, WAV export) | **Closed** 2026-12-16. Physical audio comparison stays on `#68`. |
| [#77](https://github.com/pueo-labs/tokens4snes/issues/77) | Speech front end | Wave 15 PR 2 (`speech-fe-check`, `3,677 B <= 16 KiB`, `99.0%` on 30 authored OOV words vs `59.6%` rules, duration tree fitted to a synthetic fixture only, T0 exact) | **Sealed evaluation + blinded human listening** on held-out English words. |
| [#8](https://github.com/pueo-labs/tokens4snes/issues/8) | Signal Voice | Wave 15 PR 2 (`signal-voice-check`, `2,500 B <= 4 KiB` ARAM Option A formant voice, `0f` onset, `1f` NMI mouth skew, mute/cancel/fault) | **Blinded human word transcription + full 5-layer `stories260K` live listening integration.** |
| [#80](https://github.com/pueo-labs/tokens4snes/issues/80) | Japanese | Wave 15 PR 2 (`speech-ja-check`, JSUT/JVS/JSSS/ReazonSpeech rejected, 128 B mora timing, 24/24 kana lines, 92-pc mora-BPE, T0 exact) | **Native Japanese speaker review + real Kokoro/Common Voice JA corpus alignment runs.** |

## Wave 16. Compose something worth hearing again

**Code and dual-core CI landed in PRs `#234` (`16A`) and `#235` (`16B`), hardened in Wave 21A (`#248`).** Default 256 KiB A Good Measure ROM stays strictly volatile (`$FFD6=$00, $FFD8=$00`) pending `#171`.

| PR slice | Issue | Area | Landed receipts and remaining gate |
| --- | --- | --- | --- |
| `16A` (`#234`) | [#152](https://github.com/pueo-labs/tokens4snes/issues/152) | SPC700 models | **Landed (`woodshed-check`):** 64 KiB APURAM budget reporter (`9,197 B` used, `56,339 B` slack; full ceiling `53,254 <= 65,536 B`) + `>99%` bar-boundary deadline slack on both cores. |
| `16A` (`#234`, `#248`) | [#161](https://github.com/pueo-labs/tokens4snes/issues/161) | Woodshed | **Landed (`woodshed-check`):** 4M/6M 12-bar blues trio (`examples/woodshed/woodshed.s` + `woodshed_trio.spcasm`), 2 KiB resident SPC700 Markov model, tempo/fill/trade-4s/X-Y-B vibraphone solos; **remaining:** blind listening. |
| `16A` (`#234`) | [#13](https://github.com/pueo-labs/tokens4snes/issues/13) | Pulse Deck | **Landed (`pulse-check`):** live one-bar fill/undo under echo load and verified downbeat recovery; **remaining:** human playtest. |
| `16A` (`#234`) | [#52](https://github.com/pueo-labs/tokens4snes/issues/52) | Afterimage Sessions | **Landed (`afterimage-check`):** multi-section build, release and thematic return verification; **remaining:** blind listening. |
| `16B` (`#235`) | [#83](https://github.com/pueo-labs/tokens4snes/issues/83) | Song writer | **Landed (`song-writer-check`):** `t4s-pkg-v1` family 6 (`song-writer`), scansion/rhyme/novelty/copying checks + T0 exact 65816 replay; **remaining:** blind listening. |
| `16B` (`#235`, `#249`) | [#42](https://github.com/pueo-labs/tokens4snes/issues/42) | Composition | **Landed (`song-listen-pack`, `song-writer-check`):** harmony cadence separation (`C/G -> G2` vs `Am7 -> A2`) + equal-loudness RMS-normalized blind-listening pack builder (`--seed`); **remaining:** human blind listening. |
| `16B` (`#235`) | [#200](https://github.com/pueo-labs/tokens4snes/issues/200) | Notebook choice | **Landed (`song-writer-check`):** authored-weight lyric-fix candidate choice on Read-it-back driving 16 Matt pose hooks + clean B-cancel fallback; **remaining:** human playtest. |
| `16B` (`#235`, `#248`) | [#169](https://github.com/pueo-labs/tokens4snes/issues/169) | Singing Telegram | **Landed (`telegram-check`):** 4M/6M cartridge (`examples/singing_telegram/telegram.s`), concurrent 65816 drafting + SPC700 vamp, Option A formant singing, karaoke highlight, B-cancel, X replay; **remaining:** blind listening. |
| `16B` (`#235`, `#248`) | [#198](https://github.com/pueo-labs/tokens4snes/issues/198) | Battery favorites | **Landed (`song-writer-check` opt-in `bench_measure_favs.s`):** 2-slot `T4S Slot v1` battery favorites, 2x-A overwrite confirm, atomic alternating-page commit, torn-write recovery, `.mid`+`.wav` export; default GM stays volatile pending `#171`. |

## Wave 17. Decisions, learning and tools

**Code and dual-core CI landed in PRs `#236` (`17A`), `#237` (`17B`), and `#238` (`17C`), hardened in Wave 21A (`#248`).**

| PR slice | Issue | Area | Landed receipts and remaining gate |
| --- | --- | --- | --- |
| `17A` (`#236`) | [#78](https://github.com/pueo-labs/tokens4snes/issues/78) | Game decisions | **Landed (`decisions-check`):** unified decision benchmark across Vanishing Act, Comet Dispatch and TURTLE (`t4s-pkg-v1` family 5); **remaining:** broader challengers + human playtest. |
| `17A` (`#236`) | [#151](https://github.com/pueo-labs/tokens4snes/issues/151) | On-console learners | **Closed** 2026-12-16. **Landed (`learners-check`):** multiplication-free 65816 Tsetlin learner + bit-exact Rust twin verifying online updates, forgetting, overflow, SRAM bounds and training parity. |
| `17A` (`#236`, `#248`) | [#159](https://github.com/pueo-labs/tokens4snes/issues/159) | Jackdaw | **Landed (`jackdaw-check`):** 4M/6M praise-taught bird (`examples/jackdaw/`) with readable `L` thought viewer, preference reversal, and clean-slate `Start` reset; **remaining:** human playtest + real-cart SRAM drill. |
| `17A` (`#236`, `#248`) | [#160](https://github.com/pueo-labs/tokens4snes/issues/160) | Riposte | **Landed (`riposte-check`):** 4M/6M fencing salle (`examples/riposte/`) with visible tells, fixed vs adaptive 8-state rival, `Start` rematch; **remaining:** human playtest. |
| `17B` (`#237`) | [#139](https://github.com/pueo-labs/tokens4snes/issues/139) | Turn machine | **Host checks.** Note, timer and dice state rolls back on bad replies. The 20-case fixture is separate from the requested sealed comparison. |
| `17B` (`#237`) | [#140](https://github.com/pueo-labs/tokens4snes/issues/140) | Wire codec v2 | **Host checks.** Escaped braces, numeric widths, argument signatures and malformed frame rejection. Full-corpus X3 remains open. |
| `17B` (`#237`) | [#141](https://github.com/pueo-labs/tokens4snes/issues/141) | Tool catalog | **Closed** 2026-12-16. **Landed (`studio-check`):** closed tool catalog (`Pure`, `Session`, `ConfirmPersist`), Rust refs, 65816 kernels, cancel/duplicate/refusal proofs. |
| `17B` (`#237`) | [#138](https://github.com/pueo-labs/tokens4snes/issues/138) | Tool data | **Host checks.** The 50 cases check real template separation and protected strings. Larger exports and rejection breakdowns remain open. |
| `17B` (`#237`) | [#144](https://github.com/pueo-labs/tokens4snes/issues/144) | Policy margin | **Development fixture.** A fixed margin separates intent classes. Full X4 performance and per-tool calibration remain open. |
| `17B` (`#237`) | [#27](https://github.com/pueo-labs/tokens4snes/issues/27) | Tool selection | **Partial.** Keep the synthetic margin exercise separate from the [checkpoint evidence](verification.md). Measure task success and wrong shortcuts by mode. |
| `17B` (`#237`, `#248`) | [#14](https://github.com/pueo-labs/tokens4snes/issues/14) | Agent Studio | **Landed (`studio-check`):** 4-tab 32 KiB pad studio (`examples/agent_studio/`) linking `#141` tool kernels and Wave 1 benchmark summary; **remaining:** live neural read-aloud. |
| `17C` (`#238`) | [#146](https://github.com/pueo-labs/tokens4snes/issues/146) | Fact cards | **Landed (`fact-cards-check`):** rights-tracked offline ROM fact-card builder, impact-ordered index, exact guard and abstention metrics. |
| `17C` (`#238`, `#248`) | [#162](https://github.com/pueo-labs/tokens4snes/issues/162) | Lantern Quiz | **Landed (`quiz-check`):** 4M/6M zero-stall 16-question quiz (`examples/lantern_quiz/`) refereed by `#146` cards with `L` Fact-Card Challenge and rematch; **remaining:** human playtest. |
| `17C` (`#238`, `#248`) | [#170](https://github.com/pueo-labs/tokens4snes/issues/170) | Copy Desk | **Landed (`copydesk-check`):** 4M/6M 20-item wire fact-checking desk (`examples/copy_desk/`) with `X` Clippings File and rematch; **remaining:** human playtest. |

## Wave 18. Make the assistant reliable before making it larger

**Code and dual-core CI landed in PRs `#239` (`18A`), `#240` (`18B`), `#241` (`18C`), and `#242` (`18D`), hardened in Wave 21A (`#248`).**

| PR slice | Issue | Area | Landed receipts and remaining gate |
| --- | --- | --- | --- |
| `18A` (`#239`) | [#148](https://github.com/pueo-labs/tokens4snes/issues/148) | Quill keyboard | **Landed (`quill-check`):** `typing-sim` benchmark + 65816 predictive pad keyboard with next-word chips; **remaining:** human pad typing trial. |
| `18A` (`#239`) | [#147](https://github.com/pueo-labs/tokens4snes/issues/147) | Typing overlap | **Landed (`overlap-check`):** anchor/memo verification, stale-prefix invalidation on edit, speculative vs non-speculative timing. |
| `18A` (`#239`) | [#205](https://github.com/pueo-labs/tokens4snes/issues/205) | T4S Chat | **Landed (`almanac-check`, `cast-check`):** three independent threads (`Rune`, `Mara`, `Rune #2`), confirmed note effects, explicit refusal; **remaining:** full 4090 weights + human playtest. |
| `18A` (`#239`) | [#157](https://github.com/pueo-labs/tokens4snes/issues/157) | Harbor Almanac | **Landed (`almanac-check`):** 4M/6M flagship assistant desk (`examples/harbor_almanac/`) with 3 threads, Quill chips, `#146` cards, closed tools, tray SRAM; **remaining:** 4090 weights + human usability. |
| `18B` (`#240`) | [#18](https://github.com/pueo-labs/tokens4snes/issues/18) | Long context | **Landed (`context-policy-check`, `terminal512-check`):** 256/512-pos stress, on-cart DRY guard, SRAM prefix restoration with exact integer cache receipts. |
| `18B` (`#240`) | [#25](https://github.com/pueo-labs/tokens4snes/issues/25) | ROM prefixes | **Landed (`context-policy-check` + DMA replay):** ROM K/V prefix restore verified byte for byte against fresh prefill with cycle/memory accounting. |
| `18B` (`#240`) | [#26](https://github.com/pueo-labs/tokens4snes/issues/26) | Context policy | `context-policy-check` exercises eviction, anchors, state cards and token saves on a synthetic route. The two-model overflow study remains open. |
| `18B` (`#240`) | [#24](https://github.com/pueo-labs/tokens4snes/issues/24) | Host scoring | **Landed (`ci host` + `eval`/`eval-ablation`):** pinned held-out BPB suite, context sweep, sampler bake-off and 300-story diagnostic. |
| `18B` (`#240`) | [#1](https://github.com/pueo-labs/tokens4snes/issues/1) | Story terminal | **Landed (`terminal512-check`, `terminal-decode-check`):** live 256-pos instrument + 64 KiB SRAM 512-pos HiROM KV proof; **remaining:** physical console check (`#68`). |
| `18B` (`#240`) | [#6](https://github.com/pueo-labs/tokens4snes/issues/6) | Midnight Desk | **Landed (`midnight-desk-check`):** scripted menu-topic desk (`examples/midnight_desk/`) with a 256-position budget counter, scripted distractor and refusal branches, and SRAM cold reload; no model runs; **remaining:** 4090 dialogue weights. |
| `18C` (`#241`) | [#142](https://github.com/pueo-labs/tokens4snes/issues/142) | Assistant SFT | **Landed (`recipes-check` + trainer):** reply-only loss and format mix in the trainer; promotion rules for the known-fact filter and faithfulness data, tested on planted fixtures only; **remaining:** local 4090 training runs and every measured result. |
| `18C` (`#241`) | [#143](https://github.com/pueo-labs/tokens4snes/issues/143) | Post-training | **Landed (`recipes-check`):** the stage-order rule with its random-reward control, tested on planted fixtures. The trainer has no KTO, ORPO or GRPO loss yet; **remaining:** those losses and local 4090 runs. |
| `18C` (`#241`) | [#145](https://github.com/pueo-labs/tokens4snes/issues/145) | Recurrent runtime | The MF01 test recurrence has fixed anchors, four undo slots and two battery pages. Learned state, digest binding and measured recall remain open. |
| `18C` (`#241`) | [#76](https://github.com/pueo-labs/tokens4snes/issues/76) | Harbor-2 chat | **Landed (`morning-ferry-check` + `recurrent-check`):** runtime and trainer plumbing verified; **remaining:** multi-100M local 4090 training run + sealed paired-fact eval. |
| `18C` (`#241`) | [#149](https://github.com/pueo-labs/tokens4snes/issues/149) | Routed flagship | **Landed (`almanac-check` + `moe-bakeoff` + 4M/6M boards):** runtime and packing verified; the bake-off is a toy smoke test; **remaining:** 4090 X1/X2 + E5 + `#133`/`#171` shape freeze and training. |
| `18C` (`#241`) | [#150](https://github.com/pueo-labs/tokens4snes/issues/150) | Dense writer | **Landed (`morning-ferry-check` 4M/6M):** deterministic resume runtime verified; **remaining:** local 4090 dense writer training + flagship comparison. |
| `18C` (`#241`) | [#90](https://github.com/pueo-labs/tokens4snes/issues/90) | Elite comparator | **Landed (`recipes-check`):** byte-ledger planning estimate only; **remaining:** local 4090 Elite vs flagship run. |
| `18C` (`#241`, `#248`) | [#158](https://github.com/pueo-labs/tokens4snes/issues/158) | Morning Ferry | [Six letters](playtest.md#morning-ferry), a separate 120-ID relay, eight boots and 334 simulated cut boundaries per mapping. Trained replies and the seven-night trial remain open. |
| `18D` (`#242`) | [#163](https://github.com/pueo-labs/tokens4snes/issues/163) | Night School | **Landed (`school-check`):** 4M/6M 16-card Kana Leitner SRAM tutor with a host deck table lint on the hint strings (they are not in the ROM) and torn-Page-B recovery; **remaining:** human retention trial. |
| `18D` (`#242`) | [#164](https://github.com/pueo-labs/tokens4snes/issues/164) | Fair Copy | **Landed (`faircopy-check`):** 4M/6M pad-only poetry desk with opt-in rhyme chips, `L` diff rewrite, SRAM export; **remaining:** human drafting trial. |
| `18D` (`#242`, `#248`) | [#166](https://github.com/pueo-labs/tokens4snes/issues/166) | Night Line | **Landed (`nightline-check`):** 4M/6M telephone drama with `#77` lexicon (`87.1%`), Option A formant speech, `B` hang-up, `X` SRAM redial, `Select` mute; **remaining:** human audio trial. |
| `18D` (`#242`, `#248`) | [#167](https://github.com/pueo-labs/tokens4snes/issues/167) | Sealed Storybook | **Landed (`storybook-check`):** 4M/6M 4-book memoized reader + `Y` live 65816 Proof View (`WAX SEAL` SRAM + planted `CRACKED SEAL` detection); **remaining:** neural memoization + human playtest. |

## Wave 19. Finish the games and let others build them

**Code and dual-core CI landed in PRs `#243` (`19A`), `#244` (`19B`), and `#245` (`19C`), hardened in Wave 21A/21B (`#248`, `#249`).**

| PR slice | Issue | Area | Landed receipts and remaining gate |
| --- | --- | --- | --- |
| `19A` (`#243`) | [#15](https://github.com/pueo-labs/tokens4snes/issues/15) | 65816 kit | **Closed** 2026-12-16. **Landed (`kit-companion-check`):** relocatable direct-page (`D=$1200`) DMA-safe kit lifecycle with live `B`-cancel and second consumer (`Signal Watch`). |
| `19A` (`#243`) | [#3](https://github.com/pueo-labs/tokens4snes/issues/3) | Notice Board | **Landed (`maker-wave19-check`):** edited Notice Board deterministic regeneration across all 12 graph edges and 31 pad checkpoints on both cores. |
| `19A` (`#243`, `#248`) | [#20](https://github.com/pueo-labs/tokens4snes/issues/20) | SNES game maker | **Landed (`maker-wave19-check`, `idea-machine-check`, `bindery-check`):** second genre (`signal-watch`), `game-maker new --from-idea` / `--from-save`, standalone verify; **remaining:** second-author usability trial. |
| `19A` (`#243`, `#248`) | [#97](https://github.com/pueo-labs/tokens4snes/issues/97) | Wait companion | **Closed** 2026-12-16. **Landed (`kit-companion-check`):** reusable `wait_companion.inc` with 10 step poses, 0 extra frames, 4-scanline peak, identical T2 token CRC (`$8318`) with companion ON vs OFF. |
| `19B` (`#244`) | [#2](https://github.com/pueo-labs/tokens4snes/issues/2) | Midnight Signal | **Landed (`catalog-wave19-check`):** bilingual EN/JA second-visit battery callbacks verified on both cores; **remaining:** longer live weights + human playtest. |
| `19B` (`#244`) | [#4](https://github.com/pueo-labs/tokens4snes/issues/4) | Super Museum | **Landed (`catalog-wave19-check`):** Ferry Chest SRAM second-visit and turntable/live guard verified; **remaining:** additional cases + human playtest. |
| `19B` (`#244`) | [#9](https://github.com/pueo-labs/tokens4snes/issues/9) | Intermission Club | **Landed (`catalog-wave19-check`):** two-room SRAM set-list second visit verified; **remaining:** blind club-tag listening study. |
| `19B` (`#244`) | [#10](https://github.com/pueo-labs/tokens4snes/issues/10) | Super Low Water | [Low Water](playtest.md#low-water) has a separate native village, 31 ledger states, 155 views and 310 simulated cut boundaries. Live rumors and human trials remain open. |
| `19B` (`#244`) | [#11](https://github.com/pueo-labs/tokens4snes/issues/11) | Super Nowhere AM | Night Bus checks track controls and stop. Night Line covers phone calls. The spoken broadcast, reproducible counter, interrupted append and human radio trial remain open. |
| `19B` (`#244`, `#248`, `#249`) | [#222](https://github.com/pueo-labs/tokens4snes/issues/222) | The Bell Below | **Landed (`bell-below-check`):** Mode 1 layered-town mystery (`examples/bell_below/`), screen-only agent, `bell-below-v1` (fits `6/6` authored pairs, `2/2` unseen pairings, T0 exact), cold-boot return skies + SPC700 bell motifs; **remaining:** human playtest. |
| `19C` (`#245`, `#249`) | [#70](https://github.com/pueo-labs/tokens4snes/issues/70) | Route finder | **Landed (`route-finder-check`):** screen-only RGB555 save-state BFS + TAS optimizer + fresh cold-boot replay on baseline Notice Board, an edited Notice Board ROM (nothing is fitted, so it is not a held-out set), and Midnight Signal EN + SSRF-hardened local planner guard. |
| `19C` (`#245`, `#249`) | [#69](https://github.com/pueo-labs/tokens4snes/issues/69) | Idea Machine | **Landed (`idea-machine-check`):** `ItemType::IdeaPitch` (`T4S Slot v1` type 4), `21x21` RGB `IP1` matrix == `.srm`, `game-maker new --from-idea` + `verify`; **remaining:** blind human pitch ranking. |
| `19C` (`#245`, `#249`) | [#79](https://github.com/pueo-labs/tokens4snes/issues/79) | Pitch model | **Landed (`idea-machine-check`):** `idea-critic-v1` (`t4s-pkg-v1` family 3, search raises its own score on `32/32` probe seeds, an objective check only, T0 exact, `B`-cancel); **remaining:** blind human pitch ranking. |
| `19C` (`#245`, `#249`) | [#165](https://github.com/pueo-labs/tokens4snes/issues/165) | Bindery | **Landed (`bindery-check`):** 4M/6M 5-scene sound-novel maker (`examples/bindery/`), `#73` planner backdrops, 3/3 planted Proof Checker rejections, Play Mode, torn Page B recovery, `game-maker new --from-save`; **remaining:** authoring trial. |

## Wave 20. Qualify and release

**Code and CI landed in PRs `#246` (`20A`) and `#247` (`20B`), with full-tree Wave 21 bug-hunt/security/docs polish in PRs `#248` to `#250`. Hardware, spend and owner policy gates stay explicitly open:**

| PR slice | Issue | Area | Landed receipts and remaining gate |
| --- | --- | --- | --- |
| `20A` (`#246`, `#249`) | [#16](https://github.com/pueo-labs/tokens4snes/issues/16) | SNES preflight | **Closed** 2026-12-16. **Landed (`preflight-check` in `ci host`):** LoROM 64 KiB SRAM aliasing, far-bank OOB, static D3 HDMA `BBAD`/`HDMAEN`, weight-column/header overlap (5/5 planted twins rejected fail-closed). |
| `20A` (`#246`) | [#17](https://github.com/pueo-labs/tokens4snes/issues/17) | Native auditor | **Closed** 2026-12-16. **Landed (`cpu-audit-check`):** 3-way 65816 cross-check (`0/32` disagreements across analytical, Rust `Cpu`, Snes9x 1.63, Mesen-S) + planted 1-bit divergence + auto-joypad phase bench. |
| `20B` (`#247`, `#249`) | [#49](https://github.com/pueo-labs/tokens4snes/issues/49) | Rights gate | **Landed (`rights-check` in `ci host`):** digest-verified inventory across all tracked assets, 69 PNGs, 20 WAVs, 43 sealed-manifest entries, homebrew notice, 6/6 planted controls; **remaining:** owner sign-off before any binary/weight publication. |
| `20B` (`#247`, `#249`) | [#153](https://github.com/pueo-labs/tokens4snes/issues/153) | Publication | **Closed** 2026-12-16. **Landed (`model-card`, `publish-dryrun` in `ci host`):** model cards with Wilson 95% CIs, local `t4s-pkg-v1` candidate repo stager/validator (`bell-below-v1`, `idea-critic-v1`, `harbor-3.5m-pre1` blocked), 5/5 planted controls, 0 uploads. Hugging Face upload stays on `#171`. |
| `Gate` | [#68](https://github.com/pueo-labs/tokens4snes/issues/68) | Hardware & regions | **Partial.** [Authored replay](verification.md#cape-orion-regional-replay) covers both locales and three profiles in both emulators. Live timing, locales beyond EN/JA and physical equipment records remain open. |
| `Gate` | [#171](https://github.com/pueo-labs/tokens4snes/issues/171) | Owner decisions | **Owner decision gate (pause before flipping defaults):** record explicit choices on publishing host, share-alike eligibility, 4-vs-5 ternary packing, peripherals, Quick Draw, and edition defaults. |
| `Gate` | [#154](https://github.com/pueo-labs/tokens4snes/issues/154) | Rented compute | **Parked owner-spend gate:** keep local 4090 path reproducible; zero rental, external job or spend without explicit approval. |

## Wave 22. Keep the front page small and prove the host tools on Windows and macOS

| Issue | Area | This change | Remaining gate |
| --- | --- | --- | --- |
| [#254](https://github.com/pueo-labs/tokens4snes/issues/254) | README previews | Two images on the README (Cape Orion and T4S Chat). Turtle and Night Bus keep their captions on [docs/previews/README.md](previews/README.md). The gallery check expects those two README images and still requires each one in the capture table. | **Closed** when this change is on `main`. |
| [#252](https://github.com/pueo-labs/tokens4snes/issues/252) | Portable host CI | `host-portable.yml` is nightly plus manual dispatch on `windows-latest` and `macos-latest`. It builds cc65 `555282497c3ecf8b313d87d5973093af19c35bd5`, then `cargo test`, strict clippy, and a release build of both host crates. Capture routes match `*_libretro` by file stem. The shape softmax is an IEEE series. | **Closed.** Both jobs passed in run `50105628966`. No host binaries are attached to releases. |

The other open issues stay open. Their next evidence is a local multi-100M training run, a human playtest or listening study, a recorded physical SNES, or an owner decision. This wave does not treat emulator receipts as those results.

## Dependencies that can otherwise stall work

| Start independently | Join when ready | Defer until then |
| --- | --- | --- |
| Stock and synthetic package tests, provisional expert proxy, measured kernel | Compare routing and packing on the same workloads | Final dimensions, parameter and latency promises |
| Deterministic task states and direct tool effects | Round-trip one action through the codec, then generate traces from execution | Learned multi-step tool chains and claims of general competence |
| Pad simulation and integer memo verification | Compare the predictor with and without speculative reranking | Background compute on every edit |
| Authored composer, checked quiz index, ordinary controller | Bring in the tested planner, expanded card catalog and speech separately | Party peripherals, optional boards and extra languages |
| Volatile songbook and a separate persistent picture recipe | Trial a selected favorite only as an explicit opt-in edition | Any default change to song persistence |

For new work, give each issue a primary wave, a PR slice and one falsifiable next check. Refresh this snapshot after each wave or material decision. Keep closed experiments and negative results linked from the [model index](models/README.md) and [verification notes](verification.md).
