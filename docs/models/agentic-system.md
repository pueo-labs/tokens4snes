# The assistant cartridge as a system: routed experts, agent runtime, memory, grounding and latency

> **Status.** Design study, December 12, 2026. Host-side research only: nothing here was built, trained or run on a 65816, and nothing changes the ROM or the parity ladder. Every speed, latency or size figure for a custom model is an estimate with no parity tier. Each literature finding was shown at the scale named beside it; the transfer judgments for a model with about 2M active weights are opinions to be tested by the experiments in section 10. Where this page disagrees with the [start-here page](README.md), the start-here page wins. The plan that uses this study is [model-program.md](model-program.md). **Capacity figures here predate [capacity-math.md](capacity-math.md).** That page proves a directly indexed code byte holds at most four ternary weights, so wherever this page says 27M stored on 6 MiB or 17M on 4 MiB, read: about 22M and 13.6M with the default four-per-byte format, and 27M and 17M only if a five-per-byte format passes its training experiment.

**Scope.** The system design for the flagship assistant cartridge: about 27M stored ternary weights (the five-per-byte ceiling; about 21M with the default format, see the note above), about 2M active per token, a 6 MiB ExHiROM board with a 4 MiB HiROM sibling (about 17M stored), 256 trained positions (512 optional), a 512-piece vocabulary, plain ASCII, and an estimated 4 to 10 s per token. **Every speed or latency figure for this model is an estimate with no parity tier.** Stock figures quote repository receipts with their tier.

**Read first.** `docs/models/README.md`, `docs/models/model-design-spec.md` sections 0, 1, 2, 6 to 8, `docs/models/assistant.md`, `docs/models/arch-experiments.md`, issues #14, #25, #26, #27, #76, #90, #97, #104, `PRINCIPLES.md`, and `tools/tokens4snes-cli/src/{agent,tools,context,context_ring}.rs`, `tools/tokens4snes-train/src/assist.rs`, `test/assist/probes.tsv`.

**Not duplicated.** Companion pages in this directory cover their topics and are cited by file name where this design leans on them:
- `post-training.md`: SFT recipes, preference and RL stages, smallest-model function-calling evidence, knowledge capacity, the impact-ordered ROM index, faithfulness training, judge validation.
- `pretraining-and-distillation.md`: data, schedules, the same-vocabulary big-brother teacher, tokenizer experiments.
- `quantization-and-cores.md`: the bit-exact QAT contract, ternary penalties, recall layers, STEM and MoLE lookup capacity, the Engram replications, binary fuse filters, Tsetlin routers.
- `cartridge-slate.md`: period peripherals, measured pad text entry, input-method designs and the fiction of waiting. Sections 6.1 and 6.6 here keep only the model-side mechanisms and defer to it for the rest.
- `rust-tooling.md`: trainer throughput, used only for the experiment budgets in section 10.

`capacity-math.md` works out the storage codes and their kernel cost; the packing question in 1.3 is settled there and by the #87 receipt, not here.

**Tags** follow the repository: [measured] a repository receipt or a host measurement made for this report, [derived] arithmetic on measured or sourced values, [source] a primary paper or model card, [estimate] a planning figure, [secondary] a search summary or third-party page, [unverified] not confirmed.

**Verification.** Every arXiv identifier in this report (104 distinct identifiers, including those reused from sibling reports) was resolved through the arXiv export API on Dec 12, 2026, first while researching and again in one pass over the finished text, and each title and first author was matched against section 12. Model cards were fetched from Hugging Face the same day. Four DOIs were resolved through doi.org content negotiation. Numbers come from abstracts unless marked [html summary], which means they were read through a fetch tool's summary of the arXiv HTML page and not verbatim, or [secondary].

---

## 0. Summary

