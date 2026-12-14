# Custom models for a stock Super Nintendo: design spec

> **Status.** Research report from December 2026, kept here so model work can start from a fresh clone. It was written against revision `75ec796`, before the rename to Tokens4SNES landed, and nothing in it has been built, reviewed by CI or checked by an independent reviewer. Prototypes it mentions were scratch code outside the repository and are not published. **Speed figures:** every custom-model speed or latency figure in this report is an estimate with no parity tier. Stock figures quote repository receipts on the FastROM host bus model or an emulator, never real hardware. Where this report disagrees with the [start-here page](README.md) or a later owner decision, the start-here page wins.

Design spec for the custom models. It builds on `language-models.md` (LM study), `console-graphics.md`, `decision-models.md`, `speech.md` and a local wave plan that is not published, and it does not repeat their full literature surveys. Where those reports already verified a citation, this spec reuses it. Every arXiv identifier added here was resolved through the arXiv API on Dec 11, 2026 and its title matched.

Tags follow `docs/research.md` and the LM study:

- **[measured]**: a repository receipt (host bus model or emulator, never a real console).
- **[derived]**: arithmetic on measured or sourced values.
- **[source]**: a primary paper, model card or license text, fetched today unless noted.
- **[estimate]**: a planning figure with stated assumptions. Every custom-model speed figure in this spec is an [estimate] with **no parity tier**, because no custom kernel exists yet. Stock figures are "T1/T2 parity, FastROM host bus model" unless labeled live.
- **[unverified]**: from memory or a secondary source, not confirmed today.

No number in this spec comes from real hardware.

---

## 0. Summary for the owner

