# Text-to-Console-Graphics Lessons for Tokens4SNES and Tokens4NES (#72)

This document summarizes what worked, what failed, and what translates from the Tokens4SNES picture stack (`#7`, `#73`, `#74`, `#75`, `#82`, `#168`) to the NES sibling project (`pueo-labs/Tokens4NES`, Ricoh 2A03/2C02). Every timing or score below carries its evidence level; no real-hardware timing is claimed before physical hardware runs under `#68`.

## 1. What failed and why

1. **Per-cell block prediction from a caption (`Picture Letters`, #7):**
   - Predicting two palette bits for each `16 x 12` postcard cell directly from hashed caption bigrams learned familiar training drawings (`>= 98%` cell accuracy) and could recombine two known panels split on `" and "`, or order two fixed flags with a two-half encoder (`8/8` pairs improved).
   - It **never beat nearest-drawing retrieval on unseen subjects** (`0.344` vs `0.353` on the moth, `0.403` vs `0.543` on the bell; see [console-graphics.md](console-graphics.md)). A direct pixel/cell classifier lacks part structure, spatial relations, and compositional grounding: changing one word or asking for an unseen subject collapses toward an average of training blobs.
2. **Post-processing bevels and dithering on flat block grids:**
   - Adding automatic bevel borders or Bayer/checker dithering on top of coarse cell predictions made prints look noisier and less readable than clean flat fills on a 256x224 NTSC screen. Clean silhouette contours, hue-shifted 4-step material ramps, and intentional pixel-art outline cleanup beat post-hoc texture filters.
3. **Blind uniform RGB subtraction for night lighting (H6):**
   - Subtracting a constant RGB offset from daytime 15-bit BGR555 palettes to create night scenes merged `5` of `48` adjacent ramp steps to pure black (`0x0000`: hull, trunk, wood, wood2, dark), destroying figure-ground separation and internal form. Night scenes require dedicated light-aware ramps with a dark-floor guard (enforced in the `#75` exact critic `DEF_CONTRAST` check).
4. **Random train/test splits on small synthetic scene corpora:**
   - On a few thousand synthetic scenes, a random 80/20 split puts unseen compounds in ~18% of test rows and leaks easy templates into the rest. Evaluation must always report **separate strata** (in-distribution, paraphrase, held-out pairs, role swaps, novel combinations, and unknown/nonsense inputs).
5. **Hand-written scalar critics without an invariant legality gate:**
   - Before `#75`, the hand-written `Composer::critic` missed `9/14` planted severe defects (including dropped/reversed relations, H6 night black-collapse, OAM scanline overflow, and fallback-sign substitution, scoring a fallback sign up to `89/100`). A learned preference scorer can never override a missing subject, wrong relation, unreadable ramp, or PPU hardware limit.

## 2. What worked

1. **Following the 16-bit pixel artist's workflow as a deterministic agentic loop (`Scene Composer`):**
   - Separate the pipeline into explicit, renderable stages: **caption -> typed scene plan -> zone blockout -> far BG2 metatile fill -> near BG1 metatile fill -> subject metasprite placement -> detail scatter -> critique and revise**.
   - Every stage emits legal PPU data (validated tile indices, edge-constrained metatiles, lighting-specific CGRAM palettes, HDMA sky bands, and bounded OAM), so the picture is valid by construction at every step and the best valid revision is always ready to display.
2. **Pairwise directional relation scoring in the fast planner (`#73`):**
   - Adding a `2,680 B` integer pairwise source-target relation scorer (`tools/tokens4snes-train/src/planner/pair_rel.rs`) at strictly smaller total payload (`622,968 B` vs `623,808 B` control) lifted held-pair paraphrase exact plans from `36.6% / 35.9%` to `58.5% / 50.5%` across two seeds, cutting wrong targets by ~75% and reversals from `124 / 110` to `6 / 4` (`[measured, host study]`).
   - On the 65816 (`src/bench_planner.s`, `~16.5 KiB` ROM, Mode-7 safe, multiply-free `T3Gray`), the planner runs in at most `11` NTSC frames (`0.183 s <= 1.0 s`, `[measured, emulator T0 exact on Snes9x and Mesen-S]`), scoring `14/16` exact plans and `16/16` exact relations on held-out compositional paraphrases vs `0/16` for the keyword baseline.
3. **Hard legality checklist ahead of a tiny learned tie-breaker (`#75`):**
   - Put an exact integer checklist (`DEF_MISSING_SUBJ`, `DEF_FALLBACK_SIGN`, `DEF_PLAN_REL`, `DEF_CLIPPED`, `DEF_CONTRAST`, `DEF_SNES_LIMITS`, `DEF_OVERLAP`, `DEF_GROUND`) strictly in front of a `127 B` multiply-free `T3Gray` tie-break critic (`18 -> 15 ReLU -> 1`).
   - Score formula: `illegal = -32000 + exact_score` (`<= -31965`) vs `legal = exact_score * 64 + pref_score` (`>= 1472`). No illegal scene can ever outrank any legal scene. On `src/bench_critic.s` (`34` frames across `49` scenes, `< 1` frame/scene, `[measured, emulator T0 exact]`), `14/14` planted defects are caught and pinpointed, `4/4` repair families recover cleanly, and the learned tie-breaker beats rule-only on `12/12` vs `4/12` caption-disjoint held-out valid pairs.
4. **Compositional `.shp` shape programs with pixel-art outline cleanup (`#74`):**
   - For subjects outside the fixed sprite bank, emit a bounded bytecode program (`<= 128 B`, `<= 24` primitives: `PAL`, `PART`, `RECT`, `ELLIPSE`, `POLY3`, `LINE`, `DOT`, `ERASE_RECT`) over 8 H6-safe 4-step material ramps, validate it fail-closed with a bytecode automaton, rasterize to 32x32 using pure 65816 shift-add arithmetic (zero PPU/CPU multiplier writes), promote exposed 4-connected perimeter pixels to each ramp's dark outline step, and pack into `16` 4bpp SNES VRAM tiles (`512 B`).
   - Separating head-subject buckets (`1..127`) from modifier buckets (`128..255`), excluding cross-connector (`WITH`/`HAS`) bigrams, and training with two-stage frozen-head ternary QAT (`7,064 B` ROM weights, zero stored subject templates) solves role swaps (`CAT WITH FISH TAIL` vs `FISH WITH CAT TAIL`, `199/512 B` 4bpp tile diff), part counts (`CAT WITH TWO LEGS`), paraphrases (`FELINE WITH FINNED TAIL`), single-detail edits (`CAT -> CAT WITH CROWN`), and novel combinations (`9/9` semantic vs `1/9` retrieval, `<= 28` frames, `[measured, emulator T0 exact]`).
   - Always run a **semantic teacher-row verifier** alongside raster legality: planted legal-but-wrong teacher shapes (reversed body/tail or wrong leg count) pass the bytecode automaton yet poison training unless explicitly caught.
5. **Deterministic recipe saves (`#82`) and judge-against-authored baselines:**
   - Saving `32-128 B` recipes in two-copy CRC-16 journaled SRAM (`T4S Slot v1`) rebuilds pixel-exact 256x160 frames (`40,960/40,960` pixels matched against live Scene Composer on Snes9x and Mesen-S) and survives every torn-write power cut.

## 3. Budgets, work-count parity, and the wait show

| Mode / component | Target wall budget | Measured emulator T0 timing (Snes9x & Mesen-S) | Stop rule for dual-core parity |
| --- | --- | --- | --- |
| Fast mode total | `<= 10 s` (`~600` NTSC frames) | Planner `<= 11` f (`0.18 s`); Critic `< 1` f/scene; Shape writer + 4bpp raster `<= 28` f (`0.47 s`); Scene Composer `~0.8-5.0 s` | **Work-count caps** (fixed max placements, backtracks, critic passes, and primitive counts), never wall-clock frame timers |
| Quality mode total | `<= 5 min` (`~18,000` frames) | Beam search / palette search / iterative repair budgeted in fixed candidate counts | Fixed evaluation counter so slow and fast emulators reach identical final state hashes |
| Wait show / staged reveal | Runs during compose | VBlank NMI updates OAM + palette + `MOSAIC` (`$2106`) with zero writes to `$211B-$2120`, `$4202/$4203`, or shared scroll latches | Main thread yields on deterministic work slices; NMI owns its own DMA channel |

- **Critical lesson on parity:** Never stop a search loop when `NMI_COUNT >= deadline`, because minor emulator DMA/refresh timing differences or PAL/NTSC refresh rates will diverge on the final picture. Stop on an exact **work count** (evals/steps/candidates) and use the elapsed frames only as a display clock or party-game reveal timer (`Parlor Sketch`, `#168`).
- **Mode-7 and multiplier hygiene:** All custom `T3Gray` kernels (`bench_planner.s`, `bench_critic.s`, `bench_shape.s`, `save_slots.inc`) perform zero writes to `$211B-$2120` or `$4202/$4203`, allowing Mode-7 idle effects and NMI wait shows without multiplier corruption (D3/D17). Where legacy int8 code uses the PPU multiplier (`bench_picture.s --turntable`), switch out of Mode 7 before the first multiplier write.

## 4. Evaluations and evidence hygiene

1. **Held-out prompt set by category (`test/painter/held-out-prompts.txt`, 22 sealed showcase prompts in 8 categories):**
   - `action`, `relations`, `unusual`, `recent or unknown`, `light and mood`, `counting and attributes`, `text`, and `big scenes`. Never train on, tune on, or select models against this file; log its SHA-256 on any single end-of-milestone evaluation.
2. **Distinguish four holdout levels honestly (`#74`):**
   - *ROM-art holdout* (no pre-drawn subject sprite in ROM),
   - *Training-shape holdout* (exact `.shp` program unseen in training),
   - *Composition holdout* (seen parts/concepts recombined in unseen roles or counts),
   - *Vocabulary holdout* (unseen concept words outside training).
   Never describe a composition holdout as open-vocabulary generalization.
3. **Scene-level faithfulness and recent/unknown concept fallbacks:**
   - Every prompt is checked for planned subjects, counts, directional relations, clipping, contrast, and PPU hardware limits (`#75`).
   - Unknown or brand/recent prompts (e.g. an uncatalogued modern gadget or nonsense input like `ZORB QUUX`) must never crash, hang, emit illegal bytecode, or silently substitute a hardcoded fallback sign scored as `89/100`: either synthesize a legal `.shp` approximation or surface an explicit, honest editable fallback tagged as illegal/fallback in the critic.
4. **Qualify live controller entry separately from ROM-seeded parity (`#7`, `#39`):**
   - Packing a prompt into ROM tests inference and rendering, not playability. Separately replay cold-boot normal pad entry (measuring entry frames vs draw frames), cap erase/replace/save/reload, explicit unsupported-glyph refusal (never silent blanks), and localized real-kana entry with NFC boundary checks (`ガ` vs `カ + U+3099`, rejecting halfwidth `ｶﾞ`).
5. **Human study design and sample sizes (`[from console-graphics.md]`):**
   - Forced-choice 2AFC preference against grammar-only / retrieval controls requires `>= 169` independent judgments to detect a `60%` win rate at `alpha = 0.05`, `80%` power (exact binomial), `>= 290` after Bonferroni correction across `8` contrasts, and ~3x raw judgments when accounting for per-rater clustering.
   - Stranger recognizability (`Parlor Sketch` / `#74` ship bar: strangers name the subject before final reveal in `>= 60%` of rounds) remains a mandatory human gate before calling any picture stack finished.

## 5. Translating these lessons to the NES (`pueo-labs/Tokens4NES`)

The NES Ricoh 2A03 (6502, `1.79 MHz`, 8-bit registers, `2 KiB` internal WRAM + optional `8 KiB` PRG-RAM) and 2C02 PPU differ sharply from the SNES 5A22/S-PPU. Each SNES lesson translates directly under NES limits:

| Capability | SNES (Tokens4SNES) | NES (Tokens4NES) | What the lesson becomes on NES |
| --- | --- | --- | --- |
| Tile bit depth & palettes | Mode 1: two 4bpp BGs + one 2bpp BG, `16` colors/sub-palette (`256` CGRAM entries, 15-bit BGR555) | Single 2bpp BG + 2bpp OBJ, `4` colors/palette (3 opaque + universal backdrop), `4` BG + `4` OBJ palettes from fixed `54`-color 2C02 master palette | Use **3-step ramps + universal dark outline/sky backdrop** instead of 4-step ramps. Pre-verify every day/dusk/night palette against the 2C02 `0x0x/1x/2x/3x` luma rows so H6 dark collapse never merges `0x0F` black with `0x0x` shadows. |
| Attribute granularity | Per-8x8-tile palette index in tilemap | `16 x 16` pixel attribute blocks (4 quadrants packed per `32 x 32` byte in nametable `$23C0`) | **Align metatile kits to `16 x 16` (2x2 tiles) or `32 x 32` blocks** so edge rules and palette assignment never suffer attribute clash. The exact critic (`#75`) must add `DEF_NES_ATTR_CLASH` instead of only checking tile indices. |
| Sky gradients & parallax | HDMA CGRAM sky table + separate BG2/BG1 layers + color math | No HDMA, no second BG layer, no color math | Use flat or 2-band horizon skies (or at most 1 MMC3 scanline IRQ / sprite-0 split between sky+picture and bottom caption bar). Keep the picture on a single 2bpp nametable with foreground subjects as 8x8/8x16 sprites or baked into CHR-RAM. |
| Sprite limits | `128` OAM entries, `32` sprites / `34` 8x8 slivers per scanline | `64` OAM entries, **`8` sprites per scanline** (hardware overflow drops sprites silently) | Keep large stationary subjects (lighthouse, cabin, tree, boat hull) **baked into BG metatiles or CHR-RAM tiles**, reserving OAM strictly for small dynamic overlays, wait-show painter sprites, or high-contrast accents. Make `DEF_NES_SPR_LINE > 8` a hard legality gate in the NES critic. |
| CHR-ROM vs CHR-RAM | `64 KiB` VRAM DMA'd freely during VBlank/forced blank | Either bankswitched CHR-ROM (MMC1/MMC3) **or** `8 KiB` CHR-RAM (`256` BG + `256` OBJ 2bpp tiles = `16 B`/tile) | **CHR-RAM is ideal for `.shp` shape programs (`#74`):** a 32x32 2bpp subject is only `16` tiles = **`256 B`** (half the SNES 4bpp size!) and writes cleanly to `$0000-$1FFF` during forced blank or ~4 VBlanks (`64 B`/VBlank). With CHR-ROM, stick to metatile kits + metasprite part banks (`#73`/`#75`). |
| CPU & RAM for models | 65816 `3.58 MHz`, 16-bit index/accum, `128 KiB` WRAM, `4-6 MiB` ROM | 6502 `1.79 MHz`, 8-bit A/X/Y, `2 KiB` WRAM (+ optional `8 KiB` battery WRAM at `$6000-$7FFF`), MMC3 `512 KiB` PRG-ROM | Keep the **multiply-free `T3Gray` LUT architecture**: 8-bit 6502 zero-page + `256 B` page-aligned LUT tables (`lda lut_lo,x; clc; adc acc_lo`) avoid any software multiply! Shrink planner/shape writer to `D_EMB = 16-24`, `H_HID = 18-24`, fitting comfortably in `< 8 KiB` PRG bank and `< 1 KiB` RAM. |
| Wait show & timing | NMI painter sprite + `MOSAIC` reveal | NMI sprite-OAM DMA (`$4014`) + palette pulse + tile-by-tile nametable reveal (no hardware mosaic) | Drive the wait show from NMI OAM DMA only (`<= 64` OAM updates + `<= 16` nametable bytes/VBlank), stepping the reveal by work-count milestones (blockout -> horizon -> subjects -> polish) for deterministic dual-emulator parity. |
| Save slots (`#82`) | 8-32 KiB SRAM, two-copy `T4S Slot v1` | `8 KiB` battery PRG-RAM (`$6000-$7FFF`, e.g., MMC1/MMC3 `SNROM`/`TKROM`) | Reuse the exact same **`T4S Slot v1` 8 KiB (`2 x 4 KiB`) two-copy journal format** byte for byte! Same CRC-16 CCITT, same invalidate-first / commit-magic-last order, and the same PC `saves export/import` tooling works across both consoles. |

## 6. Cross-repo follow-up

Per `#72`, once the owner confirms cross-repository issue creation on `pueo-labs/Tokens4NES`, open a matching issue linking directly to this document so the NES text-to-graphics track starts from these measured SNES lessons rather than repeating cell-grid prediction or unguarded scalar critics.