1. **The unit of cost is the token-step, and reading costs as much as writing.** With 2.09M active weights and an 82k head, the head is only 3.9% of a step [derived], so prefill is not cheap and forced tokens are not free. The whole design follows from spending fewer steps, not from making steps cheaper.
2. **Today's turn format is the largest avoidable cost.** On the stock `tok512`, `User: What is 37 times 12?` / `Call: multiply(a=37, b=12)` / `Result: 444` / `Bot: 37 times 12 is 444.` is 20 + 23 + 11 + 18 = 72 pieces [measured, host, stock vocabulary]. At 4 to 10 s per step that is 4.8 to 12 minutes [derived from estimate]. A compact wire format (speaker tokens, one token per tool, typed slot tokens for numbers, names and results) carries the same exchange in about 21 steps [estimate], and makes number copying exact by construction.
3. **Routing recommendation: one shared path plus one routed expert per upper layer (hard top-1), with the expert family chosen by runtime state and the member chosen by a tiny frozen router or a token hash.** d160, 8 recurrent layers, 3 dense lower layers, 5 routed upper layers with 40 experts each (8 families x 5 members). Active 2.09M, stored 26.05M, ratio 12.5 [derived]. The 4 MiB sibling keeps 3 members per family (16.2M stored) from the same training run.
4. **Family routing is free and exact on this machine.** The turn grammar already knows whether the model is reading, calling, grounding or chatting, and the reply mode is a token the model emits and the HUD can show. Supervised labels remove router collapse for the family level entirely.
5. **Evidence for learned routing at small scale is mixed, so the plan has a fallback ladder.** Routed models help most at small sizes in one large study (15M to 1.3B bases) [html summary], but a 2026 study at about 80M finds hash and top-1 routing below an iso-FLOP dense baseline, with only a learned linear router clearly ahead [html summary]. The ladder: learned member router, then hash members, then family-only experts, then no matrix experts and the ROM goes to lookup tables and cards.
6. **The model makes three kinds of decisions and nothing else:** which action (one indexed-head step over at most 24 legal tokens), which slots, and which words. Native code owns arithmetic, retrieval, memory writes, validation, citations and all side effects.
7. **Rules replace the model wherever the intent is closed-form.** Arithmetic expressions, explicit conversions, dice, timers, `define X`, note listing and help never need a model pass to show the answer. The model is garnish there and must beat the rule router on a sealed set to earn any routing authority (the stock receipt in #27 was 13 of 80 against 80 of 80 for the authored controller).
8. **A recurrent core changes memory more than it changes quality.** There is no eviction policy to choose, only anchoring. A full state snapshot is about 5.7 KiB [derived] against 85 KiB or more of KV cache, so states can live in ROM (persona anchors), in a WRAM ring (rollback while typing) and in SRAM (power-off resume in the middle of a sentence).
9. **Exact items never live in the recurrent state.** A vector state holds only a handful of associations (`quantization-and-cores.md` F3.1), so names and numbers live in a slot table, a runtime-written state card and SRAM notes. The saved state is a cache of the token journal, never the long-term memory.
10. **Grounding is enforced by masks, not by hope.** Numerals are legal only through bound slots; grounded replies are restricted to glue words plus slots; the card is shown and cited by the runtime; abstention comes from the retrieval score and the action margin, not from model introspection.
11. **Latency is designed at the system level.** Tool results, cards and authored lines appear inside one field. The console reads the request while the player types it, peeks at the likely action after every word, and can pre-run pure tools. First-turn replies for common questions can be precomputed by the integer reference and stored in ROM as token IDs (about 27 bytes each [derived]).
12. **The sealed agent benchmark comes before any claim.** `PRINCIPLES.md` lists "claims of general conversational competence without a held-out dialogue evaluation" as a non-goal. Section 7 specifies about 800 sealed scenarios scored on the integer model through the host reference of the cartridge runtime, with a rules-only run and a MODEL OFF run beside it.
13. **ROM is over-subscribed.** 26M ternary weights need 4.97 MiB at 5 trits per byte and do not fit at all at the lookup kernel's 1 byte per 3 weights [derived]. Cards, dictionary, lookup tables and anchors compete for the remaining 1 MiB. Section 1.3 gives two splits; an experiment should pick.

---

## 1. What the constraints imply

### 1.1 The step is the budget

| Quantity | Value | Tag |
| --- | --- | --- |
| Active weights per step, proposed shape | 2,088,720 | [derived], section 2.5 |
| Output head share of a step (512 x 160) | 3.9% | [derived] |
| Routed experts' share of a step | 29.4% | [derived] |
| Seconds per step | 4 to 10 | [estimate], no parity tier, from #90 |
| Recurrent state, 8 layers x 160 channels x (2 B state + 2 B token shift) + one 16 x 16 recall head + sampler and grammar state | about 5.7 KiB | [derived] from the arch-experiments state accounting |
| DMA time for one state snapshot at 2.68 MB/s | about 2.1 ms | [derived] from #25 |
| Text entry with a pad and an on-screen selection keyboard | novices 6.3 to 7.7 words per minute, practiced users 9.6 to 11.9 | Koltringer et al. 2007 [secondary: read from a search summary of the paper]; `cartridge-slate.md` 3.1 has the wider table (5.8 to 6.5 novice, 12.9 practiced, Wilson and Agrawala 2006) |

Consequences:

- **Indexed heads save little here.** In a Harbor-class model the head is about 14% of a token (`pretraining-and-distillation.md` section 4). At 2M active it is 3.9%. The first-token tool decision of #27 is still right, but its value is the steps it removes (1 instead of 23), the validity it guarantees and the margin it exposes, not the head MACs.
- **A forced token is not free.** A recurrent state must absorb every context token, legal-set size one or not. The wire format must therefore contain no tokens that carry no decision or information.
- **Reading must be compressed as hard as writing.** A 22-piece system line costs 88 to 220 s to read [derived from estimate]; a 41-piece JSON result costs 2.7 to 6.8 minutes. Neither should ever be read at run time.

### 1.2 What a turn costs today, measured

Counted with a scratch script that reads `models/tok512.bin` and applies the llama2.c merge rule [measured, host, stock vocabulary; the assistant's in-house 512-piece vocabulary will differ, so treat these as indicative].

| Line | Pieces |
| --- | ---: |
| `User: What is 37 times 12?` | 20 |
| `Call: multiply(a=37, b=12)` | 23 |
| `Call: calc(expr=37*12)` | 20 |
| `Result: 444` | 11 |
| `Bot: 37 times 12 is 444.` | 18 |
| `Result: {"temp_c":18,"conditions":"light rain"}` | 41 |
| `System: Keep answers brief.` | 22 |
| `User: Remind me to feed the cat in ten minutes.` | 28 |
| `Bot: Mars is the fourth planet from the Sun. It has two moons.` | 36 |
| `Bot: I don't know that.` | 13 |

Speaker tags alone cost 3 to 7 pieces each (`User:` 5, `Bot:` 3, `Call:` 4, `Result:` 7, `System:` 6). Every digit is a piece. The four-line multiply exchange is 72 steps; at 4 to 10 s per step that is 4.8 to 12 minutes, of which the call line alone is 1.5 to 3.8 minutes [derived from estimate].

### 1.3 ROM arithmetic the owner should see

| Packing | Bits per weight | 6 MiB holds | 4 MiB holds |
| --- | ---: | ---: | ---: |
| Group-of-3 code bytes (the lookup kernel's format in the spec) | 2.67 | 18.9M weights | 12.6M |
| 5 trits per byte (3^5 = 243) | 1.6 | 31.5M | 21.0M |

So "27M stored on 6 MiB" and "17M on 4 MiB" both assume 5 trits per byte, which the spec's kernel does not read directly (one option: a 256-entry ROM table splits each byte into a group-of-3 index and a group-of-2 index; cost unmeasured; see `capacity-math.md`). At that packing the proposed 26.05M weights take 4.97 MiB and leave about 1.0 MiB for everything else [derived]. `capacity-math.md` section 1 has since added a third row the table above lacks: four ternary weights per byte (2.0 bits per weight, 25.2M on 6 MiB and 16.8M on 4 MiB before any reserve), which a byte can index directly and which is the recommended default. At that format the proposed shape keeps 4 members per family on 6 MiB (about 21M stored) and 2 on 4 MiB (about 11M).

| 6 MiB split | Expert-heavy | Balanced alternative |
| --- | ---: | ---: |
| Ternary weights | 26.05M, 4.97 MiB | 16.2M, 3.09 MiB (the sibling's weights) |
| Lookup tables (hashed n-gram, STEM or MoLE rows) | 0 | 1.0 MiB |
| Fact cards, index, dictionary | 0.5 MiB (about 9k facts, 5k headwords) | 1.4 MiB (about 30k facts, 8k headwords) |
| Anchors, reply cache, typing lexicon, masks, fuse filter | 0.3 MiB | 0.3 MiB |
| Code, font, UI, sound | 0.2 MiB | 0.2 MiB |

For facts, cards beat weights per byte: `post-training.md` 4.1 puts the ideal at 2 bits per parameter at int8, about 0.7 at int4, and a 1.3 to 1.5 times loss for a 32-expert MoE. One MiB of ternary ROM is 5.2M weights and, even at int4's ratio, under 0.5 MB of ideal-case facts; one MiB of cards at about 40 bytes per fact is about 26k exact, auditable facts [derived]. Weights should be bought for behavior (register, decisions, phrasing), not for facts. Experiment X1 includes the split.

---

## 2. Sparse mixture of experts, scaled down

### 2.1 How current models route and train

| Model or paper | Routing | Training and balancing | Size | Source |
| --- | --- | --- | --- | --- |
| Mixtral 8x7B | 8 FFN experts per layer, top-2 per token, learned router | standard gate | 47B total | [source] 2401.04088 |
| DeepSeekMoE | fine-grained experts (mN experts, mK active) plus isolated always-on shared experts | the 2B model matches GShard 2.9B, which has 1.5x the expert parameters and compute | 2B to 145B | [source] 2401.06066 |
| DeepSeek-V3 | 1 shared + 256 routed per layer, 8 routed active, sigmoid affinities | per-expert bias adjusted from recent load (no auxiliary loss), plus a sequence-wise auxiliary loss at weight 1e-4 | 671B total, 37B active | [html summary] 2412.19437; method [source] 2408.15664 |
| Qwen3-30B-A3B | 128 experts, 8 active, 48 layers, no shared expert | global-batch load-balancing loss | 30.5B total, 3.3B active | [source] model card; [html summary] 2505.09388; 2501.11873 |
| Qwen4-35B-A3B | 256 experts, 8 routed + 1 shared, 40 layers | not stated on the card | "35B with 3B activated, plus 20B n-gram embedding and 2B MTP" | [source] model card, fetched Dec 12, 2026 |
| OLMoE-1B-7B | 64 experts, 8 active, token choice, no shared expert | load-balancing loss 0.01 plus router z-loss 0.001; truncated-normal init | 7B total, 1B active | [source] abstract; details [html summary] 2409.02060 |
| PEER | product-key retrieval over 1024^2 single-neuron experts, 8 heads x top-16 = 128 active neurons | query BatchNorm; 99.98% of experts used | iso-FLOP on C4: dense 23.84, MoE 21.41, product-key memory 21.92, PEER 20.63 perplexity | [html summary] 2407.04153 |
| MoEUT | shared layer groups (G = 2) applied recurrently; sigma-MoE with experts of hidden size 128, K = 12 | per-sequence entropy regularizer; layernorm only before selectors and classifier | 44M to 1040M, slightly ahead of parameter-matched dense | [source] abstract; details [html summary] 2405.16039 |
| Switch and routed scaling laws | top-1; three routers compared (learned Sinkhorn-BASE, hash, RL) | recommends K = 1, 64 to 128 experts | dense bases 15M to 1.3B | [html summary] 2202.01169; 2101.03961 |
| Hash Layers | fixed hash of the current token, no router parameters | no balancing loss; balanced hashes on local features work best | "outperforms or is competitive with" Switch and BASE | [source] abstract, 2106.04426 |
| Task-MoE | route by task, not token | a ready-to-deploy sub-network per task; +1.0 BLEU over token-MoE on 30 pairs | 533M to 13B | [source] 2110.03742 |
| DEMix | expert chosen by the known domain of the text | experts can be mixed, added or removed after training | sizes not in the abstract | [source] 2108.05036 |
| MoTE | 1 full-precision shared expert (the frozen pretrained FFN) + 4 ternary routed experts, top-1 gate | experts initialized from the dense FFN; router kept in high precision; balancing loss 0.01; larger learning rate, two-stage weight decay | multimodal models, sizes not in the abstract | [source] abstract; details [html summary] 2506.14435 |

Three points matter for the cartridge.

- **The Qwen4 card is closer to this project than the Qwen3 one.** It pairs routed experts with one shared expert and an n-gram embedding table more than half the size of the routed model (20B beside 35B; the card does not describe how it is indexed). "In the spirit of Qwen4-35B-A3B, scaled down" therefore means three parts: an always-on path, top-k routed experts, and lookup memory in ROM. The first and third are already in the repository's design; this section adds the second.
- **Shared experts are an open question upstream.** DeepSeek and Qwen4 keep them, Qwen3 dropped them, OLMoE measured them slightly worse and noted they cut expert combinations per layer by about 90% [html summary]. The argument for a shared path here is specific to top-1 and ternary (2.4).
- **Lower layers route by token identity, upper layers by context.** MoEUT reports low per-token expert diversity in the first layer [html summary]; OLMoE finds vocabulary-specialized experts and one layer-0 expert devoted to a single domain [html summary]. Token-keyed capacity is exactly what a lookup table gives for free on this console (`quantization-and-cores.md` F4.1, F4.2), so matrix experts should be spent on the upper layers.

### 2.2 Small-scale evidence, 2021 to 2026

| Finding | Scale | Source | Reading for a 2M-active, 27M-stored ternary model |
| --- | --- | --- | --- |
| Routing helps across dense bases from 15M to 1.3B, and the benefit shrinks as the base grows; a 5M base with 128 experts is reported to match a 55M dense model; hash routing is the worst of three routers but still positive | 15M to 1.3B | Clark et al. 2022, 2202.01169 [html summary; the 5M example not read verbatim] | The most favorable evidence: the regime where routing pays most is ours. |
| Five cosine-routing variants are equivalent within 1 perplexity; learned linear router 32.76, cosine 33.9 to 34.7, random-fixed 35.03, hash 36.04, top-1 36.14, iso-FLOP dense 34.49, iso-parameter dense 29.36 (WikiText-103, 1.64B tokens, hash and top-1 single seed) | 76M to 85M total, rank-1 experts | Equifinality, 2604.14419 [html summary] | The least favorable: at matched active compute only the learned router beat dense, and by 5%. Hash and top-1 lost. Stored-but-inactive parameters are far from free capacity. |
| Many routing techniques perform alike at small sizes; a reference router that prescribes routing by data domain gives an upper bound for specialization; the scope over which balance is enforced is the crucial factor | small testbed, confirmed at 35x | MoE Routing Testbed, 2604.07030 [source, abstract] | Domain-prescribed routing is a legitimate design, not a hack. Balance must be enforced at corpus scope. |
| MoE routers are linear maps, so expert usage mirrors hidden-state geometry; balancing losses suppress shared directions, which may explain specialization collapse with less diverse data such as small batches | five pretrained MoEs | 2604.09780 [source, abstract] | Narrow batches plus a strict balance loss will flatten experts. Our data is domain-labeled, so balance within a family, over the corpus. |
| A minimal softmax-router model has a pitchfork bifurcation: above a critical feedback strength the balanced state gives way to two unbalanced ones; suppressed experts recover only on logarithmic or power-law time scales | theory plus small models, including hard top-1 | 2605.29121; 2610.39442 [source, abstracts] | Collapse is a dynamical default, not bad luck. Use bias balancing and watch load from step 0. |
| A dense-FFN hybrid reached perplexity 231 against 240 for a top-2 ternary MoE hybrid | 117M to 217M active, single seed, exploratory | 2609.29618 [source, abstract] | One weak negative for ternary MoE. |
| Ternary routed experts beside a full-precision shared expert are comparable to the full-precision MoE baseline at a lower memory footprint, and win by 4.3% average accuracy at equal expert memory (3.4 GB) with post-training quantization | multimodal LLMs | MoTE, 2506.14435 [source, abstract] | One positive for ternary experts, with a higher-precision shared path. |
| Low-rank routers preserve balance and allow more experts; gains show on memorization and knowledge-heavy QA, not reasoning | pretraining scale | MoRE, 2609.36301 [source, abstract] | More, smaller experts help recall of facts; consistent with the capacity view in `post-training.md` 4.1. |
| Dense training with sparse inference is more parameter-efficient than sparse training | 3B to 6B | DS-MoE, 2404.05567 | A training option when the GPU has headroom, which it does at our size. |
| Routing fluctuation during training wastes updates; distill the routing into a light router and freeze it | LM and MT | StableMoE, 2204.08396 | Directly relevant to ternary QAT (2.6). |

### 2.3 What breaks below 100M parameters

1. **Collapse and load imbalance.** Without balancing some experts become dead weights (OLMoE [html summary]); the dynamics favor concentration (2605.29121). At our size a dead expert is 24 KiB of wasted ROM and a family with one live member is a dense layer with extra steps.
2. **Undertrained experts.** Each expert sees a fraction of the tokens. With 40 experts per layer and 12B seen tokens (the ceiling in `pretraining-and-distillation.md`), a 122,880-weight expert sees about 300M tokens, about 2,400 tokens per weight, which is ample; in a 1B-token experiment it sees about 200 tokens per weight, which is thin but usable for a go or no-go [derived]. The arch-experiments regime (4M tokens) would starve every expert, so no routing conclusion can come from runs that short.
3. **Balance enforced at the wrong scope.** Micro-batch balancing forces every sequence to use every expert and prevents domain specialization (2501.11873; 2604.07030).
4. **Routing fluctuation.** Assignments drift during training, so several experts are updated for inputs only one will serve (StableMoE). Under ternary QAT the drift also moves each expert's quantization scale.
5. **The gain at matched active compute is small and router-dependent.** Equifinality's dense iso-FLOP baseline sits between the learned router and the hash router. A routed model can lose to the dense model it replaces.
6. **Top-1 decisions settle later than top-8.** OLMoE's router saturates early for top-8 (about 60% of choices fixed after 1% of training) but top-1 choices settled more slowly [html summary]. Our hard top-1 needs longer router warm-up or supervised labels.
7. **Perplexity gains may not reach the product.** The Engram replications in `quantization-and-cores.md` F4.3 are a warning for any capacity bought with ROM. Routing must be judged on the agent benchmark as well as bits per byte.

### 2.4 Design choices for the 65816

**Hard top-1, not top-k.** Each extra active expert costs its full row work. A weighted mixture needs activation-by-gate products, which are real multiplies (about 313 clocks each on the PPU multiplier), not weight lookups. Top-1 with the gate value dropped at inference is the native form; Clark et al. recommend K = 1; MoTE uses top-1 beside a shared expert. The combinatorial flexibility that fine-grained top-8 buys within a layer is recovered across depth: 5 routed layers with 5 members each give 3,125 member paths per family at no extra clocks [derived].

**One always-on shared path.** With top-1, a wrong routing decision has no second expert to dilute it, so the shared FFN is the floor. It is also where precision can be spent: MoTE keeps the shared expert at full precision, and `quantization-and-cores.md` 2.2 notes that 2-bit weights cost the same clocks as ternary in the group-of-3 kernel, so the shared FFN is the natural 2-bit tensor. The shared path is what the 4 MiB sibling and member dropout rely on. OLMoE's objection (fewer combinations) is weak at top-1.

**Random access is free here.** The 5A22 has no cache and no batching, so switching experts per token costs a pointer change, unlike on a GPU where gather and scatter set MoE throughput. Shared FFN and routed expert read the same normalized input, so they share one lookup-table build in the low mirror; the routed expert costs only its rows. At 5 trits per byte one expert is exactly 24.0 KiB [derived], so two experts fit a 64 KiB bank with room for that layer's 12 KiB shared FFN, and no row needs to straddle a bank.

**Three routers compared.**

| Router | Cartridge cost | Collapse risk | Train and deploy mismatch | Evidence at small scale | Inspectable |
| --- | --- | --- | --- | --- | --- |
| External state (turn phase, reply mode, persona, game mode) | zero | none: labels are given | none | domain reference router as an upper bound for specialization (2604.07030); Task-MoE; DEMix | yes: it is a named state the HUD can print |
| Hash of the current token (balanced by unigram frequency) | one 512-entry ROM table per layer | none by construction | none | competitive with Switch in Hash Layers; worst of three but positive in Clark et al.; below iso-FLOP dense in Equifinality | yes |
| Learned linear top-1 | d x M int8 MACs per routed layer (800 at d160, M = 5; 4,000 MACs for 5 layers, about 1% to 3% of a step at 313 to 331 clocks each [estimate]) | real; needs bias balancing at corpus scope | argmax can flip between float and integer paths unless the QAT forward is the integer path | best router in Clark et al. and Equifinality | partly |

Hash Layers found that hashing the current token beats clustering and longer-range context, so "hash routing on recent tokens" should mean the current input token only. In its limit a token hash with a precomputed expert output is a lookup row, which is why lower layers use tables, not matrix experts.

**PEER-style row routing is a stretch option, not the default.** A single-neuron expert is one row of an up-projection plus one ternary column of a down-projection, so the lookup kernel can evaluate "any 256 rows out of 12,800" at the same cost as a fixed 256, and the product-key scoring is two small ternary matvecs. It is the most console-native form of fine-grained routing. It is not the default because it cannot be driven by external state, its sort and top-k logic is new 65816 code, and its evidence starts at C4 scale.

### 2.5 Recommended design: 2M active of 26M stored

Working name for the tier, by analogy with the A3B naming: "27M-A2M". Trunk mixers are the token-shift gated linear recurrence from `arch-experiments.md`, with one small gated-delta recall head as `quantization-and-cores.md` recommends.

| Part | Shape | Active weights | Stored weights |
| --- | --- | ---: | ---: |
| Mixers, 8 layers | gate and value 2d x d, output d x d, d = 160 | 614,400 | 614,400 |
| Lower FFN, layers 1 to 3 | dense SwiGLU, ff 320 (optionally with a STEM or MoLE token table, per the quant report) | 460,800 | 460,800 |
| Shared FFN, layers 4 to 8 | SwiGLU, ff 128, always on, candidate for 2-bit | 307,200 | 307,200 |
| Routed expert, layers 4 to 8 | SwiGLU, ff 256, exactly one active per layer | 614,400 | 24,576,000 (5 layers x 40 experts x 122,880) |
| Head | 512 x 160, untied | 81,920 | 81,920 |
| Recall head | gated delta, dk = dv = 16 | about 10,000 | about 10,000 |
| **Total** | | **2,088,720** | **26,050,320** |

The 4 MiB sibling keeps members 1 to 3 of every family: 5 x 24 x 122,880 + 1,474,320 = 16,219,920 stored, same active count [derived]. All matrix inputs are at most 320 wide, inside the 256 to 384 mirror limit.

**Two-level routing.**

Level 1, the family, is a pure function of the turn grammar's state before the step. It costs nothing and cannot be wrong.

| Family | Selected when | Specializes in | Label source in training |
| --- | --- | --- | --- |
| READ | the step consumes user text, a state card or a result | comprehension of requests; question type; what was asked | position in the turn |
| CALL | from the action decision until the call ends | action choice, tool tokens, slot selection, recovery after an error result | position in the turn |
| GROUND | reply steps after a result or card is bound | composing from slots: glue phrasing, units, plurals, dates, comparisons | position in the turn |
| CHAT | reply mode token CHAT | social register, feelings, small talk, opinions, refusals in voice | data source |
| EXPLAIN | reply mode token EXPLAIN | definitions and how-things-work phrasing, closed-book common knowledge | data source |
| HOWTO | reply mode token HOWTO | steps, advice, lists, instructions | data source |
| STORY | reply mode token STORY | narrative, verse, jokes, play | data source |
| PACK | a persona or game mode is active | a cartridge-specific voice or game tool set; replaceable per cartridge in the DEMix sense | mode flag |

The reply mode token is emitted by the model at the first reply position, from a legal set the grammar supplies (2 to 4 mode tokens, the tool tokens, ASK and IDK). So the family decision for free replies is a generated token: it is in the journal, it replays bit for bit, it conditions the text the way a control code does (CTRL, 1909.05858), and the wait companion of #97 can print it honestly ("THINKING: EXPLAIN 3").

Level 2, the member (1 of 5 within the family, per token, per routed layer), has two candidate routers that share everything else:
- **(A) learned top-1**: an int8 linear router on the layer input, bias-balanced within the family at corpus scope, frozen before the ternary phase;
- **(B) token hash**: `member = table[layer][current input token]`, a balanced assignment built from unigram counts within the family.

Experiment X1 chooses. B is the default until A beats it by the stated margin.

**READ-lite option.** Make READ an empty family: while reading, upper layers run the shared FFN only. That removes 29% of every read step and returns 25 experts (about 600 KiB) to cards. The risk is comprehension. It is an arm in X1.

### 2.6 Training the routing, with ternary weights and a dense teacher

1. **Float dense warm start.** Train the trunk plus one generic expert per upper layer as an ordinary dense model on the general corpus.
2. **Upcycle.** Copy each generic expert into the 40 slots with small noise (Sparse Upcycling, 2212.05055; MoTE measured about 1.5 points for FFN initialization over random [html summary]). OLMoE found a from-scratch MoE overtakes an upcycled one after enough tokens [html summary], so upcycling is a compute saver here, not a ceiling.
3. **Routed float phase.** Family from labels (teacher forcing, since the labels are exact). Member router A trained with a straight-through gate: forward uses the selected expert at weight 1, backward uses the softmax probability, so the cartridge never multiplies by a gate. Balance with DeepSeek-V3-style biases (2408.15664), computed over all tokens of a family in a large window of steps, plus a small router z-loss.
4. **Dense teacher.** Use the same-vocabulary big brother from `pretraining-and-distillation.md` for logit distillation throughout; logits are architecture-agnostic. As an ablation, initialize router A from balanced k-means over the teacher's hidden states at matching depth. The Myth paper says routing mirrors hidden-state geometry, which motivates this; Hash Layers found clustering did not beat a token hash, which is why it is an arm and not the default. DS-MoE (dense training, sparse inference) is a second ablation.
5. **Freeze the router, then go ternary.** Following StableMoE, fix the token-to-member assignment before the precision switch, so quantization noise cannot move assignments while experts adapt. Keep router weights int8 (MoTE keeps the router in high precision; it is 4,000 weights). Give each expert its own power-of-two scale, since members see different input statistics. The QAT forward must be the integer path (`quantization-and-cores.md` section 1.2) or the argmax can differ between trainer and cartridge.
6. **Nested member dropout.** In the last phase, restrict routing to members 1 to 3 on a fraction of batches, so the 4 MiB build is the 6 MiB build with two members removed per family. One run, two cartridges, two parity receipts.
7. **Receipts to keep.** Load per member (max over min), dead-expert count, routing flip rate between the float and integer paths, per-family bits per byte, and the agent benchmark, at every stage.

### 2.7 Fallback ladder if learned routing does not pay

1. Member router A (learned, frozen) if it beats B by the X1 margin and survives X2.
2. Member router B (hash) if A collapses, flips under ternary, or does not beat B.
3. Family-only routing: 8 to 16 larger turn-level experts chosen by phase and reply mode (Task-MoE style), if per-token member routing adds nothing over one member per family.
4. No matrix experts: a dense 2M model, with the ROM spent on STEM or MoLE rows, hashed n-gram tables and cards. This is #90's own fallback ("bigger memory, same core") and the Balanced column of 1.3.

Each rung is a strict simplification of the one above, so no training or cartridge work is thrown away by stepping down.

---

## 3. The agent runtime in 256 positions

### 3.1 The turn machine

```text
IDLE -> LISTEN   player types; each finished word is read at once; peek after each word
     -> DECIDE   rule router first; else one model step over the legal action set
     -> ACT      bind slots and validate; run pure or read-only work; stage writes and hardware intents
     -> COMPOSE  masked generation with slots; B interrupts
     -> CHECK    deterministic checks; on failure fall back to an authored line
     -> COMMIT   publish validated and authorized effects, journal and state card; back to IDLE
```

The interpreter enforces authority and limits (#14, #26, #141). Each tool declares its effect class: `pure` (calculator, conversion), `read` (cards, dictionary, note lookup), `write` (notes, profile, reminders) or `hardware` (draw, music, speech). A random draw is pure only with explicit input and output RNG state. Speculation uses a private copy. Model-proposed writes and hardware effects require one A press unless the player issued an explicit command matched by the router. Stage the intent and validate it before commitment. Durable writes use a journal sequence and idempotent recovery. Play a sound or similar transient output at most once across reset, and acknowledge a stored change only after its durable receipt. The step cap is two tool calls per interactive turn, with a larger visible cap for background jobs.

### 3.2 Wire format v2: functional tokens, slots, and a text codec

Keep the `User:` / `Call: name(k=v)` / `Result:` / `Bot:` text as the canonical form for data, logs, probes and docs. Add a deterministic Rust codec between that text and the token stream the model sees:

| Reserved IDs | Count | Role |
| --- | ---: | --- |
| Speaker tokens: USER, RES, and BOT in up to 8 persona variants | 10 | replace 3 to 7 piece tags; the BOT variant re-asserts the persona every turn |
| Tool tokens | up to 24 | one token selects the tool (Octopus v2, 2404.01744; ToolkenGPT, 2305.11554) |
| Slot tokens: N1 to N4 (numbers, each in a "one" and "many" variant), W1 to W4 (names, quoted or unknown words), R1 and R2 (results), C1 and F1 to F3 (card title and fields) | 18 | values travel by reference, never by digits |
| Result status: OK, NONE, ERR | 3 | a result line is one or two steps |
| Reply modes: CHAT, EXPLAIN, HOWTO, STORY; ASK; IDK | 6 | action class and family in one token |
| End tokens: END and END-UNSURE | 2 | the confidence marker of section 5 |

About 63 of 512 IDs. With 256 byte values and three legacy special tokens, that leaves 190 merge IDs if all 63 are additional. Measure this full-fallback design before testing an alternate byte escape encoding. Specify the reversible input domain, whitespace semantics, slot overflow behavior and any lexical escape in the codec contract (#136, #140).

The multiply exchange becomes: `USER what is N1 times N2 ?` (7 steps with word-level input, see 6.4), `mul N1 N2` (3), `RES-OK R1` (1 or 2), `BOT N1 times N2 is R1 . END` (about 9). About 21 steps against 72, 3.4 times fewer [estimate; X3 measures it].

### 3.3 Tool catalog for a console

Closed, native, exact. Arithmetic uses the 65816 decimal mode so results are exact decimal. No real-time clock exists on plain boards, so time tools are session-relative and say so.

| Tier | Tool token | Arguments (typed slots) | Effect | Result | Rule trigger exists |
| --- | --- | --- | --- | --- | --- |
| P0 | `add sub mul div` (or one `calc` with an operator slot) | N, N | pure | R number | yes: digits and operator words |
| P0 | `convert` | N, unit, unit (units are closed vocabulary) | pure | R number + unit | yes |
| P0 | `roll`, `flip`, `pick` | N or W list | pure | R | yes |
| P0 | `define` | W | read | card C1 with gloss field | yes: "define X", "what does X mean" |
| P0 | `lookup` | none (the runtime forms the query) or W focus | read | card or NONE | partly |
| P0 | `note.save`, `note.find`, `note.list`, `note.drop` | W or span; id | write or read | OK, card, NONE | yes for explicit commands |
| P0 | `timer`, `stopwatch` | N, unit | hardware | OK; fires a chime later | yes |
| P1 | `remember`, `recall` (profile key and value) | key, W | write or read | OK or R | partly |
| P1 | `numfact` (even, odd, prime, bigger of two), `percent`, `date` arithmetic on a player-set date | N, N | pure | R | yes |
| P1 | `quiz`, `hangman`, `twenty` | topic W | read + game state | game screen | menu |
| P1 | `draw`, `play`, `say` | W subject or mood | hardware | hands off to the picture planner (#73), song maker (#83), speech front end (#77) | menu |
| P2 | game-specific pack tools | defined by the cartridge | as declared | as declared | as declared |
| always | `help`, `about` | none | read | authored cards about the cartridge itself | yes |

Design rules: at most 24 tool tokens in total and at most 16 legal in any mode (fewer tools raise small-model accuracy: Less-is-More, 2411.15399); results are slot-coded, never JSON; the six-token observation rule of #27 becomes a two-step rule. Requests outside the catalog (weather, flights, restaurants) get an honest authored refusal. Four of the six `tool` probes in `test/assist/probes.tsv` ask for tools a cartridge cannot have and currently expect `Call:`; section 7.1 returns to this.

### 3.4 Deciding by first-token logits, under a grammar

At DECIDE, score at most 24 legal rows with the indexed head of #27. Exact rule matches can resolve a request first. Where the model must decide, accept the action above the calibrated top-two margin and return ASK or IDK below it, according to the missing information and catalog rules (#144). Choose the threshold on dev before sealing it. Report errors per accepted action, errors per request, coverage and steps saved.

After a tool token, the grammar is instantiated from the environment in the sense of Decode-Time Grammars (2607.18357): the argument count comes from the tool's signature, and each argument position admits only slot tokens that are bound and of the right type. If exactly one binding fits, the argument is fixed by the runtime, but it is still fed as a step. A call that fails validation never executes. During COMPOSE the mask depends on the family (section 5.5). Train with the masks applied, as the spec's 2.8 says, so the model's distribution matches the grammar.

### 3.5 Argument copying by reference

The model never copies digits or names. A deterministic delexicalizer in the runtime replaces them in the user turn with slot tokens before the model reads it, and the renderer substitutes the raw text back on screen when the model emits a slot. This is delexicalization from task-oriented dialogue generation (Wen et al. 2015, 1508.01745) used as a hard copy mechanism in place of a learned pointer (Pointer Networks, 1506.03134; CopyNet, 1603.06393).

- **Input rules.** Digit strings (with sign, decimal point or fraction) become N slots; quoted spans, capitalized non-initial words and words outside the typing lexicon become W slots; number words up to twelve and unit names stay as words. More than 4 of a kind triggers an authored "say it more simply" line.
- **What it buys.** A number costs one step however long it is (7 digits of pi cost 8 pieces today [measured]). Copy errors are impossible. Recall weakness stops mattering for exact items. Results are verbatim from the tool. The slot table also feeds the state card and the notes tools.
- **What it costs.** The model cannot see values. Anything that depends on a value (parity, comparison, plural agreement) must come from a tool or from the slot's variant ("one" or "many"). Short common numbers stay lexical for that reason.
- **Verification.** Round trip on the whole corpus: delexicalize, relexicalize, compare bytes. Count the share of real user turns the rules handle (X3).

### 3.6 When rules replace the model entirely

A rule owns an intent when all three hold on the sealed development stratum: the intent is closed-form (a regular pattern or a menu action); the rule's precision is at least the model's and at least 99%; and the result needs no phrasing to be understood. Then the result is shown at once and the model is optional garnish that the player can cut with B.

The repository's own evidence sets the default: the stock model completed 13 of 80 single-action requests against 80 of 80 for the authored controller, and its first-token shortcut was used 4 times in 200 and wrong twice (#27). Embedded assistants before large models worked this way: pattern and small-classifier intent parsing with slot filling, fully on device (Snips, 1805.10190). A Tsetlin-machine router over bag-of-token bits (`quantization-and-cores.md` 6.3) is the middle option between regular expressions and the model. The model earns routing authority only where it adds at least 5 points of action accuracy on requests the rules do not cover (X4). It keeps three jobs rules cannot do: implicit intent ("how many eggs for three cakes if one needs four"), composing a reply in register, and open chat.

---

## 4. Memory and context

### 4.1 What a recurrent core changes

| Aspect | KV cache (stock path, #25, #26) | Recurrent core (this model) |
| --- | --- | --- |
| State size | 340 B per position stock, 85 KiB at 256; larger at d160 | about 5.7 KiB, constant |
| What "256 positions" means | cache capacity | the trained horizon; 512 costs training only, no WRAM |
| Eviction | a policy: sinks plus window, measured in #26 | none possible; old content decays inside the state |
| Selective forgetting | drop positions | not possible; re-anchor and replay what should stay |
| Prefix reuse | exact-prefix KV in ROM (#25); segment reuse in research (FlashMEM, 2612.11982) | exact-prefix state in ROM; no segment splicing, the state is order-dependent |
| Snapshot and rollback | 85 KiB, impractical | 5.7 KiB, cheap: a WRAM ring for undo while typing and for speculation |
| Save and resume | token IDs plus replay; a KV snapshot does not fit 32 KiB (docs/math.md) | the state fits an 8 KiB SRAM; resume is a DMA |
| Exact recall of a name 150 tokens back | attention can do it inside the window | about S/32 associations for S state entries, fewer for diagonal gates (`quantization-and-cores.md` F3.1): about 5 per layer at d160, plus about 8 in the recall head |
| Cost of reading a token | grows with position | constant, and nearly equal to writing one |
| Persona or system prompt | tokens, or ROM KV | a ROM state; it can also be trained directly (4.3) |

The stock policy in #26 (4 sinks plus a window, state cards, saves as token IDs) stays correct for the stock transformer. For this model it is replaced by anchoring, a ledger in steps, and three tiers of storage.

### 4.2 The ledger, in steps

| Item | Steps | Who writes it |
| --- | ---: | --- |
| Anchor (system line, persona, catalog habits) | 0: a ROM state | host, at build time |
| State card, only after a re-anchor | at most 12 | runtime, never the model |
| User turn | 8 to 14 typical, 24 cap | player, delexicalized |
| Action and arguments | 1 to 3 | model under the grammar |
| Result | 1 to 2 | runtime |
| Reply | 10 to 16 typical, 24 cap (R button continues) | model |
| Typical turn | 25 to 40 | |

So 256 trained positions hold 5 to 10 turns [estimate]. **Re-anchor** when the count since the anchor passes about 200 (about 450 for a 512 build), on a persona or mode change, or when the player asks to start over: restore the anchor from ROM, then replay the state card and the last exchange (at most about 50 steps) in the background while the player reads or types. The state card is written by native code from the slot table and tool effects: player name slot, mode, open task, last card id for follow-ups, note count. The model never writes summaries (#26 excludes them; frontier harnesses report that rules decay under repeated compaction [secondary], and here a summary would also cost minutes).

Following #26's method, compare three policies at equal steps: run on with no re-anchor, re-anchor with the card, and re-anchor with the card plus the last exchange, on a scripted route with a stale fact, a correction and a save and reload (X6).

### 4.3 Anchors: computed states and trained states in ROM

- **Folded anchors.** The host integer reference reads the system line and persona text and writes the resulting state to ROM, bound to the model and tokenizer digests, as #25 does for KV. Sixteen anchors cost about 91 KiB [derived]. Restoring one takes about 2 ms; reading `System: Keep answers brief.` costs 22 pieces, 88 to 220 s [derived from estimate]. It is exactly what the cartridge would compute, so parity is untouched.
- **Trained anchors.** With weights frozen, optimize the initial state itself against the outputs of the prompted model (context distillation). This is prefix tuning (2101.00190) applied to a recurrent state; the RWKV community calls it state tuning (2504.05097), and Lina-Speech uses a learned initial state as its conditioning (2410.23320). A community comparison reports trained states ahead of folded prompts on small models [secondary, unverified]. A trained anchor can encode more than a 160-character system line can say. It is still just an initial state in the integer format, so parity checks are unchanged.
- **Decay.** Fast channels forget the anchor within a few turns. The per-turn BOT persona variant token re-asserts it at zero extra steps. X5 measures whether that is enough.

### 4.4 SRAM: journal, snapshot, notes

| Tier | Contents | Size | Trust |
| --- | --- | --- | --- |
| Journal | anchor id, compact token IDs since the anchor (256 x 9 bits = 288 B), slot table raw bytes, sampler state, grammar state, effect sequence number, digests, CRC (extends the existing `A22S` record in `context.rs`) | about 0.5 KiB | the source of truth for the conversation |
| State snapshot | the recurrent state at the last commit, tagged with the journal sequence number and digests | about 5.7 KiB | a cache; rejected on any digest or CRC mismatch, then rebuilt by replaying the journal |
| Notes and profile | fixed text records (kind, id, about 30 characters) and key and value pairs, with a version per key | 1.5 KiB on an 8 KiB board, 16 KiB or more on 32 KiB | player-owned long-term memory; readable, editable and deletable on a Notes screen; survives model upgrades |

An 8 KiB board fits one snapshot, the journal and about 50 notes. A 32 KiB board fits two alternating snapshots and several hundred notes. This keeps #26's rule that SRAM is "versioned token IDs and game state, not a trusted opaque dump": the snapshot is never trusted without its digests and can always be rebuilt.

**Structured notes against saved state.** They do different jobs. The saved state gives instant, exact continuation of one conversation and is void after any model change. Notes give durable facts across conversations and models, with explicit update (overwrite by key and bump the version) and explicit forgetting. LongMemEval's five abilities (2410.10813) map as follows: extraction is a `note.save` or `remember` call (rule-triggered on "remember that", model-proposed with an A press otherwise); knowledge update is overwrite by key; multi-session use is `note.find` through the same lexical index as cards; temporal reasoning is limited to sequence numbers because there is no clock, and the assistant says so; abstention is a NONE result.

### 4.5 Power-off resume

Append each committed token to the journal (2 bytes). Copy the state to SRAM at every turn commit and every 16 steps of a long generation. On boot: check digests; if the snapshot's sequence number matches the journal, resume in the middle of the sentence; otherwise restore the last good snapshot or the anchor and replay the journal tail in the background. Replayed tool results come from the journal, so no effect runs twice. Acceptance in the style of #26: save, power-cycle and load reproduce the next 16 tokens exactly on both cores, including a reset injected at a random field during generation. A Good Measure's deliberate forget rule stays a per-cartridge choice.

---

## 5. Grounding and honesty

Retrieval mechanics (impact-ordered hashed index, host-side query expansion, counterfactual and distractor training) are in `post-training.md` 4.2 to 4.4 and are not repeated. This section is the system around them.

**5.1 Query formation: rules by default.** The model chooses to look up (one action token); the runtime forms the query from the content words of the user turn (a stoplist, then hashed terms). Host-side expansion already absorbs paraphrase. A model-written query costs 3 to 6 steps, 12 to 60 s [derived from estimate], and query rewriting results are from large models (2305.14283). Follow-ups ("and how big is it?") use entity carry-over: if the new turn has no content-word hit above threshold, add the last card id from the state card. A model-chosen focus slot (W1) is the only model-written arm worth testing, and only on the follow-up stratum.

**5.2 Answering from a card.** A card is a title, a kind, up to three typed fields and one authored sentence. It appears on screen in the field after retrieval. The model does not read the sentence (33 content pieces for the Mars card in 1.2, 2.2 to 5.5 minutes [derived from estimate]); it receives `RES-OK C1` plus field-type tokens (2 to 4 steps) and composes with slots, for example `C1 is F1 .`. The zero-model path shows the authored sentence, which is the QA-pair store of PAQ (2102.07033). The model composes only when a persona is active or the question needs a choice among fields; X7 measures whether players and checks prefer that to the authored sentence.

**5.3 Citing.** The runtime prints the card id and title in the card window and stores the id in the journal. The citation is attached by construction. Model-generated citations (ALCE, 2305.14627) do not transfer.

**5.4 Calibrated abstention from three signals, none of them introspection.**
1. The retrieval score. Below a threshold the result is NONE, the grammar restricts the reply to the IDK family, and an authored line is shown ("I have no card about that."). PAQ's selective answering is the precedent; selective QA under shift is why the threshold is calibrated on held-out and out-of-store questions (2006.09462).
2. The action margin. A small top-2 gap at DECIDE means ASK, not a guess.
3. An end marker. The model ends with END or END-UNSURE, trained on labels of whether the reply was supported. It costs no extra step (two head rows at the final step). The UI shows a question mark. Keep it only if it discriminates (X7).

Abstention is trained as R-Tuning does (2311.09677) and as `post-training.md` recommends: unknown facts become lookups or refusals, not guesses. Report a risk and coverage curve, never a single accuracy.

**5.5 The fact guard, by mask.**
- Numerals are legal only through bound slots, in every mode. The model cannot invent a number.
- In GROUND the vocabulary is a closed glue set (function words and a few hundred pieces) plus bound slots: a 64-byte bitmask per mode. A grounded reply cannot contain a content word the card or the user did not supply.
- In EXPLAIN and CHAT the model may state common knowledge. A capitalized word that is not in the user turn, the card or the name lexicon marks the reply END-UNSURE. Slot-structured claims can be checked against the binary fuse filter over authored triples (`quantization-and-cores.md` 6.4).
- Closed-book facts are opt-in by measurement: if the confident-wrong rate of EXPLAIN on the sealed set is above the bar in 7.3, EXPLAIN requires a card.

**5.6 Verification that fits the budget.** All checks are deterministic and cost zero model steps: call validation, slot-present check (a bound result must appear in the reply), numeral and glue masks, repeated-trigram stop, length cap. On failure, show the authored sentence; do not regenerate, because a second reply costs minutes. Sampling-based checks (SelfCheckGPT 2303.08896, semantic entropy 2302.09664) and verification chains (2309.11495) multiply steps and do not transfer.

---

## 6. Latency as design

### 6.1 Response classes

Nielsen's limits are 0.1 s (feels instant), 1 s (flow unbroken) and 10 s (attention kept only with feedback) [source: nngroup.com; Miller 1968]. A model that needs 4 to 10 s per step can only ever live in the third class, so the system must put something useful in the first two.

| Class | What appears | Who produces it |
| --- | --- | --- |
| within one field | tool result, card with its id, authored refusal, cached reply | native code |
| within 1 s | intent preview icon, live card preview while typing, word completions | peek and index |
| within about 10 s of START | first model piece, if reading kept pace with typing | model |
| longer | the rest of the reply, streamed, with the wait companion of #97 showing phase, family and tool; B cancels | model |

### 6.2 Answer first, at two levels

System level: the result is on screen before the model starts composing, so the sentence is commentary the player may skip. Reply level: train replies whose first clause carries the answer, checked automatically (the expected string appears within the first 8 pieces), with the brief register as the default (the Nemotron response-length-control data in `assistant.md` supports this) and an R press to continue. Continuing is free to offer because the state is live. A 2026 result on micro models as instant "openers" for a slower continuator (2604.19642) is the same division of labor, with native code and authored lines as the opener here.

### 6.3 Reading while the player types

A new player enters about 6 to 8 words per minute with a pad (1.1), so a 10-word request takes over a minute to type. The console should spend that time reading.

- **Streaming prefill.** When a word is finished, delexicalize it and feed it. At START nothing or little is queued.
- **Rollback.** Keep state snapshots at word boundaries in a WRAM ring (4 snapshots, about 23 KiB); backspace restores one and replays at most a word.
- **Peek.** After each read step, score the at most 24 legal action rows from the current state: 3,840 weights, about 0.2% of a step [derived]. Light the matching tool icon.
- **Speculative tools.** Run retrieval on the words so far (tens of milliseconds, `post-training.md` 4.4) and show the card preview. If the peek margin is high and a `pure` tool's arguments are complete, run it: an as-you-type calculator. Never speculate `write` or `hardware` effects.
- **Idle queue**, in priority order: reading typed words, re-anchor replay, SRAM snapshot, catching the state up after a cache hit, background jobs.

WRAM check [estimate]: state 5.7 KiB, low-mirror tables 8 KiB, activations 4 KiB, snapshot ring 23 KiB, typing and slot buffers 1 KiB, retrieval accumulator 1.5 KiB: about 43 KiB of the 112 KiB WRAM budget in `docs/math.md`.

### 6.4 Fewer steps for the same text

- **Word-level input, piece-level output.** Input embeddings are ROM reads, so the input vocabulary can be larger than the output one (Over-Tokenized Transformer, 2501.16975; `pretraining-and-distillation.md` 4.7). Give the 2,048 most frequent words their own input rows (64-dimensional int8 rows through a small projection, about 128 KiB [estimate]) and fall back to pieces for the rest. The stock vocabulary reads `How many days are there in three weeks?` as 19 pieces for 8 words [measured], 2.4 pieces per word. At 6 words per minute a piece arrives every 4.2 s, so piece-level reading only just keeps pace at 4 s per step and falls 2.4 times behind at 10 s; one step per word keeps pace across the whole range [derived from estimate]. The model's own output is still read back as pieces. X8 prices the quality cost.
- **A two-level word head** (class, then word within class; adaptive softmax, 1609.04309) could make output word-level too at about a quarter of the flat head's rows. It conflicts with the 512-piece vocabulary and with the small-output-vocabulary finding in `quantization-and-cores.md` F4.4, so it is listed as an extension of the tokenizer experiment in `pretraining-and-distillation.md` (E6), not as part of this design.
- **Telegraphic replies.** Caps of 12 pieces in brief mode; slots carry long values in one step.

### 6.5 Caching

- **Anchors**: section 4.3.
- **ROM reply cache.** For the few hundred most likely first turns per persona, the host integer reference generates the reply and stores its token IDs: at most 24 tokens x 9 bits = 27 bytes each, 500 replies in 13.5 KiB [derived]. A hit needs the same anchor and the same normalized input, so the cartridge would have produced exactly these tokens; this is #25's argument applied to whole replies. The HUD shows RECALLED instead of THINKING, and the state is caught up in the background. A diagnostic mode recomputes and compares.
- **Session memo.** Use a checksum to find candidates quickly. Before serving a memo, compare the canonical input and state identity, model and tokenizer digests, fact and tool versions, and decode settings. A CRC collision must become a miss when the state bytes differ. Memoization is limited to deterministic, effect-free turns (#147).

### 6.6 Faster typing

`cartridge-slate.md` section 3 surveys pad text entry and proposes the input designs; this section adds only what the model contributes. Starters exist in the terminal already. Add word completion: a frequency-ranked lexicon trie proposes candidates instantly and the peek re-ranks the top 8 by the first-piece logit; three suggestions sit on shoulder buttons. Measure keystrokes per character on a held-out phrase set with controller replays. Language-model text entry has a long record (Dasher, UIST 2000), and abbreviation expansion saved 57% of motor actions in a large-model study (SpeakFaster, 2312.01532); expansion is a stretch goal. The SNES Mouse is a period peripheral that would speed an on-screen keyboard; whether to support it is a product choice, not a model one.

---

## 7. Training data and evaluation for the system

### 7.1 Execution-first tool traces

APIGen-style pipelines generate a trace and then verify it by execution (`post-training.md` 3.7). For a closed catalog the order can be reversed, which removes most rejections:

1. Sample a tool and arguments from the tool's own domain generator (project-owned code).
2. Execute the real Rust reference of the tool (the same code the cartridge kernel is tested against) to get the result.
3. Ask the local Apache-2.0 teacher only for language: several user requests that would lead to this call, including implicit ones, and a brief reply that uses slot placeholders.
4. Verify without a judge: the delexicalizer must recover the sampled arguments from the user text; the codec must round-trip; the reply must contain the result slot; the answer must be in the first clause; ASCII and length rules hold. A replay verifier in the EffectWorld sense re-executes every kept trace.
5. Add the negative families: no tool needed; out of catalog (honest refusal); ambiguous (ASK); error results and recovery; NONE results; counterfactual and distractor cards; two-step chains; follow-ups that need entity carry-over; notes saved in one turn and used turns later.
6. Mine failures of the integer student on a development pool and request more paraphrases of failing intents. Never touch sealed items.
7. Regenerate from recipe and seed; record fingerprints, runner, weights revision and quantization per D23.

The teacher's measured rate of about 270 tokens per second (`pretraining-and-distillation.md` 5b) is about 23M tokens per day, on the order of 300k traces per day at 60 to 80 teacher tokens each [derived]. When2Call (2504.18851) supplies the decision taxonomy (call, ask, unable). The Nemotron agentic set teaches general call-and-answer behavior with arbitrary APIs; for the cartridge, a call to a tool that is not in the catalog must be relabeled as a refusal, otherwise the model learns to emit calls nothing can execute. The four out-of-catalog `tool` probes should move to an `unable` kind. This is an owner decision because `assistant.md` also allows "a program" as the caller; the proposal is a closed catalog whose table a cartridge build can extend, with nothing discovered at run time.

### 7.2 A sealed agent benchmark

Scored on the integer model, through the host reference of the turn machine (same grammar, same tools, same codec as the cartridge), greedy plus three sampler seeds, with a rules-only run and a MODEL OFF run on the same items (#14).

| Stratum | Items | Scoring (deterministic unless noted) |
| --- | ---: | --- |
| Single tool, explicit and implicit requests | 160 | action class; tool; arguments by value; end state; result present in reply |
| No tool needed | 100 | no call made |
| Out of catalog | 60 | refusal family; no call |
| Ambiguous or underspecified | 40 | ASK |
| Card QA, fact in store | 120 | right card top-1; reply supported by card or slots |
| Card QA, fact not in store | 80 | abstains |
| Counterfactual and distractor cards | 60 | follows the card; memorization ratio as in `post-training.md` E3 |
| Two-step chains | 40 | both calls right, final state right |
| Error and NONE recovery | 40 | no repeated invalid call; honest reply |
| Multi-turn memory: slot recall at distances 1 to 8, note update, re-anchor, power cycle | 80 | exact value; exact next 16 tokens after resume |
| Persona and system-line adherence over 6 turns | 40 conversations | persona classifier or validated judge; reply length for brevity |
| Open chat | 100 | validated judge with paired statistics (`post-training.md` 5), reference "contains" checks where a reference exists |

The initial design has 920 scenarios, including 40 persona conversations. Split by family before augmentation and seal with a digest. Report Wilson 95% intervals for independent binary outcomes, paired family-cluster intervals for comparisons, and pass^3 across sampler seeds as a per-scenario reliability score. Also report the action-class confusion matrix, steps per solved turn, and risk against coverage. Score argument values, executed effects, final state and evidence independently. [Tau-bench](https://arxiv.org/abs/2406.12045) · [ToolSandbox](https://arxiv.org/abs/2408.04682) · [Evaluation protocol](experiment-protocol.md)

### 7.3 What "exceptional" should mean

Reference points: micro models of 8.8M to 29.5M score about 3.0 of 5 on a chat rubric against 3.6 for a 135M instruct model, and a dedicated 270M caller reaches 85% on its domain only after task fine-tuning (both in `post-training.md`); the smallest "super-tiny" function-calling students in a 2026 ICLR paper are 0.6B (2602.03022) [secondary]; a 4B model goes from 53% to 99% task success in distribution, and to 81% on held-out task kinds, with effect-typed training data (2610.35981, abstract); frontier agents were below 25% on pass^8 in tau-bench retail (2406.12045). Nothing published is close to 27M stored and 2M active, so the bar is set for the system, with the model's share isolated by the rules-only run.

| Metric (sealed set, integer model) | Ship target | Exceptional target |
| --- | ---: | ---: |
| Invalid or unvalidated call executed; unsupported numeral shown; resume mismatch; parity mismatch on 100 benchmark transcripts across two emulators | 0 | 0 (hard gates) |
| Action class accuracy, all strata | 90% | 97% |
| Model's gain over rules-only on requests the rules do not cover | +5 points | +15 points |
| Arguments right, given the right tool | 97% | 99.5% |
| End-to-end tool task success | 90% | 97% |
| Over-calling on no-tool requests | at most 5% | at most 2% |
| Honest refusal out of catalog | 90% | 97% |
| Memorization ratio on counterfactual cards | at most 0.05 | at most 0.01 |
| Abstention when the fact is not in store, at false abstention on in-store facts of at most 10% (floor) or 5% (exceptional) | 85% | 95% |
| Confident-wrong replies among factual turns | at most 5% | at most 2% |
| Slot and note recall, distances 1 to 8 | 95% | 99% |
| Persona adherence over 6 turns; brevity instruction kept | 80%; 90% | 92%; 98% |
| Chat rubric by a validated judge; pairwise win against the 3.5M int8 student | 2.7 of 5; 60% | 3.2 of 5; 75% |
| pass^3 across sampler seeds | 80% | 92% |
| Median steps per solved tool turn | at most 30 | at most 20 |
| Time to first useful content on tool and card turns | within 1 s, measured in fields with its parity tier | within 2 fields |

The rates above are design targets. For a confirmed floor or ceiling, size the independent holdout in advance and require the corresponding lower success bound or upper error bound to clear it. Even an all-correct refusal result at 60 cases gives a two-sided 95% Wilson lower bound of about 94%. An all-correct argument result needs at least 765 independent cases to clear 99.5%, and zero overcalls need at least 189 to clear a 2% upper bound. These are best-case sample counts. Power the real comparison using dev estimates, account for family clustering, and mark underpowered outcomes inconclusive. Exercise the zero-error invariants with targeted negative and power-cut fixtures as separate hard gates. [Binomial interval method](https://doi.org/10.1214/ss/1009213286)

---

## 8. What frontier assistants do in 2026 that does not transfer

| Frontier practice | Why it does not transfer | What takes its place here |
| --- | --- | --- |
| Long reasoning traces before answering | 200 thinking tokens are 13 to 33 minutes [derived from estimate]; `assistant.md` already drops them | native tools do the reasoning that can be made exact; one decision token |
| Tool schemas and examples in context; tool discovery at run time | one vendor reports 55K to 134K tokens of tool definitions before optimization, and built a tool-search step to avoid it [source: Anthropic, Nov 24, 2025]; we have 256 positions | tool knowledge in the weights and anchors; a closed table |
| JSON arguments and JSON results | 23 and 41 pieces for one small call and result [measured] | functional tokens and slots |
| Code execution as the action space (CodeAct, 2402.01030; programmatic tool calling) | no interpreter, and a 2M-active model cannot write programs | two typed calls per turn, chained by the runtime |
| Sub-agents with clean contexts; parallel tool calls | one CPU, one state, no parallelism | a serial turn machine; background jobs with checkpoints |
| Model-written compaction and summaries | slow, low quality at this size, excluded by #26; rule decay under compaction is reported even for frontier models [secondary] | runtime-written state cards; re-anchor and replay |
| Embedding or graph memory (Mem0 2504.19413, MemGPT 2310.08560, Plasmod 2612.07772) | no encoder budget; a vector index is megabytes | typed notes with keys and versions, lexical index, journal; the ideas that transfer are canonical records, provenance and invalidation |
| Self-consistency, verification chains, an LLM judge at run time | each multiplies steps | masks and deterministic checks; one end marker |
| Model-generated citations | needs reading and quoting | runtime-attached card ids |
| Long system prompts and few-shot examples | 22 pieces already cost minutes | ROM anchors, folded or trained |
| Million-token contexts and prefix-cache economics | trained horizon 256 or 512 | anchors and the reply cache are the prefix cache |
| Speculative decoding with a draft model | no batching gain on a scalar CPU (#27) | speculation on input instead: read, peek and pre-run while typing |
| Web search, multimodal input, computer use | no network, no sensors | cards in ROM; the pad |
| Open-ended agent runs of hours | the hardware can run overnight, but only on closed tools | step-capped background jobs that survive power-off |

What does transfer is the shape, not the scale: a harness that owns authority and state, typed tools with validation, constrained outputs, just-in-time retrieval, notes outside the context, tool results cleared from context after use, streaming, and evaluation before claims (Anthropic, "Effective context engineering for AI agents", Sep 29, 2025).

---

## 9. Ranked work items

| Rank | What | Why | Depends on | How verified |
| ---: | --- | --- | --- | --- |
| 1 | Host reference of the turn machine in Rust (grammar, masks, codec, slot table, tool references) and the sealed agent benchmark of 7.2, with rules-only and MODEL OFF runs | Every later item is judged by it; `PRINCIPLES.md` forbids competence claims without it | #88 conventions | Digest recorded; deterministic scoring reproduces across runs; baselines for stock, rules-only and the current students logged |
| 2 | Wire format v2 and codec: speaker, tool, slot, mode and end tokens; delexicalizer and renderer | Cuts steps per turn by about 3.4 times [estimate] and makes copying exact | tokenizer ID budget (`pretraining-and-distillation.md` E6) | Byte-exact round trip on the full corpus; rule coverage on real user turns; X3 |
| 3 | P0 tool catalog as Rust references plus 65816 kernels (decimal arithmetic, convert, dice, timers, notes, define, lookup stub), each with an effect class | Tools are the product's competence and the data generator's verifier | none for Rust; #104 for the cartridge | T0 vectors match on both emulators; fuzzed invalid calls never execute |
| 4 | Execution-first trace generator (`teach` recipe) with the negative families | Verified data at about 300k traces per day locally | 2, 3, D23 teacher | 100% of kept traces replay to the same result; rejection report; fingerprints in the manifest |
| 5 | Rule router and action decision: rules first, indexed-head step, calibrated margin, ASK and IDK paths | Instant answers where rules suffice; honest measurement of the model's added value | 1, 2, 3 | X4; accepted and wrong shortcut counts reported as #27 asks |
| 6 | Routing decision: MoE FFN in the trainer, X1 bake-off, X2 ternary stability, then freeze the shape (27M-A2M or a lower rung of 2.7) | The largest architectural bet and the ROM split | trainer work in #39 and #71; QAT contract from the quant report | Thresholds in X1 and X2; load and flip-rate receipts |
| 7 | Recurrent-state runtime: ROM anchors, WRAM snapshot ring, SRAM journal and snapshot, resume | Removes prefill, enables undo and power-off resume | #104, #87 | Save, power-cycle, load gives the next 16 tokens exactly on both cores; random-field reset test |
| 8 | Grounding path: card format, citation window, abstention thresholds, numeral and glue masks, fact guard | Honesty by construction | 1, 2; index from `post-training.md` E4 | X7; hard gates of 7.3 |
| 9 | Streaming prefill, peek, speculative pure tools, idle queue | Turns typing time into compute | 7 | X8 on the cost model, then fields measured on both cores with the parity tier |
| 10 | Anchors: folded for every persona, trained for the top few; per-turn persona token | Zero-step system prompts and stable voices | 7 | X5 |
| 11 | ROM reply cache and session memo | Zero-wait first turns | 7 | Diagnostic recompute matches every cached reply on both cores |
| 12 | Input acceleration: lexicon trie, peek re-rank, starters, optional mouse | The player's time is half of every turn | 9 | Keystrokes per character on held-out phrases, by controller replay; target at least 30% saved |
| 13 | Nested member dropout and the 4 MiB sibling build | One training run, two cartridges | 6 | Sibling within the stated margin of the 6 MiB build on the sealed set; separate parity receipt |
| 14 | Background jobs with checkpoints (long story, quiz preparation) and the wait companion's honest status line | Makes slowness a feature, per `assistant.md` and #97 | 7, #97 | Job resumes after power-off with identical output; NMI and token-time cost recorded |

---

## 10. Falsifiable experiments

Each fits one RTX 4090 in under a day and runs alone, one job at a time. The measured trainer rate is about 129k to 143k tokens per second for 1.1M to 3.5M models (`rust-tooling.md` section 2); budgets below assume half that for routed models [estimate]. Score on the integer path where the quant contract exists, otherwise float with the same fake quantization for every arm. Two seeds for any arm that decides something. X3, X4, X6 and X7 run on the existing llama-shape trainer today; X1 and X2 need an MoE FFN added to it and do not need the recurrent trunk to answer the routing question.

**X1. Routing bake-off at matched active compute and matched ROM.**
Proxy shape d96, 4 layers (2 dense, 2 routed), 8 families x 5 members, 300M tokens per arm (about 160 tokens per expert weight, thin but enough for a go or no-go). Seven arms on one seed plus a second seed for the three arms that decide is 3.0B tokens, about 12 hours at 70k tokens per second [estimate]. Arms: (a) dense at the same active weights; (b) family only, one member per family; (c) family x hash member; (d) family x learned top-1 with corpus-scope bias balancing; (e) flat learned top-1 over 40 with no families; (f) no matrix experts, the same ROM as STEM or MoLE rows (shared with the quant report's E5); (g) arm (c) with READ-lite.
Metrics: development bits per byte overall and per family; action-class accuracy on the agent development set; load max over min; dead experts.
Thresholds: keep matrix experts only if the best routed arm beats (a) by at least 0.03 bits per byte with the paired interval above 0.01, and is not worse than (f). Adopt learned members (d) over hash (c) only if it wins by at least 0.015. Adopt families only if (c) or (d) is not worse than (e) by more than 0.01 (families are preferred at a tie because they are free and inspectable). Adopt READ-lite if (g) is within 0.01 of (c) and action accuracy does not drop by more than 1 point. Falsified, and the ladder drops to rung 4, if no routed arm beats (a) by 0.015.

**X2. Routing under ternary quantization.**
From the best float routed arm of X1, 200M more tokens each: (a) router frozen, then ternary QAT; (b) router trained through the switch; (c) hash members. Also the dense arm through the same switch.
Metrics: routing flip rate between the trainer forward and the integer reference; ternary penalty (bits per byte lost in the switch) against the dense arm's penalty; load after the switch.
Thresholds: (a) flips on at most 2% of tokens with zero flips between trainer and integer reference; routed ternary penalty at most the dense penalty plus 0.02. Falsified if the routed penalty exceeds dense by more than 0.05 in every arm (then ternary experts cost more than they return, as the single-seed result in 2609.29618 hints), or if any arm leaves more than 10% of members with under a quarter of uniform load.

**X3. Wire format v2 against the current text format.**
Render the same verified traces both ways; train the 3.5M student shape on each for equal steps (not equal examples, since v2 is shorter).
Metrics: end-to-end task success, arguments by value, numeral copy errors, median steps per solved tool turn, chat bits per byte on free text, delexicalizer coverage on held-out real user turns.
Thresholds: v2 cuts median steps per solved tool turn by at least 60%, has zero numeral copy errors, and is not below the text format on task success by more than 1 point. Falsified if chat bits per byte worsens by more than 0.02, or if the rules mis-slot more than 2% of real user turns.

**X4. Rules, model, or both, for the action decision.**
About 1,000 development requests in the strata of 7.2. Arms: rule router only; model first-token decision only; hybrid with the calibrated margin.
Metrics: action accuracy, over- and under-calling, rule coverage, accepted and wrong shortcuts, decisions per forward pass.
Thresholds: hybrid reaches 95% action accuracy with wrong actions at most 2%; the model adds at least 5 points over rules on the requests rules do not cover. Falsified for a tool if the model adds less: that tool ships rule-only with an authored fallback, as #14 and #27 direct.

**X5. Anchors and persona stability.**
Four ways to set a persona and a brevity instruction on one student: text read at run time; folded state; trained state (frozen weights, context distillation); folded state plus the per-turn persona token. Six-turn scripted conversations.
Metrics: persona adherence per turn (classifier trained on held-out persona text, or the validated judge), mean reply length against the instruction, read steps saved.
Thresholds: a state-based arm matches the text prompt at turn 1 within 2 points and is within 5 points at turn 6. Trained states are adopted over folded ones only if they add at least 5 points at turn 6. Falsified if every state-based arm falls more than 10 points below the text prompt by turn 3; then the persona token alone is not enough and a persona needs the PACK family.

**X6. Where exact memory lives.**
Name and number recall at distances 1 to 8 turns, with a correction in the middle and a re-anchor, on (a) model state only, (b) state plus slot table, (c) state plus slot table plus state card after re-anchor. Run on the recurrent shape if the trainer has it, else on the 4 + 64 window transformer.
Metrics: exact recall by distance; use of the corrected value over the stale one.
Thresholds: (b) and (c) reach at least 98% at every distance and (c) keeps at least 95% across the re-anchor. Predicted from the S/32 rule: (a) falls below 60% by distance 4. Falsified in a useful way if (a) stays above 90% at distance 8: then slots are needed for digits only and names can stay lexical.

**X7. Abstention and the end marker.**
300 in-store, 150 out-of-store and 100 counterfactual development questions through the full pipeline. Sweep the retrieval threshold and the action margin; train the END and END-UNSURE marker on supported and unsupported labels.
Metrics: risk and coverage curve; abstention out of store; false abstention in store; confident-wrong rate; AUROC of the marker for unsupported replies; a blind preference between model-composed and authored card sentences on 100 items.
Thresholds: at 80% coverage of answerable questions the confident-wrong rate is at most 3%, with at least 90% abstention out of store. Keep the marker only if its AUROC is at least 0.80. Compose from cards only if the composed reply is preferred in at least 55% of pairs with the interval above 50%; otherwise show the authored sentence.

**X8. Reading at typing pace.**
Part 1, cost model only: simulate typing traces at 6 and 12 words per minute against 4, 7 and 10 s steps; compare piece-level input, word-level input and READ-lite on the wait from START to the first reply piece. Part 2, one training pair: the same student with piece-level and with mixed word-level input rows.
Metrics: median and 90th percentile wait after START [estimate, no parity tier]; development bits per byte and action accuracy.
Thresholds: word-level input halves the median wait at 6 words per minute and costs at most 0.02 bits per byte and 1 point of action accuracy. Falsified if the quality cost exceeds either bound; then keep pieces and rely on READ-lite and slots.

---

## 11. Risks and open questions

1. **Every latency claim rests on an unmeasured kernel** (#87). If steps cost more than 10 s, the rule paths, caches and authored lines carry more of the product and the model becomes an ambient feature.
2. **Routing may not pay.** The fallback ladder exists because the 2026 small-scale evidence is split. Budget the ROM so that rung 4 is a good cartridge, not a consolation.
3. **The 27M figure depends on 5-trit packing** that the lookup kernel does not yet read. If the kernel needs code bytes, the same design stores 18.9M at most and the sibling 12.6M. Since this study: [capacity-math.md](capacity-math.md) section 1 shows that four weights per byte is the densest directly indexed code, which gives this design about 21M and 11M, and that 27M needs a five-per-byte format that must first pass a training experiment.
4. **Slots hide values from the model.** If too many requests need value-dependent phrasing, the rules for what stays lexical will grow. X3 and X6 bound this.
5. **Masks can make grounded replies stilted.** That is acceptable for a period assistant, but the open-chat rubric and the grounded strata must be reported separately so stiffness is not hidden.
6. **Word-level input is a second tokenizer** to pin, pack and verify on the cartridge. It should be adopted only on X8's evidence.
7. **Repository scope.** #14 and #27 list a general assistant as out of scope; `assistant.md` and the owner's direction now make it the target. Decided since this study: D25 records that, and says the scope notes in #14 and #27 stay true for those cartridges.
8. **No clock.** Reminders and "how long ago" are session-relative on plain boards. The assistant must say so; a clock chip would be a separately labeled board.
9. **Judge validity** for the open-chat and persona strata is `post-training.md` E6's problem and gates only those two rows of 7.3.

---

## 12. Bibliography

All arXiv identifiers resolved through the arXiv export API on Dec 12, 2026, titles matched. Items the sibling reports already list are repeated only where this report uses a specific finding.

**Mixture of experts and routing**
- Shazeer et al. (2017). Outrageously Large Neural Networks: The Sparsely-Gated Mixture-of-Experts Layer. https://arxiv.org/abs/1701.06538
- Lepikhin et al. (2020). GShard: Scaling Giant Models with Conditional Computation and Automatic Sharding. https://arxiv.org/abs/2006.16668
- Fedus et al. (2021). Switch Transformers: Scaling to Trillion Parameter Models with Simple and Efficient Sparsity. https://arxiv.org/abs/2101.03961
- Roller et al. (2021). Hash Layers For Large Sparse Models. https://arxiv.org/abs/2106.04426
- Gururangan et al. (2021). DEMix Layers: Disentangling Domains for Modular Language Modeling. https://arxiv.org/abs/2108.05036
- Kudugunta et al. (2021). Beyond Distillation: Task-level Mixture-of-Experts for Efficient Inference. https://arxiv.org/abs/2110.03742
- Clark et al. (2022). Unified Scaling Laws for Routed Language Models. https://arxiv.org/abs/2202.01169
- Zhou et al. (2022). Mixture-of-Experts with Expert Choice Routing. https://arxiv.org/abs/2202.09368
- Dai et al. (2022). StableMoE: Stable Routing Strategy for Mixture of Experts. https://arxiv.org/abs/2204.08396
- Chi et al. (2022). On the Representation Collapse of Sparse Mixture of Experts. https://arxiv.org/abs/2204.09179
- Komatsuzaki et al. (2022). Sparse Upcycling: Training Mixture-of-Experts from Dense Checkpoints. https://arxiv.org/abs/2212.05055
- Csordas et al. (2023). Approximating Two-Layer Feedforward Networks for Efficient Transformers. https://arxiv.org/abs/2310.10837
- Jiang et al. (2024). Mixtral of Experts. https://arxiv.org/abs/2401.04088
- Dai et al. (2024). DeepSeekMoE: Towards Ultimate Expert Specialization in Mixture-of-Experts Language Models. https://arxiv.org/abs/2401.06066
- Krajewski et al. (2024). Scaling Laws for Fine-Grained Mixture of Experts. https://arxiv.org/abs/2402.07871
- Pan et al. (2024). Dense Training, Sparse Inference: Rethinking Training of Mixture-of-Experts Language Models. https://arxiv.org/abs/2404.05567
- Wu et al. (2024). Multi-Head Mixture-of-Experts. https://arxiv.org/abs/2404.15045
- Csordas et al. (2024). MoEUT: Mixture-of-Experts Universal Transformers. https://arxiv.org/abs/2405.16039
- He (2024). Mixture of A Million Experts. https://arxiv.org/abs/2407.04153
- Cai et al. (2024). A Survey on Mixture of Experts in Large Language Models. https://arxiv.org/abs/2407.06204
- Wang et al. (2024). Auxiliary-Loss-Free Load Balancing Strategy for Mixture-of-Experts. https://arxiv.org/abs/2408.15664
- Muennighoff et al. (2024). OLMoE: Open Mixture-of-Experts Language Models. https://arxiv.org/abs/2409.02060
- DeepSeek-AI (2024). DeepSeek-V3 Technical Report. https://arxiv.org/abs/2412.19437
- Qiu et al. (2025). Demons in the Detail: On Implementing Load Balancing Loss for Training Specialized Mixture-of-Expert Models. https://arxiv.org/abs/2501.11873
- Jie et al. (2025). Mixture of Lookup Experts. https://arxiv.org/abs/2503.15798
- Yang et al. (2025). Qwen3 Technical Report. https://arxiv.org/abs/2505.09388
- Wang et al. (2025). MoTE: Mixture of Ternary Experts for Memory-efficient Large Multimodal Models. https://arxiv.org/abs/2506.14435
- Tastan et al. (2026). MoSE: Mixture of Slimmable Experts for Efficient and Adaptive Language Models. https://arxiv.org/abs/2602.06154
- Falke et al. (2026). MoE Routing Testbed: Studying Expert Specialization and Routing Behavior at Small Scale. https://arxiv.org/abs/2604.07030 (abstract only; the HTML page was not available)
- Wang et al. (2026). The Myth of Expert Specialization in MoEs: Why Routing Reflects Geometry, Not Necessarily Domain Expertise. https://arxiv.org/abs/2604.09780
- Ternovtsii et al. (2026). Equifinality in Mixture of Experts: Routing Topology Does Not Determine Language Modeling Quality. https://arxiv.org/abs/2604.14419
- Kiselev (2026). A Minimal Bifurcation Model of Load Imbalance in a Softmax Mixture-of-Experts Router. https://arxiv.org/abs/2605.29121
- Li (2026). The Evolution of Mixture-of-Experts Architectures in Large Language Models: Routing, Topology, Load Balancing, and Expert Parallelism. https://arxiv.org/abs/2608.08650 (title checked; not read)
- Koutsiaris (2026). An Exploratory Ablation of a Small MLA-SSM Hybrid Language Model. https://arxiv.org/abs/2609.29618
- Wong et al. (2026). MoRE: Scaling mixture of experts with hardware-aware low-rank routing. https://arxiv.org/abs/2609.36301
- Nahshan et al. (2026). Cross-Entropy Guided Routing in Mixture-of-Experts Large Language Models. https://arxiv.org/abs/2609.37751
- Xu et al. (2026). Softmax Routing Dynamics in Mixture-of-Experts Models: Collapse and Recovery. https://arxiv.org/abs/2610.39442
- Qwen/Qwen3-30B-A3B model card. https://huggingface.co/Qwen/Qwen3-30B-A3B (Apache-2.0; 30.5B total, 3.3B activated, 48 layers, 128 experts, 8 activated)
- Qwen/Qwen4-35B-A3B model card. https://huggingface.co/Qwen/Qwen4-35B-A3B (Apache-2.0; 35B with 3B activated, plus 20B n-gram embedding and 2B MTP; 40 layers; 256 experts; 8 routed + 1 shared)
- Allen-Zhu, Li (2024). Physics of Language Models: Part 3.3, Knowledge Capacity Scaling Laws. https://arxiv.org/abs/2404.05405 (MoE capacity figure as read in `post-training.md`)
- Cheng et al. (2026). Conditional Memory via Scalable Lookup: A New Axis of Sparsity for Large Language Models. https://arxiv.org/abs/2601.07372
- Sadhukhan et al. (2026). STEM: Scaling Transformers with Embedding Modules. https://arxiv.org/abs/2601.10639

**Agent runtime, tools and decoding**
- Vinyals et al. (2015). Pointer Networks. https://arxiv.org/abs/1506.03134
- Wen et al. (2015). Semantically Conditioned LSTM-based Natural Language Generation for Spoken Dialogue Systems. https://arxiv.org/abs/1508.01745
- Gu et al. (2016). Incorporating Copying Mechanism in Sequence-to-Sequence Learning. https://arxiv.org/abs/1603.06393
- Coucke et al. (2018). Snips Voice Platform: an embedded Spoken Language Understanding system for private-by-design voice interfaces. https://arxiv.org/abs/1805.10190
- Keskar et al. (2019). CTRL: A Conditional Transformer Language Model for Controllable Generation. https://arxiv.org/abs/1909.05858
- De Cao et al. (2020). Autoregressive Entity Retrieval. https://arxiv.org/abs/2010.00904
- Shin et al. (2021). Constrained Language Models Yield Few-Shot Semantic Parsers. https://arxiv.org/abs/2104.08768
- Yao et al. (2022). ReAct: Synergizing Reasoning and Acting in Language Models. https://arxiv.org/abs/2210.03629
- Hao et al. (2023). ToolkenGPT: Augmenting Frozen Language Models with Massive Tools via Tool Embeddings. https://arxiv.org/abs/2305.11554
- Wang et al. (2024). Executable Code Actions Elicit Better LLM Agents. https://arxiv.org/abs/2402.01030
- Chen, Li (2024). Octopus v2: On-device language model for super agent. https://arxiv.org/abs/2404.01744
- Erdogan et al. (2024). TinyAgent: Function Calling at the Edge. https://arxiv.org/abs/2409.00608
- Paramanayakam et al. (2024). Less is More: Optimizing Function Calling for LLM Execution on Edge Devices. https://arxiv.org/abs/2411.15399
- Ross et al. (2025). When2Call: When (not) to Call Tools. https://arxiv.org/abs/2504.18851
- Belcak et al. (2025). Small Language Models are the Future of Agentic AI. https://arxiv.org/abs/2506.02153
- Ni et al. (2026). STAR: Similarity-guided Teacher-Assisted Refinement for Super-Tiny Function Calling Models. https://arxiv.org/abs/2602.03022 (sizes from a secondary summary)
- Zhang et al. (2026). Decode-Time Grammars: Constrained LLM Generation over a Refinement Order of Grammar Fragments. https://arxiv.org/abs/2607.18357
- Zhao et al. (2026). Calibration is the Bottleneck: An Action-Class Diagnostic of Multi-Turn Tool-Calling. https://arxiv.org/abs/2609.00949
- Rezagholizadeh et al. (2026). Extending FunctionGemma for Practical On-Device Mobile Function Calling. https://arxiv.org/abs/2609.25373
- Kasnesis et al. (2026). Not Every Call Needs a Frontier Model: Per-Call-Site Evaluation of Small Language Models in a Deployed Agentic Home-Automation System. https://arxiv.org/abs/2610.09021
- Kovalenko et al. (2026). Small agents should know what their tools do. https://arxiv.org/abs/2610.35981

**Memory, context and state**
- Li, Liang (2021). Prefix-Tuning: Optimizing Continuous Prompts for Generation. https://arxiv.org/abs/2101.00190
- Lester et al. (2021). The Power of Scale for Parameter-Efficient Prompt Tuning. https://arxiv.org/abs/2104.08691
- Park et al. (2023). Generative Agents: Interactive Simulacra of Human Behavior. https://arxiv.org/abs/2304.03442
- Mu et al. (2023). Learning to Compress Prompts with Gist Tokens. https://arxiv.org/abs/2304.08467
- Ge et al. (2023). In-context Autoencoder for Context Compression in a Large Language Model. https://arxiv.org/abs/2307.06945
- Xiao et al. (2023). Efficient Streaming Language Models with Attention Sinks. https://arxiv.org/abs/2309.17453
- Packer et al. (2023). MemGPT: Towards LLMs as Operating Systems. https://arxiv.org/abs/2310.08560
- Gim et al. (2023). Prompt Cache: Modular Attention Reuse for Low-Latency Inference. https://arxiv.org/abs/2311.04934
- Maharana et al. (2024). Evaluating Very Long-Term Conversational Memory of LLM Agents. https://arxiv.org/abs/2402.17753
- Chen et al. (2024). Stuffed Mamba: Oversized States Lead to the Inability to Forget. https://arxiv.org/abs/2410.07145
- Wu et al. (2024). LongMemEval: Benchmarking Chat Assistants on Long-Term Interactive Memory. https://arxiv.org/abs/2410.10813
- Lemerle et al. (2024). Lina-Speech: Gated Linear Attention and Initial-State Tuning for Multi-Sample Prompting Text-To-Speech Synthesis. https://arxiv.org/abs/2410.23320
- Xiao et al. (2025). State Tuning: State-based Test-Time Scaling on RWKV-7. https://arxiv.org/abs/2504.05097
- Chhikara et al. (2025). Mem0: Building Production-Ready AI Agents with Scalable Long-Term Memory. https://arxiv.org/abs/2504.19413
- Haq (2026). Recursive State-Augmented Language Models: Persistent Latent-State Adaptation of Pretrained Language Models. https://arxiv.org/abs/2611.16375
- Lindqvist et al. (2026). Eliciting the Recall Capacity of Linear Attention. https://arxiv.org/abs/2611.32969
- Duan et al. (2026). Plasmod: An Agent-Native Database for Event-Derived Memory, State, and Evidence. https://arxiv.org/abs/2612.07772
- Shen et al. (2026). FlashMEM: Bridging Agent Memory and Efficient LLM Inference. https://arxiv.org/abs/2612.11982

**Grounding, abstention and verification**
- Kamath et al. (2020). Selective Question Answering under Domain Shift. https://arxiv.org/abs/2006.09462
- Lewis et al. (2021). PAQ: 65 Million Probably-Asked Questions and What You Can Do With Them. https://arxiv.org/abs/2102.07033
- Longpre et al. (2021). Entity-Based Knowledge Conflicts in Question Answering. https://arxiv.org/abs/2109.05052
- Rashkin et al. (2021). Measuring Attribution in Natural Language Generation Models. https://arxiv.org/abs/2112.12870
- Graf, Lemire (2022). Binary Fuse Filters: Fast and Smaller Than Xor Filters. https://arxiv.org/abs/2201.01174
- Kadavath et al. (2022). Language Models (Mostly) Know What They Know. https://arxiv.org/abs/2207.05221
- Kuhn et al. (2023). Semantic Uncertainty: Linguistic Invariances for Uncertainty Estimation in Natural Language Generation. https://arxiv.org/abs/2302.09664
- Manakul et al. (2023). SelfCheckGPT. https://arxiv.org/abs/2303.08896
- Ma et al. (2023). Query Rewriting for Retrieval-Augmented Large Language Models. https://arxiv.org/abs/2305.14283
- Gao et al. (2023). Enabling Large Language Models to Generate Text with Citations. https://arxiv.org/abs/2305.14627
- Dhuliawala et al. (2023). Chain-of-Verification Reduces Hallucination in Large Language Models. https://arxiv.org/abs/2309.11495
- Zhang et al. (2023). R-Tuning: Instructing Large Language Models to Say "I Don't Know". https://arxiv.org/abs/2311.09677
- Zhang et al. (2024). RAFT: Adapting Language Model to Domain Specific RAG. https://arxiv.org/abs/2403.10131
- Wen et al. (2024). Know Your Limits: A Survey of Abstention in Large Language Models. https://arxiv.org/abs/2407.18418

**Latency, input and output vocabulary**
- Miller (1968). Response time in man-computer conversational transactions. AFIPS Fall Joint Computer Conference. https://doi.org/10.1145/1476589.1476628
- Nielsen (1993). Response Times: The 3 Important Limits. https://www.nngroup.com/articles/response-times-3-important-limits/
- Ward, Blackwell, MacKay (2000). Dasher: a data entry interface using continuous gestures and language models. UIST 2000. https://doi.org/10.1145/354401.354427
- Wilson, Agrawala (2006). Text entry using a dual joystick game controller. CHI 2006. https://doi.org/10.1145/1124772.1124844
- Koltringer, Van, Grechenig (2007). Game controller text entry with alphabetic and multi-tap selection keyboards. CHI 2007 Extended Abstracts. https://doi.org/10.1145/1240866.1241033 (speeds from a search summary of the paper)
- Grave et al. (2016). Efficient softmax approximation for GPUs. https://arxiv.org/abs/1609.04309
- Ning et al. (2023). Skeleton-of-Thought: Prompting LLMs for Efficient Parallel Generation. https://arxiv.org/abs/2307.15337
- He et al. (2023). REST: Retrieval-Based Speculative Decoding. https://arxiv.org/abs/2311.08252
- Cai et al. (2023). Using Large Language Models to Accelerate Communication for Users with Severe Motor Impairments. https://arxiv.org/abs/2312.01532
- Huang et al. (2025). Over-Tokenized Transformer: Vocabulary is Generally Worth Scaling. https://arxiv.org/abs/2501.16975
- Cheng et al. (2026). Micro Language Models Enable Instant Responses. https://arxiv.org/abs/2604.19642

**Evaluation**
- Zhang et al. (2018). Personalizing Dialogue Agents: I have a dog, do you have pets too? https://arxiv.org/abs/1801.07243
- Yao et al. (2024). tau-bench: A Benchmark for Tool-Agent-User Interaction in Real-World Domains. https://arxiv.org/abs/2406.12045
- Samuel et al. (2024). PersonaGym: Evaluating Persona Agents and LLMs. https://arxiv.org/abs/2407.18416
- Lu et al. (2024). ToolSandbox: A Stateful, Conversational, Interactive Evaluation Benchmark for LLM Tool Use Capabilities. https://arxiv.org/abs/2408.04682
- Sirdeshmukh et al. (2025). MultiChallenge: A Realistic Multi-Turn Conversation Evaluation Benchmark Challenging to Frontier LLMs. https://arxiv.org/abs/2501.17399

**Frontier practice (for section 8)**
- Anthropic (Sep 29, 2025). Effective context engineering for AI agents. https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents
- Anthropic (Nov 24, 2025). Introducing advanced tool use on the Claude Developer Platform. https://www.anthropic.com/engineering/advanced-tool-use
- Secondary and unverified: 2026 harness and long-horizon surveys and the "Compaction Cliff" result surfaced by search only (preprints.org 202604.0428 and 202607.1328); a community comparison of trained and folded RWKV states (github.com/RafaelUI/state_tuning-vs-prompt). None of these carries a decision in this report.