1. **The console's scarce resource is clocks per token, not bytes.** The stock int8 path measures 7.21 / 13.99 / 27.75 s per token at positions 1 / 50 / 255 on the FastROM bus model, and about 1.25x that live. Attention is 48 to 74% of the token at positions 50 to 255, and 45% of a position-1 token sits outside the multiply loops [measured, derived]. A 2 to 4 MiB LoROM/HiROM board is ordinary and the stock model uses 0.27 MiB of it. So every design below buys quality with ROM (lookup memory, routed experts, retrieval banks, precomputed prefix states, concept libraries) and spends clocks only on a small ternary core.
2. **One planning rule covers every use case.** Active ternary weights per token = `L x 21.48M / k`, with `L` the target live seconds per token and `k` = 41 to 104 live master clocks per active ternary weight, all-in (derived from the LM study's Harbor-T and Lantern-R estimates). At 1 s per token that is 0.21M to 0.52M active ternary weights. The same second buys only about 25k int8 weights on the stock path (k about 843, derived from measured). Section 1 gives the per-use-case table.
3. **Default core for text ("Harbor-2"):** ternary d96 to d128, 4 layers, mostly vector-state recurrent mixing (minGRU class) plus one short-window attention layer or one small gated-delta layer, ReLU^2 FFN, a hashed n-gram memory of up to 1.5 MiB in ROM, game-state-routed FFN experts in ROM, a 256 to 384 piece domain vocabulary with a low-bit head, grammar-constrained and indexed output heads, and ROM snapshots of precomputed prefix states per scene. Estimated 0.6 to 1.6 live tok/s at any position [estimate, no parity].
4. **Picture planning should not be autoregressive in fast mode.** A hashed bag-of-words encoder into a ROM embedding table, a ternary MLP and factorized slot heads with legality masks emit the whole scene plan in one pass. That costs well under 1 s and keeps every subject (the keyword planner drops secondary subjects). Autoregressive tokens are spent only in quality mode, mainly on shape programs for novel subjects, under a grammar DFA in ROM, with retrieve-and-edit from the concept library.
5. **Constrained decoding is the biggest single compute lever for structured outputs.** When only legal next tokens are scored, the output head shrinks from `V x d` (49k weights at V=512, d=96) to `|legal| x d` (about 3k at 32 legal tokens). That saves an estimated 13 to 33% of a Harbor-class token, and every output is valid by construction.
6. **Decisions and speech mostly do not need neural models on the cartridge.** Enumerable decisions compile to ROM tables on the host. Speech front ends are a lexicon plus integer trees. The repository's evidence is that learned decision models have not yet beaten authored rules (Station 13/80 vs 80/80). They ship only when they beat those rules on a sealed test and in a powered playtest.
7. **Data:** use project-generated synthetic data first (composer scenes, grammars, self-play). Then use permissively licensed sources verified today: Open English WordNet (CC BY 4.0), Visual Genome (CC BY 4.0), COCO caption annotations (CC BY 4.0, secondary source only; never the images), Quick Draw (CC BY 4.0; strokes approved as a drawing prior, plus concept frequency), Wikidata (CC0), CMUdict (BSD-style), LJ Speech (public domain) and LibriSpeech (CC BY 4.0). Teachers are Apache-2.0 open-weight models, Olmo 3 and Qwen3.5 small. **Avoid** Llama (derived models must carry the Llama name), Gemma (training on outputs makes a Model Derivative), paid APIs, and JSUT, Flickr30k or any image pixels for cartridge content. TinyStories is CDLA-Sharing-1.0 but was generated by GPT-3.5 and GPT-4, so it is acceptable as a baseline corpus but flagged.
8. **Training is small enough for a laptop, and the GPU buys the search.** A 0.35M-active model over 100M tokens is about 2.7e14 FLOPs: roughly 10 to 76 hours on the Ryzen 7840U CPU, and an estimated 5 to 20 minutes wall on an RTX 4090. The 4090's real value is the architecture search (hundreds of proxy runs) and teacher data synthesis, which are infeasible on the laptop.
9. **First, before any model:** (a) H1 cost model and H2 ternary kernel receipts, the go/no-go for everything; (b) a decision record amending D8 (two crates only) if Burn/CubeCL or a Rust teacher runtime is to enter; (c) sealed eval sets, including the owner's 22-prompt picture set, now `test/painter/held-out-prompts.txt`, never trained on.
   *Update (Dec 2026): the owner approved Burn and CubeCL as optional cargo features for GPU training, so item (b) no longer blocks issue #71 for the GPU backend. See [the start-here page](README.md) and `docs/decisions.md` D21.*
10. **First shippable custom model:** the fast picture planner. It has small compute, a visible win over a weak baseline (the keyword planner), it needs no LM-token speed breakthrough, and its data is mostly synthetic and project-owned.

---

## 1. Hard budgets per use case

### 1.1 Shared constants

| Quantity | Value | Tag |
| --- | --- | --- |
| Master clock | 21,477,273 Hz | [source] |
| NTSC field | 1,364 x 262 = 357,368 clocks, about 60.1 per s | [derived] |
| Live factor, receiver game (live / bus model) | 1.249 layers, 1.245 classifier; includes 1.030 refresh | [measured, derived] |
| Stock token, bus model, pos 1 / 50 / 255 | 7.21 / 13.99 / 27.75 s | [measured] T1/T2 parity |
| Stock token, live, pos 8 / pos 255 | about 10.2 s (0.098 tok/s) / 34.5 s (0.029 tok/s) | [derived from measured] |
| Stock all-in cost, position 1 | 154,856,598 / 260,608 = 594.2 bus clocks per dense MAC including attention, or 597.1 per projection weight over 259,328 weights | [derived from FastROM T1/T2 source anchor](../math.md#work-through-the-last-decision) |
| Int8 useful MAC loop | 313 to 331 FastROM clocks per MAC | [measured] |
| Ternary group-of-3 LUT loop | 19.3 FastROM clocks per weight by the cycle table; planning range 19 to 48 | [estimate] |
| Table build | about 1,200 FastROM clocks per input element; tables live in the 8 KiB low WRAM mirror, which caps the matrix input width at about 256 to 384 | [estimate] |
| Ternary all-in live clocks per active weight (`k`) | 39 to 104, from the LM study's Harbor-T and Lantern-R estimates (opt to pes) | [derived from estimate] |
| Wait-show NMI cost, worst case | 27,000 clocks per field, 7.6% | [estimate], console-graphics.md |
| WRAM | 128 KiB; about 16 KiB reserved for stack, direct page, display shadow (estimate, to be replaced by a measured map) | [source], [estimate] |
| SRAM | 8 to 32 KiB typical commercial; plan for 8 KiB minimum, 32 KiB maximum | [source] |
| ROM | 512 KiB to 4 MiB plain LoROM/HiROM is ordinary for the period | [source] docs/math.md |

**Planning rule [derived].** Active ternary weights evaluable in `L` live seconds = `L x 21,477,273 / k`:

| Live time | Ternary, k = 104 (pes) | Ternary, k = 41 (opt) | Int8 historical planning assumption, k = 843 (estimate, no parity tier) |
| --- | ---: | ---: | ---: |
| 1 field (16.6 ms), 25% share | 860 | 2,200 | 106 |
| 0.5 s | 103k | 262k | 12.7k |
| 1 s | 206k | 524k | 25.5k |
| 10 s | 2.06M | 5.24M | 255k |
| 300 s | 62M | 157M | 7.6M |

Two warnings. First, `k` for ternary is an estimate built on an unmeasured kernel. The repository's history says cycle-table estimates landed 2.3 to 2.5x optimistic (Design B: 134 estimated, 313 to 331 measured), and the pessimistic column already includes a 2.4x inflation. Second, attention keys cost more than weights: a static-scale int8 head is estimated at 400 to 3,000 fixed plus 120 to 300 clocks per lane product per key, which is unmeasured (LM study Q2). Earlier picture and decision documents used `docs/math.md` section 4's 179.2 clocks per MAC. That figure is 3 to 5x optimistic against the measured whole token. This spec uses the measured figures, which is why some budgets below are smaller than in `console-graphics.md`.

### 1.2 Budget table

ROM figures are for the model and its lookup data only, not art or code. "Tokens per task" counts autoregressive (AR) decode steps; prefill tokens are listed separately where they matter.

| Use case | Latency target (owner or proposed) | Active weights per step | Steps per task | ROM for model + memory | WRAM | SRAM |
| --- | --- | --- | --- | --- | --- | --- |
| **Language chat** (Harbor-2) | first visible token <= 2 s after the player confirms; >= 1 tok/s sustained (about 2.1 bytes/token, so about 2 chars/s) [proposed] | <= 0.35M ternary per token (stretch 0.5M) | reply 16 to 40 AR tokens; player prefill 8 to 24 tokens; persona and scene prefix 0 (ROM snapshot) | core 0.1 to 0.2 MiB; n-gram memory 0.4 to 1.5 MiB; routed experts 0.1 to 0.3 MiB; prefix states 0.06 to 1.5 MiB; line bank 0.05 to 0.3 MiB; total <= 3.5 MiB | <= 26 KiB state (24 KiB window KV, or about 1 KiB recurrent) + 8 KiB LUT in the low mirror + <= 4 KiB activations | recurrent state 0.75 to 1 KiB per save slot (resume with no replay); token-ID log 0.1 to 0.5 KiB |
| **Picture planner, fast** (about 10 s owner budget) | full plan visible <= 1 s; the rest of the 10 s for compose, critic and revise | single pass, 0.3M to 1M ternary weights in total per caption; 0 AR tokens | 1 encoder pass + 1 slot-head pass + 30 to 200 critic evaluations | encoder table 0.5 to 2 MiB (16k to 32k hashed rows x 32 to 64 B); MLP + heads <= 64 KiB; word-to-concept table 32 to 128 KiB | <= 32 KiB in total with scene state, beam and shadows (console-graphics 4.7) | saved pictures about 64 B each |
| **Picture planner, quality** (about 5 min) | progressive: the fast result at 10 s, improving after that | as fast mode, plus Harbor-2 tokens for novel subjects | <= 150 AR tokens of shape program per novel subject, 1 to 2 subjects; <= 40 constrained tokens for plan edits | shared with the fast planner and Harbor-2 | as fast mode + 26 KiB LM state (the LM and the painter must time-share; console-graphics 4.7) | as above |
| **Shape-program writer** | <= 150 s per novel subject in quality mode; not used in fast mode | <= 0.3M ternary per token; head <= 32 legal tokens | 60 to 150 tokens (12 to 30 primitives x about 5 tokens) | concept library programs 0.2 to 1 MiB (3k to 10k programs x 60 to 100 B); writer expert 0.05 MiB; grammar DFA <= 8 KiB | 26 KiB LM state + rasterizer scratch <= 4 KiB | n/a |
| **Decisions, real-time** (action games) | <= 25% of one field | <= 2k ternary or <= 100 int8 weights; a table lookup preferred | 1 per frame | tables up to 32 KiB per LoROM bank (15 input bits) | < 256 B | player model 8 to 64 B |
| **Decisions, turn-based** (Station, Vanishing Act) | <= 0.5 s | <= 0.1M ternary or about 12k int8 | 1 per turn | 3 to 32 KiB (linear bag-of-tokens 3 KiB; compiled tables) | < 1 KiB | as above |
| **Speech front end** (text to phonemes and prosody) | concurrent with LM inference; <= 2% of 65816 time at 12 phones/s; <= 2 ms per phone | per word: hash lookup or a letter-to-sound tree; per phone: a prosody tree (no MACs) | 1 per word, 1 per phone | lexicon 16 to 40 KiB; trees <= 4 KiB; ARAM 2 to 6 KB for units | < 512 B event queue | n/a |
| **Idea Machine** (#69) | one pitch <= 60 s; cycle mode 10 pitches <= 10 min [proposed] | closed fields: one reranker pass (<= 50k ternary); free fields: Harbor-2 tokens | 3 to 6 title tokens + 20 to 40 premise tokens; 0 AR tokens for the 6 closed fields | pitch expert 0.05 MiB + field vocabularies 16 KiB + premise frame bank 0.1 MiB | 26 KiB LM state + 2 KiB pitch state | favourites as seeds and token IDs, about 64 B each |

### 1.3 What the budgets imply

- **Chat replies will take seconds, not milliseconds.** At the optimistic 1.6 tok/s, a 30-token reply is about 19 s. At the pessimistic 0.6 tok/s it is about 50 s. That is 10 to 30x better than stock (0.098 tok/s at position 8), and it still needs the wait show and streaming display. The way to make chat feel fast is to spend fewer AR tokens: retrieve an authored frame and fill one or two slots (H8 in the LM study), and use ROM prefix states so the persona costs nothing at run time.
- **Prefill is the hidden cost.** A 24-token state card plus a 16-token player line costs about 40 token-steps before the first reply token (prefill skips only the head). That is about 25 s at 0.6 tok/s. Precomputing every fixed prefix on the host and storing its state in ROM removes most of it. A recurrent state is about 1 KiB per scene; a 64-position window KV is 24 KiB per scene, so 64 scenes cost 64 KiB or 1.5 MiB. This is the clearest case of trading ROM for compute.
- **Speech arithmetic correction.** `speech.md` section 6 puts a 704-MAC per-phone MLP at "about 0.7 percent" of CPU at 12 phones/s. By its own rate (1.2e5 MAC/s), 12 x 704 / 1.2e5 = 7.0%. At the measured int8 loop with overhead (about 400 clocks per MAC) it is about 16%; in ternary, 704 x 41 to 104 clocks = 29k to 73k per phone, or 1.6 to 4.1%. A 64-leaf integer tree costs about 300 clocks per phone, about 0.02%. Use trees on the cartridge; an MLP only if H4 there shows a perceptual win.
- **The fast picture mode is compose-bound, not model-bound,** once the planner is non-autoregressive. The kit composer prototype estimates 0.8 to 7.3 s to compose [estimate, cycle model], so composition speed is a co-equal engineering target.

---

## 2. Architectures that trade cheap ROM for scarce compute

For each family: the idea, primary sources (2023 to 2024 sources are cited in the LM study bibliography and listed in short form here; 2025 to 2026 sources are new), the 65816 fit verdict and rough per-token cost. Costs are live master clocks [estimate, no parity] unless marked otherwise. A Harbor-class token is about 14.7M (opt) to 37M (pes) live clocks.

### 2.1 Ternary and low-bit weights with QAT

**Sources.** BitNet b1.58 (Ma et al. 2024, arXiv 2402.17764); BitNet b1.58 Reloaded, 100K to 48M parameters (Nielsen and Schneider-Kamp 2024, arXiv 2407.09527); ParetoQ (Liu et al. 2025, arXiv 2502.02631); T-MAC (Wei et al. 2024, arXiv 2407.00088). New since late 2025:
- Continual Quantization-Aware Pre-Training (2025, arXiv 2502.11895) reports that a 16-bit start followed by a switch to 1.58-bit QAT ends better than 1.58-bit QAT from step 0.
- BitNet Distillation (Microsoft, Oct 2025, arXiv 2510.13998) distills full-precision models into 1.58-bit task models, using SubLN normalization, MiniLM-style attention-relation distillation and a continued-pretraining warm-up.
- TernaryLM (Feb 2026, arXiv 2602.07374) trains a small ternary decoder from scratch on TinyStories with adaptive layer-wise scaling.
- Capability-Stratified Degradation in Ternary Language Models (Aug 2026, arXiv 2608.28809) reports that ternary conversion of a 0.8B model by QAT is not a drop-in general replacement, but works as a compact substrate for application-specific models. This supports narrow domain models, which is what this project builds.

**Fit: strong, the primary format.** The group-of-3 lookup kernel (`ldx codes,y` / `adc table,x`) is exact, multiplier-free and Mode 7 safe. Estimated cost is 19.3 clocks per weight (planning 19 to 48), against 313 to 331 measured for int8. The training recipe is: fp warm-up, then ternary QAT with absmean scales and STE, per-tensor power-of-two scales folded into RMSNorm, and 8-bit static activation scales. Keep embeddings, norms and the head at higher precision until H6 says otherwise. Expect to need about 2x width against float (Reloaded), which costs ROM bytes, not much time.

**Other formats on this CPU [estimate].** 2-bit (four levels) uses group-of-3 with a 64-entry table, at the same 19.3 clocks per weight and a larger table; use it for sensitive matrices (head, down projection). Int4 is poor here: a 16-entry table per single input costs about 58 clocks per weight, and pair tables (256 entries) blow the 8 KiB mirror at width 32. Binary group-of-7 is about 8.3 clocks per weight, but quality loss is consistently larger (ParetoQ).

### 2.2 Recurrent and linear-time cores (no KV cache)

**Sources.** minGRU/minLSTM (Feng et al. 2024, arXiv 2410.01201); RWKV-7 (Peng et al. 2025, arXiv 2503.14456); Mamba-2 (2405.21060); gated linear attention (2312.06635); Zoology recall limits (2312.04927); Based (2402.18668); MatMul-free LM (2406.02528). New:
- Gated DeltaNet (Yang et al., arXiv 2412.06464).
- Mamba-3 (Mar 2026, arXiv 2603.15569) adds complex-valued state and a MIMO variant. Per its abstract as summarized in search results, it beats Transformers, Mamba-2 and Gated DeltaNet at 1.5B [unverified detail].
- Gated DeltaNet-2 (May 2026, arXiv 2605.22791) decouples erase and write in the delta rule.
- On Subquadratic Architectures (Jun 2026, arXiv 2606.12364) compares xLSTM, Mamba-2 and Gated DeltaNet, with xLSTM leading in most of its settings [unverified detail].

I found no RWKV-8 paper.

**The platform-specific point.** These families split into two cost classes on the 65816.

| Mixer | Per-token, per-layer work beyond projections | Estimated live clocks per layer, d = 96 | State bytes per layer | Verdict |
| --- | --- | ---: | ---: | --- |
| Vector-state (minGRU, sLSTM-like, RWKV-4-style diagonal decay) | per channel: 1 sigmoid lookup + 2 products | 29k to 86k (96 x 300 to 900) | 192 B (d x 16-bit) | **fits; default** |
| Matrix-state (Gated DeltaNet, mLSTM, Mamba-2/3 with N = 16, RWKV-7) | per head about 3 x dk x dv activation-by-state products, which are real multiplies, not ternary lookups | 3 heads of 32 x 32: about 9.2k products x about 320 = 2.9M | 6 KiB | **one small layer at most**, for recall |
| Windowed attention, 2 query heads x 48, 1 KV head, 64 keys + 4 sinks | per key: score + value mix | 1.5M to 4.1M (unmeasured head constants) | 24 KiB for 4 layers of window KV, or 6 KiB for one layer | one layer at most |
| Full stock attention (block-float) | 36k to 74k clocks per (head, key) | grows with position; 74% of the token at pos 255 | 340 B per position | no |

Matrix-state recurrences remove the KV cache, but they do not remove the expensive operation. They turn per-key multiplies into per-state-cell multiplies, and those cannot use the weight-lookup kernel because both operands are activations. The PPU's signed 16x8 multiplier does fit a 16-bit state cell times an 8-bit key, so 313 clocks per product is a fair planning figure. Mamba-3's complex state and MIMO roughly double or quadruple that cost; reject it except as a host research arm.

**Recommendation.** Three vector-state layers plus one recall layer. H4 in the LM study decides whether the recall layer is a 64-key window with sinks or a single gated-delta layer with dk = dv = 16 to 32 (about 0.7M to 2.9M clocks). minGRU gates depend only on the input, which also makes batched draft verification possible (2.6). Vector state also enables SRAM resume: 4 layers x 96 x 2 B = 768 B, which fits even an 8 KiB board.

### 2.3 Lookup memory in ROM: hashed n-gram embeddings and product keys

**Sources.** Hash embeddings (1709.03933); Over-Tokenized Transformer (2501.16975); Product-key memory (Lample et al. 2019, 1907.05242); Memory Layers at Scale (2412.09764). New:
- Engram (DeepSeek, Jan 2026, arXiv 2601.07372): hashed n-gram "conditional memory" as a second sparsity axis beside MoE, beating iso-parameter, iso-FLOP MoE at 27B, with a U-shaped compute-versus-memory allocation law.
- Tensorizing Engram, TN-gram (Jun 2026, arXiv 2606.08347): shares latent factors across n-gram orders.
- Lngram (May 2026, arXiv 2605.24869): n-gram lookup over discretized hidden-state codes instead of token IDs.

**Fit: the most console-native idea in the literature, and the least validated at our scale.**
- *Hashed n-gram input memory (Engram-style).* Per token: hash the last 2 and 3 token IDs (about 150 clocks), read one or two rows of d int8 from ROM and add them to the residual. Add a scalar gate if useful, at d MACs. About 5k to 10k clocks in all, 0.03 to 0.07% of a token. 16,384 rows x 96 B = 1.5 MiB. Nothing else on the list buys capacity this cheaply. The risk: all positive results are above 100M parameters, and with 30M to 100M training tokens the Zipf tail rows are undertrained. Use per-frequency-bucket loss (LM study H7). TN-gram's shared factors are a way to reduce undertraining.
- *Product-key memory.* With 128 x 128 subkeys (16,384 values x 96 B = 1.5 MiB): a query projection of 96 to 64 (6k ternary weights, 0.25M to 0.64M clocks), subkey scoring of 8k ternary weights (0.34M to 0.85M), a partial sort (about 50k) and 8 value rows. Use equal-weight top-k so the value mix is adds only (about 40k); a softmax-weighted mix adds about 0.25M. In total about 0.7M to 1.8M clocks, 5 to 12% of a token. It fits as one layer and is content-addressed (it reads the hidden state, not just the surface n-gram), but it costs about 100x Engram per token. Rank it second, behind Engram.
- *Lngram* needs a per-token codebook quantization of the hidden state (a nearest-code search). That is a matrix-vector over the codebook, comparable to PKM scoring. It is interesting but later.

### 2.4 Mixture of experts with one active expert, routed by the game

**Sources.** Switch Transformers (2101.03961); Hash Layers (Roller et al. 2021, 2106.04426), which route by a fixed hash of the token with no learned router; fine-grained MoE scaling (2402.07871).

**Fit: strong, in a deterministic form.** ROM makes experts free, and one active expert costs the same as a dense FFN. Learned routers at our data scale are fragile. Two console-native routers remove that risk:
1. **Game-state routing.** The scene, speaker or task (chat, shape DSL, pitch fields) selects the FFN expert or adapter. Router cost is zero. It is closer to multi-task adapters than MoE, and it is how one Harbor-2 backbone can serve chat, shape programs and pitches. ROM: about 49k ternary weights per d96 FFN expert, about 16 KiB as group-3 codes, so 16 experts is about 256 KiB.
2. **Hash routing** (Hash Layers) by the current token ID, for capacity inside one task. Cost: one table lookup.

A learned top-1 router (d x E, 768 weights at E = 8) is cheap too, but it needs load balancing. Test it only after the deterministic versions.

### 2.5 Retrieval from ROM tables

**Sources.** kNN-LM (1911.00172); RETRO (2112.04426); REST, retrieval-based speculative decoding (He et al. 2023, arXiv 2311.08252); DPR and ColBERT for reranking.

**Fit: strong in its simplest forms.**
- **Retrieve and rerank authored lines.** This is the only path the repository's evidence supports for fact-bearing text (paired facts 0/8 for stock generation). Retrieve candidates by a hashed keyword index (no MACs), then score up to 256 lines with a d96 ternary scorer, about 0.25M clocks including the table build [estimate, LM study]. The LM fills at most 1 or 2 slots inside the chosen frame.
- **Retrieve and edit** for shape programs. Find the nearest concept-library program by its WordNet or Wikidata class and use it as the decoding prefix. The writer then edits (recolours, re-poses, adds a part) instead of writing 150 tokens from nothing.
- **Suffix-table drafting** (REST) for speculative decoding (2.6). A sorted n-gram continuation table in ROM gives draft tokens for the price of a binary search, about 2k to 5k clocks.

kNN-LM interpolation over a large datastore needs a nearest-neighbour search per token. Reject it, except through PKM.

### 2.6 Multi-token prediction and speculative decoding

**Sources.** Speculative decoding (Leviathan et al. 2022, 2211.17192); Medusa (2401.10774); Better and Faster LLMs via Multi-token Prediction (Gloeckle et al. 2024, arXiv 2404.19737). As I recall that paper, its gains grow with model size and are absent or negative for its smallest models; recheck before relying on it [unverified detail]. LayerSkip self-speculation (2404.16710). New:
- FastMTP (Sep 2025, arXiv 2509.18362).
- Parallel Token Prediction (Dec 2025, arXiv 2512.21323).
- Multi-Token Prediction via Self-Distillation (Feb 2026, arXiv 2602.06019).
- Looped Models are Fast Multi-Token Predictors (Nov 2026, arXiv 2611.33896). It argues that dense drafting costs about as much as verification unless the draft pass is cheap.

**Fit: modest, and only with care.** The 65816 has no parallel hardware, so the GPU argument (verification is free because it is batched) does not apply. What does transfer:
- In the lookup kernel, verifying k drafted tokens reads each code byte once and does k table additions: 24 + 34k clocks per group instead of 58k. At k = 4 that is 160 against 232 clocks, 31% less in the matrix loop.
- But each drafted position needs its own table build (k x 1,200 clocks per input element), and k tables must fit the 8 KiB low mirror at once. That cuts the maximum input width by k: at k = 2, about 128 to 192. This is a hard constraint, and the LM study did not account for it.
- Attention or matrix-state work per drafted position is not amortized. minGRU projections batch, because the gates depend only on the input.
- Net: perhaps 1.1 to 1.4x at high acceptance, for drafts that cost almost nothing (REST suffix table or an MTP head). Self-drafting with a separate small model is a loss.

**Verdict:** an optimization for after the base model ships, and only after H2 measures the kernel. MTP as an auxiliary training loss is a cheap experiment on the host. Keep it only if it improves sealed-set quality at our scale, which the 2024 paper's small-model results make doubtful.

### 2.7 Early exit and adaptive depth

**Sources.** CALM (Schuster et al. 2022, 2207.07061); LayerSkip (2404.16710).

**Fit: better than on a GPU,** because every skipped layer is saved in full on a serial CPU. One Harbor-2 layer is about 77k active weights, or 3M to 8M clocks. The exit test is the issue: a full head per layer defeats the purpose. Exit only where the next token is constrained (a legal set of 1 to 4 tokens, as in grammar decoding or slot filling), or use a tiny confidence probe (d x 4 weights). Expected saving is 10 to 30% of layers on structured outputs [estimate]. Train with LayerSkip-style layer dropout and early-exit loss.

### 2.8 Grammar-constrained decoding

**Sources.** Grammar-Constrained Decoding without finetuning (Geng et al. 2023, arXiv 2305.13971); Efficient Guided Generation (Willard and Louf 2023, arXiv 2307.09702); SynCode (2403.01632); XGrammar (2411.15100). Grammar-Aligned Decoding (2405.21047) shows that masking distorts the model's distribution: outputs are grammatical but can be unlikely. New:
- Attention Meets Reachability (Mar 2026, arXiv 2603.05540): two grammars for the same language can differ in decoding cost.
- Decode-Time Grammars (Jul 2026, arXiv 2607.18357): instantiates grammar fragments from the runtime environment, which eliminates references that are syntactically valid but name things that do not exist.

**Fit: excellent; the default for every structured output.**
- **Mechanism on the cartridge.** The grammar compiles on the host to a DFA (or a bounded pushdown automaton) over the output vocabulary. In ROM, each state stores its legal token IDs and next states. Per step: look up the state (about 50 clocks), then compute head rows only for the legal tokens. That is the indexed head the Station Action Desk already ships (6 rows, 384 MACs instead of 32,768).
- **Savings.** At d = 96, a 32-token legal set costs 3k head weights instead of 49k at V = 512: 1.9M to 4.8M clocks saved per token, 13 to 33% of a Harbor token. Positions with one legal token (closing brackets, fixed keywords) skip the whole forward pass. They still advance the recurrent state, and that can be precomputed too.
- **Environment-instantiated fragments** (Decode-Time Grammars) map directly to this game. Legal object IDs, CGRAM palette slots, OAM budget and placement regions are runtime facts, and the 65816 can mask by them. This is the legality-predicate discipline the console-graphics design already has.
- **Distortion fix.** Train with the same mask applied (constrained training, so the model's distribution matches the grammar). Design grammars so that the order of decisions matches what is easy to predict. Following Attention Meets Reachability, pick the grammar form with the cheapest reachability.

### 2.9 Non-autoregressive slot heads for plans

**Sources.** MaskGIT (Chang et al. 2022, arXiv 2202.04200); LayoutGPT (2305.15393) and LLM-grounded Diffusion (2305.13655) as large-model layout planners to imitate; Davidsonian Scene Graph (2310.18235) for checklists.

**Fit: the right shape for fast mode.** A scene plan is a fixed-arity record: setting, light, time, and up to 6 entities, each with concept, count, attribute, colour variant, region, size, and a relation to another slot. Factorized heads emit it in one pass. Cost: an encoder (hashed bag into a ROM embedding sum, about 85 features x 64 adds, about 50k clocks) plus a ternary MLP 64-256-256 (82k weights) plus heads. The heads are about 300 to 600 logits x 256 at full size, and much less with hierarchical concept heads (category 64, then item 64 within the category). In total about 0.2M to 0.3M ternary weights, 8M to 31M clocks, 0.4 to 1.5 s live [estimate]. A MaskGIT-style second pass (re-predict the low-confidence slots conditioned on the confident ones) costs another 0.4 to 1.5 s and fixes the "planner drops secondary subjects" failure seen in the kit range run.

### 2.10 Test-time compute: search plus verifier

**Sources.** Self-Refine (2303.17651); Large Language Monkeys (Brown et al. 2024, arXiv 2407.21787): coverage grows log-linearly with samples under exact verifiers; Scaling LLM Test-Time Compute Optimally (Snell et al. 2024, arXiv 2408.03314). New:
- Less is More: Recursive Reasoning with Tiny Networks, TRM (Oct 2025, arXiv 2510.04871), a 2-layer network that refines its answer recursively.
- Tiny Recursive Models on ARC-AGI-1 (Dec 2025, arXiv 2512.11847): much of TRM's reported score comes from test-time augmentation and majority voting.

**Fit: this is the project's agent loop,** and the literature supports its shape. Three points for the 65816:
1. **Exact verifiers before learned ones.** The checklist critic (every subject present, relations satisfied, legality, contrast) is exact and cheap. Learned critics plateau and get exploited (Large Language Monkeys; the kit range run's cat fallback scored 85). Weight caption fit first.
2. **Spend compute where the verifier is informative.** Best-of-K gains like the expected maximum (0.56, 1.03, 1.43 SD at K = 2, 4, 8 in the console-graphics prototype). Past K of about 8, revise the worst issue instead of sampling more.
3. **Recursion as a refiner.** A TRM-style tiny network applied repeatedly to the scene state, or to a shape program, is attractive: constant ROM, and quality that grows with iterations, which suits an anytime loop. The ARC re-analysis is a warning that voting over augmentations explains much of the gain. Cheap voting (several seeds of the slot heads, majority per slot) is the first thing to try.

### 2.11 Automated architecture search against the console cycle model

**Sources.** FBNet (1812.03443) additive latency tables; HAT (2005.14187); MCUNet (2007.10319); ASHA successive halving (Li et al. 2018, arXiv 1810.05934); LLM-NAS (Oct 2025, arXiv 2510.01472) on exploration bias in LLM-proposed architectures; MCUBERT (2410.17957), MCU-aware NAS for BERT embeddings.

**Fit: near ideal.** The 5A22 has no cache, no branch prediction and no out-of-order execution. The isolated-row receipts already predict full projections within -2.2% to +5.0% (n = 2). `model fit` should be a FBNet-style additive latency table built from H1 receipts, plus a WRAM/mirror/ROM checker, and the search should run only over configurations that pass the budget in Section 1. Details are in Section 4.4.

### 2.12 Summary ranking

| Technique | Cost per token on the 65816 | ROM | Evidence at our scale | Priority |
| --- | --- | --- | --- | --- |
| Ternary QAT + LUT kernel | 19 to 48 clk/weight vs 313 to 331 int8 | 1/3 byte per weight | moderate (Reloaded, TernaryLM) | 1 (gate: H2) |
| Grammar-constrained, indexed head | negative (saves 13 to 33%) | DFA <= 8 KiB | strong for validity | 1 |
| Non-AR slot planner | 0.4 to 1.5 s per caption | <= 1 MiB | indirect | 1 (picture) |
| ROM prefix-state snapshots | negative (removes prefill) | 1 to 24 KiB per scene | exact by construction | 1 |
| Vector-state recurrence + 1 recall layer | 29k to 86k clk per recurrent layer | 0 | moderate (minGRU, Zoology) | 2 (gate: H4) |
| Retrieve-rerank / retrieve-edit | 0.25M clk per rerank | 0.05 to 1 MiB | strong in repository evidence | 2 |
| Game-state-routed experts | 0 router | 16 KiB per expert | adapter literature | 2 |
| Hashed n-gram memory (Engram) | 5k to 10k clk | 0.4 to 1.5 MiB | none below 100M params | 3 (H7) |
| Test-time search + exact verifier | budgeted by mode | small | strong | 2 (agent loop) |
| Early exit on constrained steps | saves 10 to 30% on structured output | 0 | moderate | 4 |
| Product-key memory | 0.7M to 1.8M clk | 1.5 MiB | none at our scale | 4 |
| Speculative / MTP | 1.1 to 1.4x at best; mirror-width cost | suffix table 0.1 to 0.5 MiB | weak for tiny models | 5 |
| Matrix-state SSM (Mamba-3, DeltaNet, mLSTM) | 0.7M to 2.9M clk per layer | 0 | strong at 1B+ | recall layer only |
| Int4 | about 58 clk/weight | 1/2 byte | n/a | no |

---

## 3. Data sources per model, with licenses

Verified today means the license page or model card was fetched on Dec 11, 2026. "Secondary" means only dataset cards or papers were found. Every source used for any shipped model goes in the #49 rights manifest with source URL, revision or snapshot date, SHA-256, license, obligations and attribution text.

### 3.1 Source table

| Source | Use | License | Status | Notes and risks |
| --- | --- | --- | --- | --- |
| Project composer and kit synthetic scenes (the kit composer, art DSL) | caption/scene-plan pairs, shape programs, critic labels | project-owned, Apache-2.0 repository | owned | Main picture data. Captions come from grammars with paraphrase; keep compositional strata and family splits. |
| Project grammars, authored dialogue families, pitch fields | chat domain text, paired facts, pitch frames | project-owned | owned | Authoring cost is the real budget (LM study H8). |
| Self-play and exact MDP solves of project games | decision tables, policy distillation | project-owned | owned | The Vanishing Act is already modeled exactly (decision-models.md). |
| Open English WordNet 2026 Edition, https://github.com/globalwordnet/english-wordnet | concept hierarchy, synonyms, hypernym fallback ("generic small quadruped") | CC BY 4.0 | verified | Attribution in credits and manifest. The repository page lists the 2026 edition as released Dec 11, 2026. Princeton WordNet 3.0 (WordNet License, BSD-like) is an alternative [unverified today]. |
| Wikidata, https://www.wikidata.org/wiki/Wikidata:Licensing | recent concepts and products, class membership, dates for recency | CC0 for structured data | verified | Best source for recency and data-cutoff stamping: every item has a modification time. Labels only; no images. |
| COCO caption annotations, https://cocodataset.org | caption phrasing statistics, noun and relation frequencies, held-out caption style | annotations CC BY 4.0; images under Flickr terms, not owned by COCO | secondary (dataset cards and papers; the official terms page did not render) | Use annotation text only; never download or train on pixels. Do not copy caption strings into ROM. |
| Visual Genome, https://homes.cs.washington.edu/~ranjay/visualgenome/ | relation and attribute statistics ("fox behind fence") | CC BY 4.0 | verified | Text annotations only; the images come from YFCC/Flickr with their own terms. |
| Quick Draw, https://github.com/googlecreativelab/quickdraw-dataset | concept frequency (which nouns people draw) and stroke data as a drawing prior for the shape-program writer | CC BY 4.0 | verified | Decided (Dec 2026): Quick Draw strokes approved as a drawing prior (CC BY, attribution, #49 manifest). |
| TinyStories, https://huggingface.co/datasets/roneneldan/TinyStories | baseline corpus, BPB fixture, stories260K and tiny1m lineage | CDLA-Sharing-1.0 | verified | **Flag:** generated by GPT-3.5 and GPT-4 per the card. OpenAI's current consumer terms bar using Output "to develop models that compete with OpenAI" [source, terms page via search]. That binds the generator's user, not obviously downstream users of a CDLA dataset, but it is a provenance risk. Keep it as the comparison corpus, and train shipped domain models mostly on owned or Apache-teacher data. |
| stories260K, tiny1m | baselines, tiny1m as a same-tokenizer logit teacher | MIT | repository-verified | tiny1m is the cheapest exact-KD teacher (LM study H5). |
| Olmo 3 (7B, 32B; Instruct and Think), https://huggingface.co/allenai/Olmo-3-7B-Instruct | teacher for synthetic data and sequence-level KD | Apache-2.0; card states "Date cutoff: Dec. 2024" and intended for research and educational use under Ai2's Responsible Use Guidelines | verified | Apache-2.0 places no restriction on training other models with outputs. Open question: the Dolci post-training data may contain outputs of third-party models; the card does not say. Low risk for us (we use Olmo's outputs, not Dolci), but record it. Data cutoff Dec 2024 limits recency. |
| Qwen3.5 small (0.8B, 2B, 4B, 9B), https://huggingface.co/Qwen/Qwen3.5-0.8B | teacher, especially 2B to 4B for laptop-adjacent synthesis | Apache-2.0 (0.8B card verified; others per secondary reports) | verified for 0.8B | Released Feb to Mar 2026; the card states no knowledge cutoff, so record "unknown" and probe it. Check each checkpoint's own LICENSE file: some Qwen releases (for example Qwen2.5-3B and -72B) used other licenses [unverified]. |
| SmolLM2, https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct | small teacher; smoltalk data | Apache-2.0 | verified | Some SFT data is synthetic from other models; check smoltalk's card before using its data directly. |
| Dolma, https://huggingface.co/datasets/allenai/dolma | general text for proxies | ODC-BY, plus terms of the original sources | verified | Mostly unnecessary for our narrow models; heavy to process. |
| Llama 3.x | none | Llama Community License: models trained with outputs, if distributed, must have names beginning "Llama", and the release must display "Built with Llama" | verified | **Do not use.** It conflicts with model naming and attribution rules. |
| Gemma | none | Gemma Terms: "Model Derivatives" include models trained on Gemma outputs (distillation) | verified via archived terms (the current page is dated Apr 2026; Gemma 4 has its own license, not checked) | **Do not use.** Pass-through restrictions would attach to our models. |
| Paid APIs (OpenAI, Anthropic, Google) | none | ToS plus spend | n/a | Excluded: no spend without owner approval, and output-use clauses. |
| CMUdict, https://github.com/cmusphinx/cmudict | lexicon, letter-to-sound training | BSD-style 2-clause text (CMU copyright 1993-2015) | verified | Binary redistribution must reproduce the notice in documentation, so ship it in the release credits. |
| LJ Speech, https://keithito.com/LJ-Speech-Dataset/ | duration and F0 targets for prosody trees | public domain (US) | verified | Single speaker; good for prosody statistics; no unit cutting needed. |
| LibriSpeech, https://www.openslr.org/12 | prosody statistics, recorded-control tests | CC BY 4.0 | verified | Attribution. |
| CMU ARCTIC, http://www.festvox.org/cmu_arctic/ | duration tree training and transfer test (speech H4) | BSD-style, commercial use allowed, per the 2004 paper and report | secondary (site unreachable today) | Check the LICENSE inside the download before use. |
| JSUT | none for the cartridge | non-commercial | from speech.md | **Unsafe** for cartridge assets or tables shipped in ROM. The existing Japanese timing table was fitted to JSUT labels; Decided (Dec 2026): drop JSUT entirely and refit the table from permitted sources ([japanese-support.md](japanese-support.md)). |
| eSpeak NG (GPL-3.0), MBROLA (AGPL-3.0) | reference only | copyleft | from speech.md | Never copy rules or tables into the ROM. |
| Flickr30k; image pixels of any dataset | none | non-commercial or per-image terms | [unverified today] | **Unsafe.** Pictures come from project art only (owner direction). |
| Wikipedia, Simple English Wikipedia | possible teacher grounding for recency | CC BY-SA 4.0 [unverified today] | n/a | Training on it is common practice. Putting retrieved text into a ROM line bank would redistribute share-alike text, so avoid that. |

### 3.2 Data per model

- **Harbor-2 chat:** authored dialogue families and state cards (owned); paraphrase and expansion by an Apache teacher (Olmo 3 7B Instruct or Qwen3.5 4B) with every generated line filtered by grammar and fact checkers; TinyStories only for pretraining warm-up and the comparison fixture; tiny1m logits for KD on the general register.
- **Picture planner:** composer-generated (caption, plan) pairs, 0.2M to 2M examples. Caption phrasing is diversified by an Apache teacher paraphrasing grammar captions (the teacher sees no images). Noun and relation priors from COCO and Visual Genome annotation statistics. Concept inventory from Open English WordNet, Wikidata and Quick Draw frequency. The held-out owner set and generated compositional splits are never trained on.
- **Shape-program writer:** project-authored programs for the concept library (the art DSL), Quick Draw strokes as a drawing prior (approved, CC BY with attribution), plus programs produced by host search: a teacher proposes, the rasterizer and checks verify, and only verified programs are kept. That is a self-training loop with an exact verifier.
- **Decisions:** exact MDP solutions, self-play logs, authored labels.
- **Speech:** CMUdict, LJ Speech, LibriSpeech, ARCTIC (after the license check), and model-output word lists generated from our own models.
- **Idea Machine:** Rust grammars over legal field vocabularies, plus hand-written pitches; teacher paraphrase for premises.

### 3.3 Recency and data-cutoff recording

Every model card (`model pack` output, never committed with weights) records:
- `data_cutoff` per source: the snapshot date of each dataset, the Wikidata dump date, and the WordNet edition.
- `teacher` and `teacher_cutoff`: Olmo 3 states Dec 2024; Qwen3.5 states none, so record "unknown" plus the probe result.
- `concept_library_build` date and the concept count.
- `recency_probe`: the pass rate on a "recent concepts" list built from Wikidata items created or modified after the cutoff. This makes the owner's "an iPhone Duo" category a measured column, not an anecdote.
- Training backend (CPU, CUDA, ROCm, Vulkan, Metal), seed, and the trainer revision.

Recency is a property of the concept library and the word-to-concept table more than of the network. A rebuild that refreshes those two tables from a new Wikidata dump, without retraining the core, should be a supported `model data` path.

---

## 4. Training recipe

### 4.1 Core recipe (all neural models)

1. **Tokenizer.** Domain BPE with 256 to 384 output pieces (LM study H6), with separate, larger hashed input features for the n-gram memory. The objective is displayed bytes per second at fixed quality.
2. **Warm-up in float, then ternary QAT** (Continual QAT, 2502.11895). Run 10 to 20% of the steps in fp32, then switch to absmean ternary with STE. Static power-of-two activation scales are learned (LSQ or PACT style) and frozen before export. Norms and scales fold into RMSNorm.
3. **Distillation.**
   - Same-tokenizer logit KD from tiny1m (alpha 0.5, tau 1 to 2; LM study H5).
   - Sequence-level KD (Kim and Rush) from Apache teachers on domain prompts. The teacher writes text, the student learns it.
   - On-policy KD (GKD or MiniLLM style), only if it beats offline KD on the generation metric.
   - BitNet Distillation's attention-relation loss is applicable only where the student has attention, which means just the recall layer.
4. **Curriculum.** (a) General simple English (TinyStories or teacher-written simple stories) for fluency. (b) The domain mix with paired-fact families. (c) Constrained-task fine-tuning with grammar masks on, per routed expert. "Prerequisites first" ordering (Pedagogically-Inspired Data Synthesis, arXiv 2602.12172) is a reasonable default. The evidence for curricula at our scale is thin, so test it as an arm, not as an assumption.
5. **Over-train.** Inference cost dominates, so target 100 to 300 tokens per active parameter (Sardana et al.), while watching for growing ternary sensitivity (Ouyang et al.). Keep QAT on throughout.
6. **Constrained training.** For every grammar-decoded task, train with the cartridge's mask applied, so that grammar-aligned decoding distortion (2405.21047) is minimized.
7. **Integer export and parity.** `model quant` produces the exact integer model. `model eval` scores only the integer reference. `model verify` checks T1/T2 parity on both cores and both mappings. Float metrics are reported but never promote a model.

### 4.2 Per-model specifics

- **Fast picture planner:** multi-task cross-entropy over slot heads, with Hungarian matching between predicted and target entity slots (DETR style) so slot order does not matter. A MaskGIT-style random slot-masking objective lets the second pass re-predict uncertain slots. A legality mask applies in training.
- **Shape-program writer:** the Harbor-2 backbone plus a routed shape expert. Train on (concept, nearest-library-program prefix, target program) triples so that it learns to edit. Then add a self-training round: sample K programs per held-in concept on the host, keep the ones that pass the rasterizer checks and a host-only recognizability scorer, and retrain. The host scorer is for filtering only, never for the eval.
- **Decisions:** solve exactly when the state space is enumerable. When it is not, run DAgger (Ross et al. 2011, arXiv 1011.0686) against a search teacher, then extract a tree or table (VIPER, Bastani et al. 2018, arXiv 1805.08328). AlphaZero-style self-play (1712.01815) is overkill for every current game.
- **Speech:** CART letter-to-sound per letter over a +/-3 window, from aligned CMUdict; duration tree with <= 64 leaves from ARCTIC or LJ Speech alignments; a DDSP-style differentiable host model of the S-DSP for the phone-target table (speech.md).

### 4.3 Compute estimates [estimate]

FLOPs = 6 x N_active x D x 1.3 (QAT overhead). Sparse memory tables add about 10% for their sparse updates. The laptop figure is 1 to 8 GFLOP/s effective on the Ryzen 7 7840U CPU (the existing single-threaded trainer measured 0.74; naive multithreaded GEMM measured 3.7 to 12.8 at relevant shapes). The RTX 4090 peaks at about 82 TFLOP/s FP32 [unverified spec]. At d = 96 to 128, utilization will be poor; this spec assumes 1 to 5 TFLOP/s effective with large batches (512 sequences x 256 tokens), plus fixed per-step overheads. The Radeon 780M is assumed to reach about 0.2 to 1 TFLOP/s effective. None of these GPU figures is measured. Issue #71's benchmark replaces them.

| Run | N active | D tokens | FLOPs | Laptop CPU | Radeon 780M | RTX 4090 |
| --- | ---: | ---: | ---: | --- | --- | --- |
| Proxy screen | 0.1M | 5M | 3.9e12 | 8 min to 1.1 h | 1 to 5 min | 1 to 3 min wall |
| Fast picture planner | 0.3M | 50M slot-tokens equivalent | 1.2e14 | 4 to 33 h | 2 to 10 min compute | 5 to 15 min wall |
| Harbor-2 main run | 0.35M | 100M | 2.7e14 | 9.5 to 76 h | 5 to 23 min compute | 5 to 20 min wall |
| Harbor-2 + 1.5 MiB n-gram memory + tiny1m KD (top-32 logits) | 0.35M + sparse | 100M | about 3.3e14 | 12 to 90 h | 6 to 30 min | 8 to 30 min |
| Shape expert fine-tune + 2 self-training rounds | 0.35M | 20M + host sampling | about 6e13 + sampling | 3 to 20 h + sampling | minutes | 10 to 40 min |
| Architecture search (Section 4.4) | 200 proxies x 2 seeds with ASHA | | about 1e15 | 4 to 35 days: restrict to about 20 candidates | about 1 to 3 days | 5 to 10 h |
| Teacher synthesis, 50M tokens from a 4B Apache teacher | | | | 10 to 20 tok/s on CPU: 1 to 2 months, infeasible | days | 5 to 14 h at 1k to 3k tok/s batched [estimate; depends on a Rust inference runtime] |

Consequences:
- **A laptop user can train every shipped model** from prepared data in an overnight to weekend run. A laptop user cannot reasonably run broad architecture search or teacher synthesis. So the project should publish (a) the searched recipes and (b) the synthetic datasets, with manifests, as release assets or a dataset repository. Weights stay out of git. *Decided (Dec 2026): Synthetic datasets are not stored or published. Each run regenerates them deterministically from the committed recipe and seed, and records SHA-256 fingerprints in the run manifest. Publishing a dataset anywhere, Hugging Face included, is a later opt-in by the owner.*
- **The trainer must be deterministic on CPU** for CI. GPU nondeterminism is acceptable because only the quantized integer model is verified byte for byte (owner direction, #71).

### 4.4 How `model fit` should search architectures under budgets

1. **Inputs.** A recipe (key=value) naming the use case, the budget row from Section 1 (live seconds per token, or per task, ROM, WRAM, SRAM, mirror bytes) and the game's live factor.
2. **Cost model.** The Section 3.1 form from the LM study: per-kernel additive costs from H1/H2 receipts, attention with a measured sparsity term, element-wise costs, head cost by legal-set size, table builds by sharing. Every cost carries a confidence band; the search uses the pessimistic band for feasibility and the midpoint for ranking.
3. **Static checks.** These make a candidate infeasible, not just penalized: widest matrix input <= mirror cap (256 to 384 for group-3, divided by the draft count if speculative); total LUT bytes plus stack, direct page and NMI <= 8 KiB; KV or state <= the WRAM allowance; SRAM resume state <= the board's SRAM; ROM <= board size; guard condition `2 x sum|x| <= 65535` provable from activation clamps.
4. **Search space.** d in {64, 96, 128, 160}; L in {2..8}; mixer per layer in {minGRU, window attention with w in {32, 64}, gated-delta with dk in {16, 32}}; FFN width and activation; head precision {int8, 2-bit, ternary}; vocabulary {256, 384, 512}; n-gram rows {0, 4k, 16k}; experts {1, 4, 8, 16}; early-exit points.
5. **Procedure.** Enumerate feasible points (thousands), then train a proxy on each surviving point under ASHA successive halving (1810.05934). Rank by the sealed-dev quality metric at equal predicted live latency, then confirm the top 3 to 5 at full scale with 3 seeds. Hand-curated seeds of the space avoid the narrow exploration that LLM-NAS reports for LLM-proposed architectures. An LLM proposer, if one is ever used, is a seed generator only.
6. **Outputs.** A Pareto frontier (quality versus predicted live seconds per token), every point's cost breakdown, and the decision. After `model verify`, the measured tokens per second are written next to the prediction, and the residual feeds back into the cost model.

---

## 5. Quality bars and evaluations

General rules, from the LM study and repository practice: metrics come from the integer reference; test sets are sealed and split by family or compositional stratum; every sealed evaluation is logged with its digest; thresholds are fixed before running; paired bootstrap, Wilson intervals and exact McNemar; 3 seeds; the author does not certify. A model ships as a cartridge default only if it beats the named baseline on its sealed set **and** in a powered human comparison where the use case is player-facing.

### 5.1 Per-model bars

| Model | Baseline to beat | Automatic gate (all required) | Human gate | Held-out sets |
| --- | --- | --- | --- | --- |
| **Harbor-2 chat** | stories260K on the same cartridge (0.098 tok/s live at pos 8; 0.824 integer BPB on the fixture); authored-only lines | T1/T2 parity on both cores; >= 1.0 live tok/s measured at positions 8 and 255 in the target game; paired-fact families: Wilson lower bound >= 0.75 on 60 sealed families (retrieve, rerank and fill pipeline); long-range recall probe >= stock + 15 points; repeated-trigram rate <= stock; domain sealed BPB reported (no threshold against stock, which has a different tokenizer) | blinded pairwise vs stories260K replies in the real game: >= 60% preference, about 194 judgments (for example 12 players x 16 pairs); and non-inferior to authored-only within 5 points on "right for the scene" | 60 paired-fact families; 500-item recall probe; 20,000+ byte domain sealed text; 20 sampler prompts |
| **Picture planner, fast** | keyword planner + library subjects (kit composer); Picture Letters retrieval | 100% legal plans (by construction); every-subject recall >= 0.95 on held-out captions (the keyword planner drops secondaries); DSG-style checklist all-correct >= keyword + 0.15 absolute on the compositional-novel stratum; plan latency <= 1 s live [measured, both cores] | 2AFC vs keyword planner renders: >= 60% win, >= 169 independent judgments (pilot 6 raters, then about 36 raters and 1,060 judgments as console-graphics plans); judged side by side with Cape Orion for look | owner's 22 prompts (sealed, a showcase, too small for statistics on its own); 1,000+ generated captions by novelty stratum (seen combo, novel combo, novel concept, recent/unknown) |
| **Picture, quality** | fast mode at 10 s | checklist gain >= +0.03 over fast; no regression on any stratum | 2AFC vs fast >= 55% on look at the pre-registered size, else shorten quality mode (console-graphics H3) | same |
| **Shape-program writer** | nearest-known-category fallback (generic quadruped), and the "word on a sign" fallback | 100% valid programs (grammar); rasterized output inside size, colour and tile budgets; on held-out novel concepts, the host recognizability proxy improves on the fallback | open-response naming: raters name the subject from the render alone; >= 50% correct, and >= fallback + 20 points; n of about 24 raters x 25 concepts | 200+ held-out concepts not in the library, plus a recent-concepts list from Wikidata |
| **Decisions (any learned)** | the strongest authored rule; for Station, the authored router (80/80) and a 3 KiB bag-of-token linear model | beats or ties the rule on a sealed held-out set; exploit analyzer finds no dominant strategy; counterfactual sensitivity: changed evidence changes the output in the designed direction | paired playtest, >= 23 players for 80% power at a 75% true preference (decision-models.md); playset redesigned first so the policies actually disagree | family-split held-out requests; abstract-MDP coverage |
| **Speech front end** | NRL-style rules re-implemented from the paper; the current 5-unit workshop | lexicon + trees >= 97% token-weighted word pronunciation accuracy on held-out model output within 16 KiB (speech H5); duration tree MAE -10% on a second speaker (speech H4) | MRT >= 75% (24 listeners); SUS and MUSHRA per speech.md (20 to 24 listeners, pilot 6) | held-out generated text with disjoint seeds; ARCTIC speaker B |
| **Idea Machine** | single-pass generation at equal compute; random fields from legal vocabularies | 100% structural validity; QR round trip byte-exact; scaffold builds and passes `game-maker verify`; whole-loop parity on both cores | blind ranking of agentic vs single-pass pitches: >= 60% preference, about 194 judgments | 100 sealed seeds and seed phrases |

### 5.2 What "beat stories260K" means honestly

stories260K is an external anchor, not a controlled baseline: its data, tokenizer and budget all differ. Custom models are compared to it on the things the cartridge cares about: game-grounded correctness, player preference and measured live speed. The integer BPB on the TinyStories fixture is reported for every model trained with TinyStories in its mix, as a fluency sanity check: a custom chat model scoring worse than 0.90 there should be investigated, not shipped.

---

## 6. Recommended default architecture per model, and what would make it exceptional

| Model | Default architecture | Est. cost [estimate, no parity] | What would make it exceptional rather than merely small |
| --- | --- | --- | --- |
| **Harbor-2 (chat core, shared backbone)** | ternary d96 (d128 if H3 says ternary needs the width), 4 layers: 3 minGRU + 1 recall layer (64-key window + 4 learned sinks, or gated-delta dk 16 to 32, decided by H4); ReLU^2 FFN 256; 16k-row hashed bigram+trigram memory in ROM (1.5 MiB); 8 to 16 game-state-routed FFN experts (scene, chat, shape DSL, pitch); domain BPE 384 out with a 2-bit head; indexed or constrained head for slots; ROM prefix-state snapshots per scene; SRAM-resumable state | 0.6 to 1.6 live tok/s at any position; WRAM <= 34 KiB; ROM <= 3.5 MiB | Facts never come from free generation: the retrieve, rerank and fill pipeline passes paired facts while the LM supplies voice. Zero-prefill scenes from ROM snapshots, so the first token appears in about 1 s. Conversations survive power-off with no replay. One backbone serves four tasks through routed experts. Measured, not estimated, tokens per second on both cores, published with parity. |
| **Fast picture planner** | hashed word and bigram bag (16k to 32k rows x 32 to 64 B in ROM, 0.5 to 2 MiB) -> ternary MLP 64-256-256 -> factorized slot heads (global, 6 entity slots with hierarchical concept heads, relation pointers) under legality masks; second MaskGIT-style pass on low-confidence slots; word-to-concept table from WordNet and Wikidata with hypernym fallback | 0.4 to 1.5 s per pass, 2 passes <= 3 s; ROM <= 2 MiB with the concept tables; WRAM <= 32 KiB | Every prompt part is placed or explicitly reported on screen ("I drew a generic animal for 'okapi'"). Thousands of concepts known by hierarchy, not hundreds. Wins on the compositional-novel stratum, not only on seen combinations. A refresh of the concept tables from a new Wikidata dump extends knowledge without retraining. |
| **Quality picture mode** | the fast plan + anytime agent loop: exact checklist critic first, a small learned critic second, beam 4, palette search, Harbor-2 shape programs for novel subjects only, tile refinement over seams | 10 s preview, then improving to 5 min | Monotone, visible improvement that the painter character narrates. The measured quality curve justifies each extra minute (or the mode is shortened). |
| **Shape-program writer** | Harbor-2 + routed shape expert; shape DSL of about 256 tokens (opcodes, 32-level coordinates, ramp IDs, part references); grammar DFA with environment-instantiated fragments (legal ramps, sizes, the tile budget); retrieve-and-edit prefix from the nearest library program; best-of-K with exact raster checks | 60 to 150 tokens, 40 to 250 s at 0.6 to 1.6 tok/s, with early exit on single-legal-token steps | Novel subjects become recognizable to strangers (the naming test), built from parts of known subjects. Every program is valid by construction and stays inside the PPU budget. Self-training with an exact verifier grows the library between releases. |
| **Decisions** | compiled ROM tables for enumerable inputs; a 3 KiB bag-of-token linear model for typed intent; tree or table extraction (VIPER) from search teachers; no live transformer unless inputs are non-enumerable | <= 1 field, usually a few dozen cycles | Opponents that model the player (an 8-byte n-gram player model) and visibly adapt, and that measurably beat authored rules in a powered playtest. Until then, authored rules ship. |
| **Speech front end** | frequency-ranked lexicon from CMUdict over our models' own output vocabulary (hashed, 4-bit phones, stress) + per-letter CART letter-to-sound + a <= 64-leaf duration tree + a declination and accent F0 rule; formant-wave S-DSP back end | < 0.1% CPU per phone; 16 to 40 KiB ROM; 2 to 6 KB ARAM | Speaks every word the cartridge's own models can emit (coverage measured against model output, not a dictionary), concurrently with inference with zero token changes, at MRT >= 75%. |
| **Idea Machine pitch model** | closed fields by a reranker over legal vocabularies (no AR tokens); title and premise by Harbor-2 with a pitch expert, filling authored premise frames under a grammar; critic for coherence and console fit; revise the weakest field | about 20 to 60 s per pitch | Every pitch is buildable: the QR code round-trips and the scaffold passes `game-maker verify`. The worked example ships a real game built from a console-generated pitch. |

---

## 7. Prioritized build order

| Rank | Step | Depends on | Cost | Exit criterion |
| ---: | --- | --- | --- | --- |
| 0 | **Decision records.** (a) Amend D8 (only `sha2` and `flate2`) for an optional, feature-gated GPU backend (Burn/CubeCL) (done: owner approval recorded as D21, not gated on a benchmark); (b) decide how a teacher runs: a Rust runtime crate such as candle, or teacher data generated outside the repository and imported with a manifest; (decided Dec 2026, amended by D23: Teachers run locally on the owner's machine through a pinned open-source runner (llama.cpp first), invoked by the Rust `teach` and `judge` verbs as external tooling, never vendored and never in CI or the ROM; runner, release, weights revision and quantization go in every manifest (D23). No hosted or paid teachers for now; any later hosted use is capped at 50 US dollars in total.) (c) model card schema with data cutoff; (d) the #49 manifest format for datasets | owner | days | owner sign-off. Today PRINCIPLES forbids these crates, so this blocks #71. |
| 1 | **H1 cost model + H2 ternary kernel receipts**, plus a static-scale attention head receipt, a minGRU channel receipt and a gated-delta cell receipt | none | 1 to 2 weeks | H2 <= 40 clk/weight with 0 mismatches, or the ternary track stops (LM study thresholds) |
| 2 | **Eval infrastructure**: sealed sets (the owner's 22 held-out picture prompts, now committed and sealed as `test/painter/held-out-prompts.txt`; generated caption strata; 60 paired-fact families; recall probe; recent-concepts list), bootstrap tooling, seed-variance measurement | none | 1 to 2 weeks | sets sealed and digested |
| 3 | **Trainer v2** (multithreaded CPU, QAT, KD, constrained-mask training, resumable) and the `model recipe/fit/data/train/quant/eval/pack/verify` verbs | 0, 1 | 2 to 3 weeks | reproduces stories260K-shape training; deterministic on CPU |
| 4 | **Fast picture planner** end to end (host, then cartridge) | 1 to 3, kit composer | 2 to 4 weeks | Section 5 bars vs the keyword planner |
| 5 | **Speech front end** (lexicon coverage test first) | 2 | 1 to 2 weeks | speech H5 |
| 6 | **Decision tooling**: exploit analyzer, counterfactual sensitivity, linear baselines; Vanishing Act playset redesign | none | 1 week | decision-models.md steps |
| 7 | **#71 GPU backend benchmark** and the `model fit` search | 0, 3 | 2 weeks | measured 4090, laptop CPU and 780M numbers with setup |
| 8 | **Harbor-2**: H3 width, H4 mixer, H5 KD, H6 vocabulary, then H7 memory, then routed experts and prefix snapshots; the retrieve, rerank and fill pipeline (H8) can start in parallel with any backbone | 1 to 3, 7 | 4 to 8 weeks | Section 5 chat bars |
| 9 | **Shape-program writer** (grammar, retrieve-edit, self-training) | 8, 4 | 3 to 5 weeks | naming-test bar |
| 10 | **Quality picture mode** integration | 4, 9 | 2 to 4 weeks | quality curve bar |
| 11 | **Idea Machine** pitch model | 8, agent loop, game maker | 3 to 4 weeks | #69 evals |
| 12 | **Speed extras**: early exit on constrained steps, REST suffix drafts, PKM | 8 measured | as needed | measured gain with parity |

Rationale: steps 1 and 2 are the cheapest information, and everything depends on them. The fast picture planner ships first because it needs no LM-speed breakthrough, its baseline is weak, and its data is owned. The speech front end and decision tooling are cheap and independent. Harbor-2 is the largest bet and waits on measured kernels.

---

## 8. Risks and uncertainties

1. **Kernel optimism.** Every custom speed number is an estimate. The project's estimates have been 2.3 to 5x optimistic. If H2 lands at 40 to 80 clocks per weight, Harbor-2 drops toward 0.3 to 0.6 tok/s and chat must lean harder on retrieval. Above 80, the ternary track stops.
2. **The 8 KiB low mirror** is the real width limit (256 to 384 inputs), shared with the stack, direct page and NMI state, and further divided by any speculative draft count. It may force d <= 128 and FFN <= 256 to 384 regardless of ROM.
3. **Ternary at 10^5 to 10^6 parameters is barely studied.** Reloaded, TernaryLM and the Aug 2026 degradation paper suggest narrow tasks are fine and general ability suffers. Our tasks are narrow, which helps, but this is unmeasured on our data.
4. **ROM memory may not pay at our token counts.** Engram and PKM results are from 100M+ parameter models with billions of tokens. H7 may fail, in which case ROM goes to retrieval banks, experts and prefix snapshots instead.
5. **Recall without attention.** Zoology says vector-state models fail associative recall. If neither a 64-key window nor a gated-delta layer fixes recall within budget, facts must come from retrieval only. That is already the recommended path for facts.
6. **Licensing drift.** Model licenses change between versions (the Gemma 4 license differs from earlier Gemma terms; some Qwen sizes had non-Apache licenses). Pin exact revisions with the LICENSE file hash in the manifest. TinyStories provenance (GPT outputs) is a residual risk.
7. **Policy conflict.** GPU training and teacher runtimes need crates that PRINCIPLES and D8 forbid today. Without a decision record, #71 cannot land, and laptop-only training limits the architecture search to about 20 candidates. *Update (Dec 2026): resolved for Burn and CubeCL by owner approval (D21). A teacher runtime crate still needs its own stated need.*
8. **Evaluation power.** The owner's 22-prompt set is a sealed showcase, not a statistically powered test. Human studies need 169 to 600 judgments per contrast and volunteer recruiting; paid raters need owner approval. Underpowered studies will produce false "wins".
9. **Compose time in fast picture mode** (0.8 to 7.3 s estimated) can eat the 10 s budget regardless of model speed.
10. **Live factor varies per game.** The 1.25 figure is from one receiver loop. Picture mode with the wait show, HDMA and DMA may be higher. Measure it per game before promising latency.
11. **Real hardware is untested.** All results are emulator or bus-model results. The owner's physical-console session is the only check of DMA, HDMA and refresh timing.
12. **Inherited numbers.** Earlier scratch documents (decision-models.md section 1.1, console-graphics.md section 4.3, the speech CPU share) used the optimistic `docs/math.md` section 4 rate (179.2 clocks per MAC), and the speech share has an arithmetic slip. Their int8 budgets are about 1.7 to 3x too generous, and the speech share is 10x too low. Fix this before those budgets are quoted in tracked docs.

---

## 9. New bibliography (beyond the LM study's verified list)

All arXiv identifiers below were resolved through the arXiv API on Dec 11, 2026, with titles matched.

**Low-bit training**
- Continual Quantization-Aware Pre-Training: When to transition from 16-bit to 1.58-bit pre-training for BitNet language models? (2025). https://arxiv.org/abs/2502.11895
- BitNet Distillation (Microsoft Research, 2025). https://arxiv.org/abs/2510.13998
- TernaryLM: Memory-Efficient Language Modeling via Native 1.5-Bit Quantization with Adaptive Layer-wise Scaling (2026). https://arxiv.org/abs/2602.07374
- Capability-Stratified Degradation in Ternary Language Models (2026). https://arxiv.org/abs/2608.28809

**Recurrent and linear-time cores**
- Yang, Kautz, Hatamizadeh. Gated Delta Networks: Improving Mamba2 with Delta Rule (2024). https://arxiv.org/abs/2412.06464
- Mamba-3: Improved Sequence Modeling using State Space Principles (2026). https://arxiv.org/abs/2603.15569
- Gated DeltaNet-2: Decoupling Erase and Write in Linear Attention (2026). https://arxiv.org/abs/2605.22791
- On Subquadratic Architectures: From Applications to Principles (2026). https://arxiv.org/abs/2606.12364

**Memory**
- Cheng et al. Conditional Memory via Scalable Lookup (Engram) (2026). https://arxiv.org/abs/2601.07372
- Tensorizing Engram: Sharing Latents Across N-Gram Embeddings is Beneficial in LLMs (2026). https://arxiv.org/abs/2606.08347
- Lngram: N-gram Conditional Memory in Latent Space (2026). https://arxiv.org/abs/2605.24869
- Roller et al. Hash Layers For Large Sparse Models (2021). https://arxiv.org/abs/2106.04426

**Decoding: multi-token, speculative, early exit, retrieval**
- Gloeckle et al. Better and Faster Large Language Models via Multi-token Prediction (2024). https://arxiv.org/abs/2404.19737
- Cai et al. Medusa (2024). https://arxiv.org/abs/2401.10774
- FastMTP: Accelerating LLM Inference with Enhanced Multi-Token Prediction (2025). https://arxiv.org/abs/2509.18362
- Parallel Token Prediction for Language Models (2025). https://arxiv.org/abs/2512.21323
- Multi-Token Prediction via Self-Distillation (2026). https://arxiv.org/abs/2602.06019
- Looped Models are Fast Multi-Token Predictors (2026). https://arxiv.org/abs/2611.33896
- Elhoushi et al. LayerSkip: Enabling Early Exit Inference and Self-Speculative Decoding (2024). https://arxiv.org/abs/2404.16710
- He et al. REST: Retrieval-Based Speculative Decoding (2023). https://arxiv.org/abs/2311.08252

**Constrained decoding**
- Geng et al. Grammar-Constrained Decoding for Structured NLP Tasks without Finetuning (2023). https://arxiv.org/abs/2305.13971
- Willard, Louf. Efficient Guided Generation for Large Language Models (2023). https://arxiv.org/abs/2307.09702
- SynCode: LLM Generation with Grammar Augmentation (2024). https://arxiv.org/abs/2403.01632
- XGrammar (2024). https://arxiv.org/abs/2411.15100
- Park et al. Grammar-Aligned Decoding (2024). https://arxiv.org/abs/2405.21047
- Attention Meets Reachability: Structural Equivalence and Efficiency in Grammar-Constrained LLM Decoding (2026). https://arxiv.org/abs/2603.05540
- Decode-Time Grammars: Constrained LLM Generation over a Refinement Order of Grammar Fragments (2026). https://arxiv.org/abs/2607.18357

**Planning, layout, scenes**
- Chang et al. MaskGIT: Masked Generative Image Transformer (2022). https://arxiv.org/abs/2202.04200
- Feng et al. LayoutGPT (2023). https://arxiv.org/abs/2305.15393
- Lian et al. LLM-grounded Diffusion (2023). https://arxiv.org/abs/2305.13655
- Cho et al. Davidsonian Scene Graph (2023). https://arxiv.org/abs/2310.18235

**Test-time compute**
- Madaan et al. Self-Refine (2023). https://arxiv.org/abs/2303.17651
- Brown et al. Large Language Monkeys: Scaling Inference Compute with Repeated Sampling (2024). https://arxiv.org/abs/2407.21787
- Snell et al. Scaling LLM Test-Time Compute Optimally can be More Effective than Scaling Model Parameters (2024). https://arxiv.org/abs/2408.03314
- Jolicoeur-Martineau. Less is More: Recursive Reasoning with Tiny Networks (2025). https://arxiv.org/abs/2510.04871
- Tiny Recursive Models on ARC-AGI-1: Inductive Biases, Identity Conditioning, and Test-Time Compute (2025). https://arxiv.org/abs/2512.11847

**Search, distillation, decisions**
- Li et al. A System for Massively Parallel Hyperparameter Tuning (ASHA) (2018). https://arxiv.org/abs/1810.05934
- LLM-NAS: LLM-driven Hardware-Aware Neural Architecture Search (2025). https://arxiv.org/abs/2510.01472
- MCUBERT: Memory-Efficient BERT Inference on Commodity Microcontrollers (2024). https://arxiv.org/abs/2410.17957
- Pedagogically-Inspired Data Synthesis for Language Model Knowledge Distillation (2026). https://arxiv.org/abs/2602.12172
- Ross, Gordon, Bagnell. DAgger (2011). https://arxiv.org/abs/1011.0686
- Bastani, Pu, Solar-Lezama. Verifiable Reinforcement Learning via Policy Extraction (VIPER) (2018). https://arxiv.org/abs/1805.08328
- Silver et al. Mastering Chess and Shogi by Self-Play (2017). https://arxiv.org/abs/1712.01815

**Teachers and open models**
- Olmo 3 (Ai2, 2025). https://arxiv.org/abs/2512.13961 ; card https://huggingface.co/allenai/Olmo-3-7B-Instruct
- 2 OLMo 2 Furious (2025). https://arxiv.org/abs/2501.00656
- SmolLM2 (2025). https://arxiv.org/abs/2502.02737
- Qwen3.5-0.8B card (Feb 2026). https://huggingface.co/Qwen/Qwen3.5-0.8B

**Licenses fetched today**
- Open English WordNet: https://github.com/globalwordnet/english-wordnet (CC BY 4.0)
- Wikidata licensing: https://www.wikidata.org/wiki/Wikidata:Licensing (CC0)
- Visual Genome: https://homes.cs.washington.edu/~ranjay/visualgenome/about.html (CC BY 4.0)
- Quick Draw: https://github.com/googlecreativelab/quickdraw-dataset (CC BY 4.0)
- TinyStories: https://huggingface.co/datasets/roneneldan/TinyStories (CDLA-Sharing-1.0; GPT-3.5/GPT-4 generated)
- CMUdict: https://github.com/cmusphinx/cmudict/blob/master/LICENSE (BSD-style)
- LJ Speech: https://keithito.com/LJ-Speech-Dataset/ (public domain)
- LibriSpeech: https://www.openslr.org/12 (CC BY 4.0)
- Dolma: https://huggingface.co/datasets/allenai/dolma (ODC-BY)
- Llama 3.1 license: https://dev.meta.ai/llama/llama3_1/license (naming clause 1.b.i)
- Gemma terms archive: https://ai.google.dev/gemma/terms-archive/terms_04_01_24 (Model Derivatives include distillation)
- OpenAI terms of use: https://openai.com/policies/row-terms-of-use/ (competing-models clause, via search result)
- COCO: secondary only (https://huggingface.co/datasets/shunk031/MSCOCO card); recheck https://cocodataset.org/#termsofuse manually.
- CMU ARCTIC: secondary only (Kominek and Black, SSW 2004, https://www.isca-archive.org/ssw_2004/kominek04b_ssw.pdf); recheck the download's LICENSE.
