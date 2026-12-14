# Language models designed for a stock Super Nintendo

> **Status.** Research report from December 2026, kept here so model work can start from a fresh clone. It was written against revision `75ec796`, before the rename to Tokens4SNES landed, and nothing in it has been built, reviewed by CI or checked by an independent reviewer. Prototypes it mentions were scratch code outside the repository and are not published. **Speed figures:** every custom-model speed or latency figure in this report is an estimate with no parity tier. Stock figures quote repository receipts on the FastROM host bus model or an emulator, never real hardware. Where this report disagrees with the [start-here page](README.md) or a later owner decision, the start-here page wins.

Research report on language model designs for the console. The cost-model prototype (Appendix A) was a dependency-free Rust scratch crate and is not published.

Tags follow `docs/research.md`: **[measured]** is a repository receipt (host bus model or emulator, never a real console), **[derived]** is arithmetic on measured or sourced values, **[source]** is a primary paper or document, **[estimate]** is a model with stated assumptions, **[unverified]** has no confirming source. No number in this report comes from real hardware. Every speed figure carries its parity tier: stock figures are "T1/T2 parity, FastROM host bus model" unless labeled live emulator; every custom-model figure is "[estimate], no parity".

---

## 0. Summary

1. **The binding constraint is not the multiplier, and it is not mainly the matrix product either.** The repository's own receipts show that at position 1, only 55% of a stories260K token sits inside the useful multiply loops; 45% is per-row rescaling, normalization, staging, rotary arithmetic and attention bookkeeping. At position 255, the growth in attention cost is 74% of the token. Each extra (head, key) pair costs 36,000 to 74,000 master clocks for 16 lane products, i.e. 2,200 to 4,600 clocks per attention multiply against about 313 per matrix multiply [derived from measured]. A console-native model must attack attention and per-row/per-element overhead first, and the matrix kernel second.
2. **Ternary weights with activation-dependent lookup tables (the T-MAC / bitnet.cpp idea) map unusually well to the 65816.** A two-instruction inner loop (`ldx codes,y` then `adc table,x`) costs 58 FastROM master clocks per group of three weights by the WDC cycle table, 19.3 clocks per weight, against 313 to 331 measured for the stock int8 chain [estimate vs measured]. A Rust simulation of the exact 16-bit `adc` semantics with per-vector biased tables gave 0 mismatches over 6,720 rows at widths 64 to 384, with no per-group `clc`, provided `2 * sum|x| <= 65535`; violating that guard produced 160 wrong rows out of 480 in the adversarial cases [derived, prototype]. The repository's own history says to expect such estimates to land 2.3 to 2.5x high when built (Design B: 134 estimated, 313 to 331 measured), so the planning range is 19 to 48 clocks per weight.
3. **Under a calibrated cost model, console-native designs of 0.33M to 0.66M ternary weights reach an estimated 0.4 to 1.8 live tokens per second, against a measured-and-scaled 0.098 (position 8) and 0.029 (position 255) for stock**, a 4x to 50x range depending on position and on how optimistic the kernel estimates prove [estimate, no parity]. Recurrent mixers give position-independent latency and a state under 1.1 KiB that fits cartridge SRAM; windowed attention with sinks keeps recall but pays per key.
4. **ROM is almost free capacity; compute is not.** A 2 to 4 MiB LoROM/HiROM is commercially ordinary, the stock model uses about 0.27 MiB, and a ROM byte costs 6 master clocks to read on FastROM. The literature on lookup-based capacity (hashed n-gram input embeddings, over-tokenized inputs, product-key and conditional memory) fits this asymmetry better than it fits GPUs, but has only been shown at large scale. That is the most platform-specific open bet in this report.
5. **The evaluation problem is as hard as the hardware problem.** The repository already shows that held-out loss can improve while paired fact choice stays at 0/4 or 0/8, and that a learned picture model did not beat retrieval on unfamiliar subjects. Bits per byte on TinyStories cannot be the promotion metric for a game model. Every hypothesis below pairs a language-modeling metric with a game-grounded, family-split, sealed test and a pre-registered threshold.
6. **Local compute is adequate only for small, disciplined sweeps.** The existing single-threaded Rust trainer measured 475 scored targets/s on the 260K model (about 0.74 GFLOP/s effective) [measured]. Naive multithreaded GEMM in the scratch prototype reached 3.7 to 12.8 GFLOP/s at relevant shapes on the Ryzen 7 7840U [measured, host]. At a planning figure of 3 GFLOP/s effective, a 0.35M-parameter run over 30M tokens takes about 6 hours, so each hypothesis below is budgeted at 15 to 40 CPU-hours, with a cheap proxy scale for screening.

---

## 1. What the repository has already measured

### 1.1 Platform facts that decide model design

| Quantity | Value | Tag and source |
| --- | --- | --- |
| Master clock | 21,477,273 Hz; CPU cycles cost 6 (FastROM, I/O, internal), 8 (SlowROM, WRAM) or 12 (joypad serial) master clocks | [source] `docs/65816-optimization.md` sec. 1, SNESdev Timing |
| DRAM refresh | 40 of every 1,364 clocks (2.9%) | [source] same |
| Work RAM | 128 KiB in two 64 KiB banks; only the low 8 KiB is mirrored into banks $00-$3F/$80-$BF, which also map I/O and FastROM | [source] fullsnes memory map |
| Multipliers | PPU signed 16x8 to 24-bit, no wait, latch shared with BG1 scroll and Mode 7 registers; 5A22 unsigned 8x8, 8-cycle wait | [source] `docs/research.md` sec. 3 |
| Stock KV cache | 340 B/position packed int8 with per-vector block-float scales; 256 positions = 87,040 B | [measured] `docs/math.md` |
| Battery SRAM | 32 KiB on most commercial boards; a 256-position stock KV snapshot does not fit | [source] `docs/math.md` sec. 3 |
| ROM | stock data 273,987 B in a 512 KiB LoROM; 2 MiB to 4 MiB are common commercial sizes; 6 MB the largest shipped | [source] `docs/math.md` sec. 2, 5.2 |

### 1.2 Measured costs, re-derived by the scratch prototype

All rows below are FastROM, T1/T2 parity with the integer reference (layer CRCs, KV and logits), host bus model unless labeled live. They reproduce the numbers in `docs/math.md` "Packed attention reads across both stock WRAM banks" and "Live receiver layer timing" and `docs/65816-optimization.md` "Cold and prepared row costs".

| Measurement | Value |
| --- | --- |
| Stock token, position 1 / 50 / 255 (five layers plus classifier, both cutoffs) | 7.21 / 13.99 / 27.75 s per token, i.e. 0.139 / 0.071 / 0.036 tok/s |
| Useful compact-chain loop, width 64 / 172 | 21,164 / 54,996 clocks per row, i.e. 330.7 / 319.7 clocks per MAC; linear fit 1,115 + 313.3 x cols |
| Share of position-1 time inside useful multiply loops | 85.2M of 154.9M clocks = 55% [derived] |
| Classifier per-row cost outside the useful loop | 5,466 clocks per output row [derived] |
| Attention growth share of the token, position 50 / 255 | 48% / 74% [derived] |
| Marginal clocks per (head, key), cutoffs on: positions 1 to 50 / 50 to 255 | 74,307 / 35,994 [derived] |
| Same, cutoffs off | 86,516 / 56,857 [derived] |
| Live game factor, emulator fields over bus model, layers / classifier | 1.249 / 1.245 [derived from measured, radio-phases positions 5 to 12] |

Two observations matter for everything that follows.

**Attention is the dominant cost and is not linear in context.** The marginal cost per key falls as context grows, with or without the probability cutoff. The most likely cause is data-dependent skipping in the value mix (the kernel skips a lane when the rounded probability or V mantissa is zero, `docs/math.md` "One attention head"), which becomes more frequent as the softmax spreads over more keys. A cost model that treats attention as `keys x constant` will be wrong by up to 2x; it needs a measured sparsity feature. Per attention multiply, the stock kernel spends roughly 7 to 15 times what the matrix kernel spends, because each key pays block-float scale arithmetic, variable shifts, long-indexed WRAM reads of a packed record and an exponential lookup, for only 8 lanes of useful work.

**The isolated row receipts predict full projections well.** Using only the isolated cold, useful and prime receipts, the prototype predicts the measured full 64-row Wq projection (1,394,008 clocks) at +0.2% to +5.0%, and W2 (3,684,846) at -2.2% to -0.4%; the bracket comes from not knowing whether each isolated receipt carries the 1,056-clock measurement wrapper [derived]. This is the first held-out evidence that an additive kernel-level latency model is appropriate on this machine. It is consistent with the absence of caches, branch predictors and out-of-order execution on the 5A22, which makes this one of the best-behaved targets for lookup-table latency models in the hardware-aware NAS literature (Section 2.9).

**The live factor is multiplicative and consistent.** Layers and classifier both run 1.245 to 1.249 times slower in the live receiver than in the bus model. Refresh explains 1.030 of that; the remainder (about 1.21) is NMI, display, DMA and audio handshaking in that particular game. A single multiplicative live factor per game loop is therefore a reasonable first model, to be re-measured per game.

**Estimates on this project have historically been optimistic by 2.3 to 2.5x.** The Design B latch chain was estimated at 134 FastROM bus clocks per MAC from the cycle table; the built, counted-loop compact chain measures 313 to 331. The unrolled bank-sliced variant was measured 17% cheaper than counted loops on the textbook form, which does not close the gap. The prototype therefore carries every new kernel estimate as a range from 1.0x to 2.4x.

### 1.3 Quality receipts that frame the target

| Model and path | Corpus | Result | Tag |
| --- | --- | --- | --- |
| stories260K float / integer | 300-excerpt TinyStories validation fixture, 141,668 B | 0.817696 / 0.823991 bits per byte; integer top-1 agreement with float 95.45% | [measured] `docs/math.md` |
| tiny1m float (same tok512 tokenizer, MIT) | 296 complete excerpts | 0.677901 vs stock 0.814906 BPB; lower loss on 293 of 296 excerpts | [measured] |
| tinyqwen2m float / weight-only int8 | 300 excerpts | 0.5423 / 0.5420 BPB | [measured] `docs/qwen-study.md` |
| stories260K, gain and answer-row fits | paired fact families | development loss improved, paired facts 0/2, 0/4 reserved, 0/8 harbor; ordinary-story BPB regressed | [measured] `docs/model-lab.md` |
| Window 64 + 4 sinks vs full context, stock | 300 excerpts | 0.8388 vs 0.8177 float BPB | [measured] |

The quality frontier on the stock tokenizer is therefore roughly 0.82 BPB (stock) to 0.68 BPB (tiny1m, which does not fit WRAM at full context) on TinyStories, and zero demonstrated competence on fact-conditioned game replies.

---

## 2. Literature survey, with transfer analysis

For each line of work: the claim, the evidence scale, and whether it transfers to a 3.58 MHz scalar 65816 with no cache, 128 KiB WRAM, cheap ROM reads and models of 10^5 to 10^6 parameters.

### 2.1 Extreme quantization and multiplication-free inference

**BitNet and BitNet b1.58.** BitNet replaced linear layers with binary-weight `BitLinear` trained from scratch [Wang et al. 2023]. BitNet b1.58 uses ternary weights {-1, 0, +1} quantized by absmean per tensor and 8-bit per-token absmax activations, and reports parity with FP16 LLaMA-style baselines from about 3B parameters (perplexity 9.91 vs 10.04), but a gap at 700M (12.87 vs 12.33) [Ma et al. 2024]. The 2B4T report scales this to 4T training tokens [Ma et al. 2025]. BitNet a4.8 pushes activations to 4 bits with hybrid sparsification [Wang et al. 2024]. bitnet.cpp's kernels report 2.37x to 6.17x CPU speedups on x86 and use exactly the group-of-weights lookup idea [Wang et al. 2024b].
*Transfers:* the training recipe (absmean ternary, STE, keep higher precision in embeddings and norms, train from scratch rather than post-hoc) and the kernel idea. *Does not transfer:* the scale result. All "matches FP16" claims are at 3B or more; at 700M there is a gap.

**Ternary at small scale.** Nielsen and Schneider-Kamp study 1.58-bit QAT on language and vision models from 100K to 48M parameters and report state-of-the-art small-LM performance "when doubling hidden layer sizes" [Nielsen and Schneider-Kamp 2024]. Spectra finds ternary models (TriLMs) scale better per bit and match FloatLMs at 3.9B, with consistent wins above 1B [Kaushal et al. 2024]. ParetoQ finds a learning transition between 2 and 3 bits and that ternary, 2-bit and 3-bit sit on a similar size-accuracy frontier, generally above 4-bit and binary [Liu et al. 2025]. Ouyang et al. find quantization-induced degradation grows with training tokens per parameter, so heavily trained small models suffer most from low-bit post-training quantization [Ouyang et al. 2024]. Kumar et al. fold precision into scaling laws [Kumar et al. 2024]. SLMQuant reports that small models are more quantization-sensitive than large ones and that LLM techniques transfer poorly [Wang et al. 2025].
*Transfers:* the direction is clear and consistent: at our scale, expect ternary to need roughly 2x width to match float, and expect post-training ternarization of a published checkpoint to fail (which PRINCIPLES already rules out). Ternary QAT from scratch is the only credible path. *Uncertain:* whether 2x width is enough at 10^5 to 10^6 parameters on narrow-domain text; nobody has measured this on TinyStories-like data with a 512-piece vocabulary. Because extra width costs only about 19 to 48 clocks per weight and almost no ROM, "2x width ternary" is still much cheaper on this machine than 1x width int8.

**Binary and early ternary networks.** BinaryConnect [Courbariaux et al. 2015], BNN [Courbariaux, Hubara et al. 2016], XNOR-Net [Rastegari et al. 2016], Ternary Weight Networks [Li et al. 2016], Trained Ternary Quantization with learned asymmetric scales [Zhu et al. 2016] and TernaryBERT with distillation [Zhang et al. 2020] established the training machinery. *Transfers:* TTQ-style per-tensor scales are free here (they fold into the next normalization). Binary weights would be cheaper still (8.3 clocks per weight with groups of 7 [estimate]) but every study above shows a sizeable quality drop from ternary to binary, and ParetoQ places binary below ternary on the frontier. *Recommendation:* ternary first, 2-bit (four levels, still a 64-entry group-of-3 table) as the fallback for sensitive matrices such as the output head.

**Straight-through estimators and QAT.** Bengio et al. introduced the STE [2013]; Yin et al. analyzed why it works for activation quantization [2019]. LSQ learns quantizer step sizes [Esser et al. 2019], PACT learns activation clipping [Choi et al. 2018], LLM-QAT uses data-free distillation for QAT [Liu et al. 2023]. Jacob et al. [2018] define the integer-only inference scheme with fake quantization during training, folded batch norm and a fixed-point output multiplier; I-BERT extends integer-only inference to GELU, softmax and LayerNorm with polynomial approximations [Kim et al. 2021].
*Transfers fully,* and with one platform-specific twist: on this CPU, a fixed-point output multiplier per row costs a software or PPU multiply, and the stock path pays 5,466 clocks per row outside the loop. The integer design should push all scales to per-tensor powers of two (shifts) or fold them into the next RMSNorm, which is scale-invariant. This is the Jacob et al. recipe with the multiplier forced to 1 and the shift learned or chosen at calibration.

**Block floating point.** Flexpoint [Koster et al. 2017], hybrid BFP training [Drumond et al. 2018] and the OCP Microscaling formats [Rouhani et al. 2023] share one exponent across a block. The stock converter already uses a block-float row scale (mantissa plus exponent per row) and per-vector KV scales. *Transfer is negative at runtime:* variable per-block shifts are loops on the 65816, and the per-key exponent alignment in stock attention is a prime suspect for its 2,200 to 4,600 clocks per lane product. Keep block scaling as a training and storage device; make runtime exponents static per tensor.

**Lookup-table inference.** LUT-GEMM [Park et al. 2022] and T-MAC [Wei et al. 2024] precompute, for each small group of activations, all possible partial sums over the weight patterns, then replace multiply-accumulate with table lookup and addition; T-MAC reports up to 4x over llama.cpp and 11 tok/s for a 3B BitNet on a Raspberry Pi 5. LUT-NN instead learns centroids of activations and looks up precomputed products [Tang et al. 2023]; MADDNESS hashes activations into prototypes [Blalock and Guttag 2021].
*Transfers strongly (T-MAC style); weakly (LUT-NN style).* The T-MAC form is exact, so it keeps bit-exact parity with a host integer reference, which the project requires. Section 3.2 gives the 65816 version: 27-entry biased 16-bit tables per group of three int8 activations, placed in the low 8 KiB WRAM mirror so that one data bank reaches both FastROM code bytes and the tables. LUT-NN and MADDNESS approximate the activations, which would need its own parity story and adds a learned encoder per layer; they are research curiosities here.

**AdderNet and shift-add networks.** AdderNet replaces cross-correlation with an L1 distance [Chen et al. 2019]; DeepShift [Elhoushi et al. 2019] and ShiftAddNet [You et al. 2020] use power-of-two weights so multiplies become shifts; ShiftAddLLM reparameterizes pretrained LLMs post-training [You et al. 2024]; MatMul-free LM combines ternary dense layers with an element-wise recurrent token mixer up to 2.7B parameters [Zhu et al. 2024].
*Mixed transfer.* Shifts are not cheap on the 65816 (one cycle per bit position for each `asl`/`lsr`, with a 16-bit accumulator) and the PPU multiplier is already wait-free, so power-of-two weights save little over int8 and lose to ternary lookup. AdderNet's absolute differences need a compare and branch per element. The MatMul-free LM is the most relevant single paper: it validates the combination "ternary channel mixing plus element-wise recurrent token mixing" that the Lantern-R design below adopts.

### 2.2 Small-model architecture and scaling

**TinyStories.** Eldan and Li show that models under 10M parameters, even with one transformer block, produce fluent and consistent stories when trained on a narrow synthetic corpus written in a 3 to 4 year old's vocabulary [Eldan and Li 2023]. *Transfers as a principle:* narrowing the distribution is worth more than parameters at this scale. Game dialogue is a narrow distribution, but it is narrow in a different way (named entities, state-dependent facts, short turns), so TinyStories BPB is a proxy at best.

**Scaling laws and over-training.** Kaplan et al. [2020] and Chinchilla [Hoffmann et al. 2022] relate loss to parameters and tokens; Chinchilla's compute-optimal ratio is about 20 tokens per parameter. Sardana et al. argue that when inference dominates, models should be over-trained past that point [2023]. MiniCPM's warmup-stable-decay schedule makes it cheap to continue training [Hu et al. 2024]. *Transfers with a caveat:* inference cost on the cartridge dominates absolutely, so over-training is right, but Ouyang et al. show over-training increases low-bit sensitivity, which is an argument for QAT throughout rather than a late quantization pass. The laws were fit far above 10^6 parameters; do not extrapolate their exponents to 3 x 10^5.

**Depth versus width.** MobileLLM finds deep-and-thin beats wide-and-shallow below 1B, along with embedding sharing, GQA and block-wise weight sharing, for +2.7 and +4.3 accuracy points at 125M and 350M [Liu et al. 2024]. Levine et al. give a theoretical depth-width tradeoff for self-attention [2020]. *Transfer is conditional:* on a GPU, depth costs latency through serialization; here every layer costs roughly its weights plus a fixed per-layer overhead (norms, quantization, table builds), so the trade is purely arithmetic and the calibrated cost model decides it. MobileLLM's block-wise weight sharing (run the same block twice) is attractive here: it doubles depth at zero ROM cost but not zero compute, which is the wrong resource to save. It helps only if ROM were binding, and it is not.

**Tied embeddings.** Press and Wolf [2016] and Inan et al. [2016] tie input and output embeddings; stories260K and MobileLLM both tie. *Transfer is partial:* tying saves ROM, which is cheap here, while the output head costs `V x d` operations per token, which is expensive. The more relevant idea is to *untie and asymmetrize*: a small output vocabulary for compute and a large input vocabulary for capacity (see over-tokenization below).

**Vocabulary and tokenizer.** BPE [Sennrich et al. 2015], SentencePiece [Kudo and Richardson 2018] and unigram LM with subword regularization [Kudo 2018] are the standard tools; Schmidt et al. argue that compression alone does not predict downstream quality [2024]; Dagan et al. study tokenizer choice and adaptation [2024]; Tao et al. find compute-optimal vocabulary grows with model size [2024]; ByT5 shows byte-level models can work at large scale [Xue et al. 2021]. Super Tiny Language Models explore byte-level tokenization with pooling at 10M to 100M [Hillier et al. 2024]. *Transfers with a platform-specific objective:* on the cartridge the output head costs `V x d` lookup work per token and the display wants bytes per second, so the right objective is displayed bytes per second at fixed quality, i.e. `(bytes per token) x (tokens per second)`. The stock tok512 yields 2.14 bytes per token on the validation fixture (139,756 bytes over 65,241 targets) [derived]. Byte-level output would quadruple token count for a 2x cheaper head at most; it loses.

**Over-tokenization and lookup memory.** Over-tokenized transformers decouple input and output vocabularies and find loss falls roughly log-linearly with input vocabulary size, at any model size they tried [Huang et al. 2025]. Hash embeddings [Svenstrup et al. 2017], compositional embeddings [Shi et al. 2019] and ALBERT's factorized embedding [Lan et al. 2019] reduce embedding cost. Product-key memory [Lample et al. 2019], memory layers at scale [Berges et al. 2024], scaling embedding layers [Yu et al. 2025] and Engram's hashed n-gram conditional memory with a U-shaped compute-versus-memory allocation law [Cheng et al. 2026] add parameters that are read, not multiplied. Infini-gram shows unbounded n-gram statistics remain informative alongside neural LMs [Liu et al. 2024b].
*This is the most hardware-favorable line in the survey and the least validated at our scale.* Reading a 96-byte embedding row from ROM and adding it to the residual costs on the order of 5,000 clocks [estimate], under 1% of a custom token, while 1 MiB of ROM holds about 10,900 such rows. None of the cited results is below about 100M parameters; with 20M to 30M training tokens, a 16K-row table sees each row about 1,000 to 2,000 times on average but Zipfian tails will be undertrained. Hypothesis H7 tests it.

### 2.3 Sequence mixers: attention-free, recurrent, windowed

**Recurrent and state-space models.** RWKV reformulates attention as a linear recurrence with per-channel decay [Peng et al. 2023], with matrix-valued states in RWKV-5/6 [Peng et al. 2024] and generalized delta-rule state evolution in RWKV-7 [Peng et al. 2025]. S4 [Gu et al. 2021], Mamba's selective SSM [Gu and Dao 2023] and Mamba-2's state space duality [Dao and Gu 2024] are the SSM line. Linear attention [Katharopoulos et al. 2020], RetNet [Sun et al. 2023] and gated linear attention [Yang et al. 2023] sit between. Feng et al. strip GRU and LSTM to minGRU/minLSTM, whose gates depend only on the input so training parallelizes by scan, and report competitive results [Feng et al. 2024]. Hyena uses long implicit convolutions [Poli et al. 2023].
*Transfers well in inference form.* A minGRU layer at inference is two projections plus, per channel, one sigmoid lookup and two products: about 300 to 900 clocks per channel [estimate], with no dependence on position. State is `d` 16-bit words per layer: 1,024 bytes for four layers at d=128, which can be saved to battery SRAM so a conversation resumes after power-off with no replay. That is a capability the stock KV design cannot offer (32 KiB holds only 96 stock positions). Mamba-style selective scans with a state size of 16 per channel multiply the per-channel cost by 16 and the state by 16; RWKV-6/7 matrix-valued states are heavier still. Hyena's FFT convolutions do not map to this CPU. *Training transfer:* parallel-scan training is natural in Rust on a CPU; no CUDA kernels are needed.

**Recall limits.** Zoology shows that gated convolution and recurrent models underperform attention specifically on associative recall, which explains most of their perplexity gap [Arora et al. 2023]; Based shows the recall-throughput tradeoff and recovers recall with a small sliding window plus linear attention [Arora et al. 2024]. *This transfers directly to game use:* an NPC must recall a name or fact stated 100 tokens ago. It motivates a hybrid (recurrent layers plus one short-window attention layer) and a dedicated recall probe in H4.

**Windowed and sink attention.** Longformer combines local windows with global tokens [Beltagy et al. 2020]. StreamingLLM shows that keeping the first few tokens as attention sinks recovers window-attention quality and enables unbounded streams [Xiao et al. 2023]. The repository already measured both effects on its own models: on stories260K, window 64 plus 4 sinks scored 0.8388 BPB against 0.8404 without sinks and 0.8177 at full context; on tinyqwen2m after cache eviction, the most-recent-192 window beat first-4-plus-recent-188 on loss but the sink variant agreed more often with the full-cache winner [measured]. *Transfers, with a twist:* StreamingLLM recommends a dedicated sink token in pretraining; for a model trained from scratch here, a learned sink is free and should be part of the recipe.

### 2.4 Mixture of experts at tiny scale

Sparsely gated MoE [Shazeer et al. 2017], Switch Transformers [Fedus et al. 2021], unified routing scaling laws [Clark et al. 2022] and fine-grained MoE laws [Krajewski et al. 2024] show that conditional computation buys parameter count at fixed compute. Clark et al. report the benefit of routing shrinks as the dense base grows, which suggests that at tiny scale the relative benefit could be larger. *Transfer:* ROM makes extra experts free and an active expert costs the same as a dense FFN, so MoE fits the asymmetry. Two obstacles: learned routers need data per expert (a 4-expert FFN at 30M tokens gives each expert about 7.5M tokens), and load-balancing losses are fragile at small scale. The platform-native variant is **game-state routing**: the game already knows the scene, speaker and mode, so a deterministic route selects a scene-specific FFN or adapter from ROM. This is closer to multi-task adapters than to learned MoE, and it is cheap to test once a base model exists.

### 2.5 Retrieval augmentation and reranking for constrained domains

kNN-LM interpolates a neural LM with nearest-neighbor retrieval over a datastore [Khandelwal et al. 2019]; REALM [Guu et al. 2020], RAG [Lewis et al. 2020] and RETRO [Borgeaud et al. 2021] condition generation on retrieved passages; DPR [Karpukhin et al. 2020] and ColBERT [Khattab and Zaharia 2020] provide dense retrieval and late-interaction reranking. *Transfer for game use is strong in its simplest form:* the game has a closed world, an authored line bank and an explicit state. The repository's own evidence points the same way: Picture Letters never beat retrieval on unfamiliar subjects, and the stock model never passed a paired-fact family. Scoring 64 authored lines of d=96 by a dot product with a context vector is about 2.3M clocks (0.11 s FastROM) at the measured stock int8 row cost, or about 0.25M with ternary lookup including the table build [estimate]. The LM's job shifts from "know the fact" to "choose or fill the right authored frame", which the Action Desk already does with five phrases.

### 2.6 Distillation

Hinton et al. distill with temperature-softened teacher distributions [2015]; Kim and Rush introduce word- and sequence-level distillation for autoregressive models [2016]; DistilBERT [Sanh et al. 2019], TinyBERT [Jiao et al. 2019] and MiniLM [Wang et al. 2020] distill encoders; born-again networks show same-size students can beat teachers [Furlanello et al. 2018]. For generative LMs, GKD trains on student-generated sequences with teacher feedback [Agarwal et al. 2023] and MiniLLM uses reverse KL with on-policy optimization [Gu et al. 2023]. Capacity gap: very large teachers can produce worse students [Mirzadeh et al. 2019; Cho and Hariharan 2019], with a reported optimal teacher size that scales linearly with the student [Zhang et al. 2023]. Beyer et al. stress patient, consistent distillation with long schedules [2021]. Data synthesis: TinyStories itself, phi-1's "textbook" data [Gunasekar et al. 2023], Self-Instruct [Wang et al. 2022], and distilling step-by-step [Hsieh et al. 2023].

*Transfers, constrained by the repository's rules.* Host tooling must be Rust with no crates beyond `sha2` and `flate2`, so any teacher must run in the project's own Rust forward pass. Two such teachers already exist and are verified: **tiny1m** (MIT license, same tok512 tokenizer digest as stock, 0.678 vs 0.815 BPB) and **tinyqwen2m** (different 1,000-piece tokenizer). tiny1m permits exact logit distillation with no tokenizer mapping and sits at a sensible capacity ratio (a few times the student). stories15M (tok32000) can serve only sequence-level distillation and runs on the order of 100 tokens per second in naive single-sequence Rust (about 30 MFLOP per token) [estimate]. Large instruction models for domain data synthesis would require either a paid API (excluded without owner approval) or a large local runtime outside the language rule, and their licenses must be checked for distillation clauses. The realistic domain-data path is authored seed scenes expanded by grammar-based templates, with paired counterfactual families built in.

### 2.7 Evaluation at tiny scale

Bits per byte normalizes loss by UTF-8 bytes so that tokenizers can be compared; it is the Pile's headline metric [Gao et al. 2020] and the repository already uses original source bytes as the denominator. Contamination inflates scores when test text resembles training text [Magar and Schwartz 2022]; for authored game content, the defense is splitting by scenario family and sealing a test set that is scored once per decision. Minimal-pair evaluation (BLiMP) [Warstadt et al. 2019] is the linguistic analog of the repository's paired fact families, where a family passes only if both counterfactual versions are answered correctly. FActScore decomposes generations into atomic facts [Min et al. 2023]; in a closed world the atomic facts are the game state, so factuality can be checked exactly. For human evaluation, ACUTE-Eval uses pairwise comparisons of whole dialogues [Li et al. 2019]; Chatbot Arena aggregates pairwise preferences [Chiang et al. 2024]; van der Lee et al. [2019] and Howcroft et al. [2020] document best practice and the inconsistency of human-eval criteria. For statistics, Dror et al. [2018] give significance-testing guidance for NLP and Card et al. [2020] show many NLP comparisons are underpowered. TinyStories graded with GPT-4; that is excluded here by the no-paid-service rule and is in any case a biased judge.

Speed with parity: MLPerf Tiny reports latency only at a fixed accuracy target [Banbury et al. 2021], which is the same discipline as the repository's "no speed without parity tier" rule.

### 2.8 Hardware-aware NAS and latency models

MnasNet [Tan et al. 2018] and ProxylessNAS [Cai et al. 2018] put measured or predicted latency into the search objective; FBNet uses a latency lookup table summing per-operator costs [Wu et al. 2018]; Once-for-All trains a supernet and specializes [Cai et al. 2019]; HAT does the same for transformers with a learned latency predictor [Wang et al. 2020b]; HW-NAS-Bench publishes measured latencies across devices [Li et al. 2021]; nn-Meter predicts latency at kernel level with fusion detection and reports most predictions within +/-10% on its devices [Zhang et al. 2021, MobiSys]. On microcontrollers, MCUNet co-designs architecture and scheduling under SRAM limits [Lin et al. 2020], MCUNetV2 adds patch-based inference to cut peak memory [Lin et al. 2021], on-device training under 256 KB follows [Lin et al. 2022], MicroNets report that latency on their MCUs is close to linear in operation count [Banbury et al. 2020], muNAS searches under MCU constraints [Liberis et al. 2020], and TFLite Micro documents interpreter and per-operator overhead [David et al. 2020]. The roofline model frames compute versus memory bounds [Williams et al. 2009].

*Transfers almost perfectly.* The 5A22 is the ideal case for a FBNet-style additive table: deterministic cycle counts, no cache or prediction, and the measured row-to-projection prediction already lands within -2.2% to +5.0%. Its non-additive terms are few and identifiable: data-dependent branches (overflow repair at 0.57% of MACs, attention cutoffs, zero-probability skips), page-crossing cycles, NMI/DMA/HDMA interference, and the live game factor. MCUNet's memory-first view transfers to WRAM (KV versus state) and to the 8 KiB low mirror that lookup tables need.

---

## 3. A calibrated cost model for the 5A22

### 3.1 Form

    clocks/token = sum over matrices m [ R_m * (C_m * c_w(k) + c_row(k)) + C_m * c_build(k) / share_m ]
                 + sum over element-wise ops e [ n_e * c_e ]
                 + mixer(pos)                       (attention: heads * keys * (c_key + 2 * head * c_lane) * s(pos); recurrent: d * c_rec)
                 + head: V * (d * c_w + c_row) + V * c_argmax
                 + c_token (embedding fetch, sampler, bookkeeping)
    live seconds = clocks/token * f_live(game) / 21,477,273

Here `k` is the kernel family (stock int8 chain, Design B, ternary group-3 lookup, 2-bit group-3, binary group-7), `share_m` is the number of matrices that reuse one table build (Q, K, V and the FFN gate/up share their normalized input), `s(pos)` is a measured attention sparsity factor, and `f_live` is the per-game live factor (1.25 measured for the receiver).

### 3.2 The ternary group-of-three kernel

Layout: codes for group `g` of a matrix are stored "group-major", one byte per (group, row) at `CODES_g + row`, page-aligned in FastROM; tables `TABLE_g` (27 little-endian words, entry `c` = `B_g + sum_j w_j(c) * x_{3g+j}` with `B_g = sum_j |x_{3g+j}|`) are page-aligned in the low 8 KiB WRAM mirror; the data bank is in $80-$BF so one DBR reaches both. M=16, X=8, Y = row index, unrolled over groups:

    ldx CODES_g,y    ; 3 fetch + 1 ROM data           FastROM 24, SlowROM 32
    adc TABLE_g,x    ; 3 fetch + 2 WRAM data          FastROM 34, SlowROM 40

| Variant | FastROM clocks per weight | SlowROM | Table bytes per input element | Source |
| --- | ---: | ---: | ---: | --- |
| ternary, group of 3 (27 entries) | 19.3 | 24.0 | 18 | [estimate] prototype B |
| ternary, group of 4 (81 entries) | 14.5 | 18.0 | 64 (page per group) | [estimate] |
| 2-bit, group of 3 (64 entries) | 19.3 | 24.0 | 43 (page-aligned) | [estimate] |
| binary, group of 7 (128 entries) | 8.3 | 10.3 | 37 (one page per group) | [estimate] |
| stock int8 compact chain, useful loop | 313 to 331 | 387 to 400 | n/a | [measured] |

Per row: about 130 FastROM clocks (`lda #`, `sec`, `sbc #`, indexed `sta`, `iny`, `cpy #`, `bne`), plus requantization by shift. Table build: about 1,200 FastROM clocks per input element for group-3 and 2,470 for group-4 [estimate]. Build cost amortizes over all rows that share an input. In a pre-norm block, Q, K and V share one normalized input (192 rows in Harbor-T) and the FFN up projection uses another (256 rows), so the build adds about 5 to 6 clocks per weight there. For the down projection (96 rows over a 256-wide input), it adds about 12.5 clocks per weight, so group-3 is the better choice there.

Carry discipline (checked in prototype C): with biased non-negative entries, `adc` never carries while `2 * sum|x| <= 65535`, which holds for every int8 vector of width up to 258 and for typical vectors well beyond. The first row needs one `clc`; later rows inherit carry clear from `cpy #R` with `Y < R`. Wider rows or extreme vectors need a once-per-vector check and a split. The simulation found 0 errors in all guarded rows (6,720 rows, widths 64 to 384, random and adversarial patterns) and 160 wrong rows out of 480 unguarded adversarial rows at widths 259 and 384, so the guard is necessary and sufficient in these tests.

Placement limits: the low mirror is shared with the stack, direct page and NMI state. Group-3 tables need 1,188 B at width 64, 2,322 B at 128, 4,644 B at 256 and 6,912 B at 384; group-4 page-aligned tables exceed 8 KiB at width 128. This is a hard architectural constraint: **maximum matrix input width is about 256 to 384 for group-3 tables**, which bounds the FFN hidden width feeding the down projection.

The kernel uses no multiplier, so it is Mode 7 safe and does not care about the shared scroll latch; an NMI must save A, X, Y, P, D and DBR but cannot corrupt the arithmetic. That relaxes the strict latch-ownership contract of the stock chain (D19).

### 3.3 Candidate designs under the model

Prototype section D, FastROM bus model times the measured 1.25 live factor. "opt" uses the cycle-table kernel estimates with lean element-wise costs; "pes" multiplies kernel costs by 2.4 (the historical inflation) and uses 3x to 7x heavier element-wise and attention constants. All custom rows are **[estimate], no parity**. The stock row is T1/T2 parity, bus model, scaled by the measured live factor.

| Design | Weights | State in WRAM | Live tok/s at pos 8 (opt .. pes) | Live tok/s at pos 255 (opt .. pes) |
| --- | ---: | ---: | ---: | ---: |
| stock shape (d64 L5 ff172 GLU, 8q/4kv h8), ternary, static scales | 259,328 | 81,920 B KV | 1.83 .. 0.70 | 0.53 .. 0.17 |
| Harbor-T: d96 L4 ff256 ReLU^2, 2q/1kv h48, window 60 + 4 sinks | 356,352 | 24,576 B KV | 1.46 .. 0.58 | 1.01 .. 0.39 |
| Lantern-R: d128 L4 ff384 minGRU | 655,360 | 1,024 B | 0.93 .. 0.37 | 0.93 .. 0.37 |
| Lantern-R small: d96 L4 ff256 minGRU, V=384 | 344,064 | 768 B | 1.60 .. 0.63 | 1.60 .. 0.63 |
| Deep-thin: d64 L8 ff192 minGRU | 327,680 | 1,024 B | 1.43 .. 0.56 | 1.43 .. 0.56 |
| stories260K int8, measured x 1.25 | 259,328 | 87,040 B KV | 0.098 | 0.029 |

Reading the table honestly:

- Even the pessimistic column is 4x to 20x faster than stock, because three effects multiply: lookup kernels (about 6x to 16x per weight), static scales (removing most of the 5,466 clocks per row and much of the 45% non-loop time), and attention with wide heads and a short window (or none).
- The ranking among custom designs is not robust to the unknown constants. Attention designs are most sensitive to `c_key` and `c_lane`, which have never been measured for a static-scale int8 head. That is why H1 (finish the cost model) ranks first.
- ROM is trivially small for all of them: 0.33M to 0.66M ternary weights need 110 KB to 220 KB as group-3 code bytes. A 2 MiB board leaves well over 1.5 MiB for lookup memory, line banks, art and audio.
- These estimates exclude display and game logic beyond the measured receiver factor; other games will differ.

### 3.4 How to finish calibrating it from repository receipts

1. **Per-element kernels.** Add isolated, T0-exact row-cost style receipts (same harness as `mac-check --row-costs`) for RMSNorm, activation quantization, residual add, SwiGLU, ReLU^2, rotary pairs and the 512-logit argmax, each at two widths, both mappings, both cores, two reset delays.
2. **Attention decomposition.** Run the stock head at 1, 2, 4, 8, 16 and 64 keys with the cutoff on and off, and record the count of zero-probability skips per position. Fit `c_key`, `c_lane` and a skip discount. This explains the nonlinearity in Section 1.2.
3. **Held-out validation, decided in advance.** Predict whole-token bus clocks at positions 1, 50 and 255 and the live receiver phases from per-kernel receipts only, then compare. Pass if every prediction is within 15% (bus) and 20% (live). The prototype's row-to-projection check (-2.2% to +5.0%) is the first instance.
4. **New kernels enter the model only after a receipt.** Each new kernel family gets its own isolated receipt before any design decision depends on it.

---

## 4. Open research questions specific to this platform

Q1. **Where do the 45% of non-loop clocks go at position 1?** The split among per-row 32-bit rescale, normalization, staging, rotary arithmetic and attention setup is unmeasured. It decides whether static power-of-two scales alone (without changing weights) recover a 1.5x to 2x speedup on the stock shape.

Q2. **What does one attention key cost when scales are static?** The stock 36K to 74K clocks per (head, key) is dominated by block-float bookkeeping that a co-designed model need not have. The estimate for a static int8 head (400 to 3,000 fixed plus 120 to 300 per lane product) is unmeasured, and it decides between attention and recurrence.

Q3. **Does a lookup kernel coexist with everything else in the low 8 KiB WRAM mirror** (stack, direct page, NMI shadow, joypad state, DMA staging) at the widths a useful model needs? Section 3.2 says 256 to 384 inputs is the ceiling for group-3 tables.

Q4. **What activation precision is necessary at 10^5 to 10^6 parameters?** BitNet uses 8-bit per-token absmax; BitNet a4.8 and elya-snes use 4 bits. Static per-tensor scales are cheaper than per-token absmax by roughly 40 clocks per element [estimate] but may clip. Nobody has measured this tradeoff at our scale.

Q5. **How much width does ternary need at our scale, and does over-training hurt it?** Nielsen and Schneider-Kamp suggest about 2x width; Ouyang et al. suggest more tokens per parameter makes low-bit worse for PTQ. Our models will sit at 50 to 100 tokens per parameter.

Q6. **Recurrent state or windowed KV for game dialogue?** Recurrence gives constant latency and SRAM-resumable state but weak associative recall (Zoology). Is a single short-window attention layer enough to restore recall of names and facts introduced 100+ tokens earlier?

Q7. **Is ROM-resident lookup memory useful when training data is only tens of millions of tokens?** All positive results are at 100M+ parameters and billions of tokens.

Q8. **Which output vocabulary and head precision maximize displayed bytes per second at fixed quality?** The head is `V x d` per token; the display consumes bytes. Hierarchical or class-factored softmax [Goodman 2001; Grave et al. 2016] cuts sampling cost but changes the model; low-bit heads are known to be sensitive.

Q9. **Does any language-modeling metric predict usefulness in a game?** The repository has already seen BPB and loss improve while paired facts stay at 0. What are the right sealed, family-split tests, and how do they relate to player judgments?

Q10. **What latency do players accept, and where?** The receiver's "radio" framing tolerates seconds; a shop keeper does not. Time to first useful fragment, characters per second and cancel latency need human data, not assumptions.

Q11. **How do emulator receipts relate to a real console?** No hardware run exists. The live factor, refresh and any emulator inaccuracy in DMA or HDMA timing are untested on a real 5A22.

Q12. **How far can one laptop CPU go under the Rust-only, two-crate rule?** A batched, multithreaded, resumable QAT trainer is a prerequisite for every model hypothesis, and its throughput bounds the size of every sweep.

Q13. **Does adaptive computation pay off more on a serial CPU?** On a GPU, early exit [Schuster et al. 2022] saves little wall time because of batching; on the 5A22, every skipped layer is saved in full. Speculative decoding [Leviathan et al. 2022] mostly does not transfer (no parallel verification), except that a lookup kernel can verify k drafted tokens by reading each code byte once and doing k table additions (24 + 34k instead of 58k clocks per group) [estimate]. These are later questions.

---

## 5. Hypotheses and falsifiable experiments

Conventions for all experiments:

- **Primary corpus metric:** bits per original UTF-8 byte on the existing 300-excerpt TinyStories validation fixture (141,668 B; 296 complete excerpts within 256 positions), computed on the **host integer reference that the cartridge must match bit for bit**, not the float model. Report float too, plus top-1 agreement and mean KL between float and integer.
- **Game-domain sets (to be built in R3):** an authored corpus split by scenario family, never by line, with a sealed test set of at least 60 families and 20,000 bytes; at least 60 paired-fact families (two prompts differing in one fact, two answers); a long-range recall probe set (see H4). Sealed sets are scored once per promotion decision and logged with SHA-256.
- **Statistics:** paired bootstrap over excerpts or families (10,000 resamples) for BPB differences; Wilson intervals for pass rates; exact McNemar for paired pass/fail comparisons; 3 seeds per arm unless stated, reporting mean and seed range. Thresholds below are fixed before running.
- **Compute planning:** training FLOPs = 6 x N x D. Planning throughput 3 GFLOP/s effective for a batched multithreaded Rust trainer on the Ryzen 7 7840U (range 1 to 8; the existing single-threaded trainer measured about 0.74, naive GEMM 3.7 to 12.8). 1 CPU-hour at 3 GFLOP/s is 1.08 x 10^13 FLOPs. QAT overhead x1.3. At tok512, 30M tokens is about 64 MB of text.

### H1. An additive kernel-level cost model predicts whole tokens within 15%

- **Claim.** A model of the Section 3.1 form, fitted only on isolated per-kernel receipts, predicts held-out whole-token bus-model clocks within +/-15% and live-game fields within +/-20%.
- **Baseline.** The current planning figures in `docs/math.md` section 4, which are 3x to 5x optimistic against measurement.
- **Held-out set.** Stock whole tokens at positions 1, 50 and 255 (bus model, both cutoffs settings), the radio-phases live receipts, and the first custom-kernel matrix (from H2) at two widths. 2 mappings x 2 cores x 2 reset delays where applicable.
- **Metric.** Relative error per held-out measurement; maximum over the set.
- **Decision.** Accept if max error <= 15% (bus) and <= 20% (live). If any exceeds, add exactly one term (for example the attention skip fraction), refit on training receipts only, and re-test on a fresh held-out measurement; do not re-use the failed one.
- **Compute.** Minutes of emulation per receipt; about 2 to 4 days of harness work. No training.
- **Already observed.** Row receipts predicted full Wq and W2 projections at -2.2% to +5.0% (n=2).

### H2. A ternary group-of-three lookup matvec runs at 40 clocks per weight or less on FastROM

- **Claim.** The Section 3.2 kernel achieves a prepared useful loop of at most 40 FastROM and 50 SlowROM master clocks per weight (estimate 19.3 and 24.0), with T0 bit-exact results, and a table build of at most 3,000 FastROM clocks per input element (estimate 1,200).
- **Baseline.** Stock compact chain useful loop: 313 to 331 FastROM, 387 to 400 SlowROM clocks per MAC [measured].
- **Test set.** Widths 64, 96, 128, 192, 256; 64 and 256 rows; inputs: a real activation vector from a trained ternary candidate (or BOS-like synthetic), all +127, alternating +/-127, and a guard-violating vector to prove the split path; weights random, all +1, and sign-matched adversarial. Both mappings, Mesen-S and Snes9x, reset delays 1 and 73, plus an NMI that fires mid-row and modifies only registers it restores.
- **Metric.** Master clocks per weight (H/V latch, same decoder rules as `mac-check --row-costs`), exact signed results.
- **Decision.** Accept if <= 40 FastROM clocks per weight with 0 mismatches. 40 to 80: continue but recompute every design in Section 3.3 with the measured constant. Above 80 (under 4x better than int8): stop the ternary track and revisit Design B int8 with static scales.
- **Compute.** Negligible; 2 to 4 days of 65816 and harness work.

### H3. Ternary QAT at 10^5 to 10^6 parameters needs at most 2x width to match float

- **Claim.** Training from scratch with absmean ternary weights, 8-bit activations, STE and identical data and token budget, a ternary model with 2x the weights of a float model, T(2N), reaches held-out integer BPB no worse than the float model F(N) plus 0.01.
- **Arms.** Same architecture family (start with Lantern-R or the stock shape; one family only), N in {0.13M, 0.26M}, formats {float with int8 PTQ, ternary QAT}; T at 2N means doubling FFN width and model width as in Nielsen and Schneider-Kamp. 2 seeds for screening, 3 for the decisive pair.
- **Baseline.** F(N) trained identically; stories260K's 0.8240 integer BPB is reported as an external anchor only (different data order and budget, so not causal).
- **Held-out.** 300-excerpt fixture (integer path) plus the game-domain sealed text once R3 exists.
- **Metric.** Paired-bootstrap 95% CI of BPB(T, 2N) minus BPB(F, N) over excerpts.
- **Decision.** Accept if the CI upper bound <= +0.01. Reject if the CI lower bound > +0.03 (ternary then needs more than 2x width; re-run H3 at 3x before abandoning). Secondary: repeat one pair at D = 10M and 30M tokens to test whether the gap grows with tokens per parameter (Ouyang et al.); flag if it grows by more than 0.01.
- **Compute.** Screening: 8 runs at D = 10M tokens, average N about 0.3M: 6 x 0.3M x 10M x 1.3 = 2.3 x 10^13 FLOPs, about 2.2 h each, about 18 CPU-hours. Decisive pair plus the 30M-token check: about 20 more CPU-hours.

### H4. A recurrent mixer matches windowed attention on BPB but loses on long-range recall; one attention layer fixes recall

- **Claim.** At equal predicted live latency at position 128 (within 10% under the H1 model), (a) a minGRU model scores within 0.02 BPB of a window-60-plus-4-sink attention model on the fixture; (b) it scores at least 15 points lower on a long-range recall probe; (c) a hybrid replacing one minGRU layer with that attention layer closes at least half of the recall gap at under 25% extra latency.
- **Recall probe.** 500 items generated from held-out templates: an entity or fact introduced before position 32, distractor text, then a cue after position 128 whose correct continuation is the entity. Metric: whether the correct entity's first token ranks first among the entity set (closed-set accuracy), integer path. Templates for training-time data and for the probe are disjoint.
- **Baseline.** The windowed attention model.
- **Decision.** If (a) holds and the recall gap is under 10 points, choose pure recurrence (constant latency, SRAM-resumable state). If (a) and (b) hold and (c) holds, choose the hybrid. If (a) fails (recurrent worse by more than 0.02 BPB), choose attention.
- **Statistics.** Paired bootstrap for BPB; for recall, 500 items give a standard error of about 2.2 points at 50% accuracy, so a 15-point gap is far outside noise; 3 seeds per arm.
- **Compute.** 3 arms x 3 seeds at N about 0.35M, D = 20M: 6 x 0.35M x 20M x 1.3 = 5.5 x 10^13 FLOPs, about 5 h each, about 45 CPU-hours. Screen first at D = 5M (about 12 CPU-hours).

### H5. Logit distillation from tiny1m improves a ternary student by at least 0.015 BPB

- **Claim.** With identical student, data and token budget, the loss `alpha * CE + (1 - alpha) * tau^2 * KL(teacher_tau || student_tau)` with teacher tiny1m (same tok512, MIT, 0.678 BPB), alpha = 0.5 and tau in {1, 2} chosen on a development split, lowers student integer BPB by at least 0.015 versus CE alone. A secondary on-policy arm (GKD-style, student samples scored by the teacher, reverse KL as in MiniLLM) lowers teacher-scored NLL per byte of student greedy continuations on the 20-prompt sampler protocol (`eval --samplers`) by at least 5% relative, without raising repeated-trigram rate.
- **Baseline.** Same student trained with CE only (from H3 or H4 winner).
- **Held-out.** Fixture BPB (integer); the 20 sampler prompts for generation metrics; the game sealed text.
- **Decision.** Accept offline KD if the paired-bootstrap CI lower bound of the improvement is >= 0.005 and the point estimate >= 0.015. Accept on-policy KD only if it beats offline KD on the generation metric with no fixture BPB regression larger than 0.005.
- **Teacher cost.** tiny1m forward over 20M tokens is a few CPU-hours [estimate]; store top-32 logits (about 2.5 GB in scratch, never committed).
- **Compute.** 2 arms x 3 seeds x about 5 h, plus about 3 h teacher pass: about 33 CPU-hours. On-policy arm adds sampling every few hundred steps, about +50%.

### H6. A smaller domain output vocabulary with a low-bit head maximizes displayed bytes per second

- **Claim.** For game text, an output vocabulary of 256 to 384 domain BPE pieces with a ternary or 2-bit tied head gives at least 15% more predicted displayed bytes per second than tok512 with an int8 head, at a held-out BPB within 0.02.
- **Arms.** Vocabularies of 128, 256, 384, 512, 768 trained on the game training families plus TinyStories; head precision {int8, 2-bit, ternary} at the best vocabulary.
- **Metric.** Bytes per token on sealed game text (cheap, no training) times predicted tokens per second from the H1 model; BPB from proxy-scale models (N = 0.1M, D = 5M, 2 seeds).
- **Baseline.** tok512 with int8 head at the same backbone.
- **Decision.** Adopt the arm with the highest bytes per second among those whose BPB CI overlaps the best arm within 0.02; adopt a low-bit head only if its BPB cost is <= 0.02.
- **Compute.** Tokenizer fits and bytes-per-token: minutes. Proxy models: 5 vocabularies x 2 seeds plus 2 head arms x 2 seeds = 14 runs x about 20 min = about 5 CPU-hours.

### H7. Hashed n-gram input memory in ROM lowers BPB by at least 0.02 at under 2% latency

- **Claim.** Adding to the winning backbone a hashed bigram plus trigram input embedding table (K in {4,096; 16,384} rows x d int8, 0.4 to 1.6 MB ROM, summed into the first residual) lowers integer BPB by at least 0.02 on the fixture and the game text, while the H1 model predicts at most 2% more clocks per token.
- **Baseline.** Same backbone, same tokens, no memory table.
- **Decision.** Accept if CI lower bound of improvement >= 0.01 and point estimate >= 0.02 on both sets. Reject if improvement < 0.01 (within plausible seed noise). Also report per-frequency-bucket loss to detect undertrained rows.
- **Compute.** 3 arms (none, 4K, 16K) x 2 seeds x about 5.5 h = about 33 CPU-hours (sparse embedding updates add about 10%).

### H8. For fact-conditioned replies, retrieve-and-rerank beats generation by a wide margin

- **Claim.** On a sealed set of 60 paired-fact families, a pipeline that scores an authored bank of at most 256 lines with a small ternary scorer conditioned on a state card passes at least 90% of families (both directions correct), while free generation by the best custom LM passes at most 25% and the stock model's 0/8 harbor result does not improve. A hybrid in which the LM fills one slot inside an authored frame passes at least 80%.
- **Chance.** Two-way choice in both directions passes by chance with probability 0.25.
- **Metric and statistics.** Family pass rate with Wilson 95% intervals; McNemar exact test between pipeline arms on the same families. With 60 families, an observed 54/60 gives a Wilson interval of about [0.80, 0.95].
- **Decision.** Accept the pipeline for game use if the Wilson lower bound >= 0.75 and predicted live latency <= 1 s under the H1 model. Promote any generative arm for fact-bearing lines only if its lower bound also clears 0.75.
- **Human evaluation (secondary, gating a cartridge default).** Blinded pairwise preference between the chosen pipeline and the authored-only control in the actual game, ACUTE-Eval style. To detect 60% versus 50% preference at alpha 0.05 two-sided with 80% power needs about 194 judgments (for example 12 players x 16 pairs). Players report also whether the line was correct for the scene.
- **Compute.** Scorer training at N under 0.1M: under 2 CPU-hours per seed. Authoring the families is the real cost.

---

## 6. Ranked roadmap

Ranking by value of information per unit cost, respecting dependencies. CPU-hours assume 3 GFLOP/s effective.

| Rank | Step | Depends on | Cost | Unblocks |
| ---: | --- | --- | --- | --- |
| 1 | **Finish the cost model (H1):** per-element receipts, attention decomposition with skip counts, held-out whole-token check | none | 2 to 4 days, no training | every architecture decision; fixes `docs/math.md` sec. 4 optimism |
| 2 | **Ternary lookup kernel bench (H2)** in the `mac-check --row-costs` style, including the guard and NMI cases | 1 (harness) | 2 to 4 days | go/no-go for the ternary track |
| 3 | **Evaluation infrastructure:** family-split game corpus, 60 sealed paired-fact families, recall probe generator, bytes-per-second metric, paired bootstrap, seed-variance measurement at proxy scale | none | 1 to 2 weeks of authoring | H3 to H8 decisions; prevents another 0/4 surprise |
| 4 | **Trainer v2:** batched, multithreaded f32 with QAT hooks, KD loss, resumable state, gradient checks extended from `student-gradient` | none | 1 to 2 weeks | all training hypotheses; sets real CPU-hours |
| 5 | **H6 tokenizer half** (bytes per token by vocabulary on sealed game text) | 3 | hours | vocabulary for everything after |
| 6 | **H3 ternary width at proxy scale** | 2 (go), 4 | about 18 CPU-h screen, 20 decisive | weight format |
| 7 | **H4 mixer** (recurrent, attention, hybrid) with recall probe | 1, 3, 4, 6 | 12 CPU-h screen, 45 decisive | model family |
| 8 | **H8 grounded dialogue pipeline and human eval** | 3; scorer can use any backbone | days of authoring plus about 2 CPU-h | the first game-useful default; independent of 6 and 7 |
| 9 | **H5 distillation from tiny1m** | 4, 7 | about 33 CPU-h | quality per parameter |
| 10 | **H6 head precision and H7 ROM memory** | 7 | about 5 plus 33 CPU-h | quality at near-zero compute |
| 11 | **Integrate the winner:** host integer reference, native forward pass, T1/T2 parity on both cores and mappings, `docs/math.md` formats and bounds, live game factor re-measured | all above | weeks | promotion against stories260K under the documented evals |

Step 8 is ranked above the training hypotheses' tail because it is the only path the repository's evidence currently supports for fact-bearing game text, and it does not wait on the ternary decision.

---

## 7. Risks and threats to validity

**Construct validity.**
- TinyStories BPB measures fluency in one synthetic register. It already failed to predict fact choice in this repository. Every promotion requires a game-domain sealed result.
- Paired-fact families test a two-way choice, not open dialogue quality. A pipeline can pass them while sounding wooden; the human preference study covers that.
- "Displayed bytes per second" ignores whether the bytes are useful. Pair it with correctness.

**Internal validity.**
- Seed variance at 10^5 parameters is unmeasured. If seed standard deviation of BPB exceeds about 0.005, the 0.01 to 0.02 thresholds above are too tight and must be widened before running, not after. Measure it first (roadmap step 3).
- Float-trained, integer-deployed: all metrics must come from the integer reference that the cartridge matches. A float-only improvement can vanish after quantization (the stock model loses 0.0063 BPB float to integer).
- Data-dependent cost: attention cutoffs, zero-probability skips and overflow repairs make latency depend on activations. Calibrate the cost model on realistic trained activations, not synthetic rows.
- Comparisons against stories260K mix data, budget, tokenizer and architecture; treat it as an external anchor, not a controlled baseline.

**External validity.**
- No real-hardware measurement exists. Emulators agree with each other on these receipts but share documentation lineage. The live factor and any DMA/HDMA timing could differ on a console.
- The live factor of 1.25 is for one game loop. Other games, with heavier NMI or HDMA work, will be slower.
- Literature results on ternary parity, recurrent recall, MoE and lookup memory come from models 100x to 10,000x larger. Their direction is informative; their magnitudes are not.

**Statistical conclusion validity.**
- Small sealed sets get reused. Log every sealed-set evaluation with digest and date; after about five promotion decisions, author a fresh sealed set.
- Many hypotheses, many arms: report all arms, including failures, and treat any result found by post-hoc slicing as exploratory.
- Human evaluation: few players, learning effects, the experimenter's own preferences. Blind, counterbalance order, pre-register the question wording.

**Engineering and project risks.**
- **Estimate optimism.** The project's own estimates were 2.3x to 5x optimistic. Every custom speed number in this report is an estimate; no design should be chosen on estimates alone (H1, H2 first).
- **Low-mirror pressure.** Lookup tables compete with stack, direct page and NMI state in 8 KiB. A model whose widest matrix input exceeds about 256 to 384 needs a split table scheme.
- **Rules.** Host code is Rust with two crates; this rules out off-the-shelf training stacks and large-teacher runtimes. *Update (Dec 2026): the owner approved Burn and CubeCL as optional, feature-gated training backends (D21); the default build keeps two crates.* Weights are never committed. Math format changes need `docs/math.md` updates in the same change. Models from the lab must stay separately identified from published checkpoints (PRINCIPLES non-goals). D4 states a custom ternary model is a separately named track; any cartridge default switch needs the documented evals.
- **Licensing and data rights.** TinyStories is CDLA-Sharing-1.0; tiny1m is MIT; any synthetic data from larger models must be checked for license clauses on training other models. Authored game text should carry a rights manifest.
- **Goodhart on cycles.** Optimizing tokens per second can trade away coherence. Every speed result stays paired with its quality result and parity tier, per AGENTS.md.

---

## 8. Bibliography

All arXiv identifiers below were resolved through the arXiv API on Dec 11, 2026 and their titles matched. ACL Anthology links returned HTTP 200. The two ACM DOIs are correct identifiers; the ACM site refuses automated fetches (HTTP 403), so they were not machine-checked.

**Quantization, low-bit and multiplication-free**
- Bengio, Leonard, Courville (2013). Estimating or Propagating Gradients Through Stochastic Neurons for Conditional Computation. https://arxiv.org/abs/1308.3432
- Blalock, Guttag (2021). Multiplying Matrices Without Multiplying. ICML. https://arxiv.org/abs/2106.10860
- Chen et al. (2019). AdderNet: Do We Really Need Multiplications in Deep Learning? CVPR 2020. https://arxiv.org/abs/1912.13200
- Choi et al. (2018). PACT: Parameterized Clipping Activation for Quantized Neural Networks. https://arxiv.org/abs/1805.06085
- Courbariaux, Bengio, David (2015). BinaryConnect. NeurIPS. https://arxiv.org/abs/1511.00363
- Courbariaux, Hubara et al. (2016). Binarized Neural Networks. https://arxiv.org/abs/1602.02830
- Drumond et al. (2018). Training DNNs with Hybrid Block Floating Point. NeurIPS. https://arxiv.org/abs/1804.01526
- Elhoushi et al. (2019). DeepShift: Towards Multiplication-Less Neural Networks. https://arxiv.org/abs/1905.13298
- Esser et al. (2019). Learned Step Size Quantization. ICLR 2020. https://arxiv.org/abs/1902.08153
- Jacob et al. (2018). Quantization and Training of Neural Networks for Efficient Integer-Arithmetic-Only Inference. CVPR. https://arxiv.org/abs/1712.05877
- Kaushal et al. (2024). Spectra: Surprising Effectiveness of Pretraining Ternary Language Models at Scale. ICLR 2025. https://arxiv.org/abs/2407.12327
- Kim et al. (2021). I-BERT: Integer-only BERT Quantization. ICML. https://arxiv.org/abs/2101.01321
- Koster et al. (2017). Flexpoint: An Adaptive Numerical Format for Efficient Training of Deep Neural Networks. NeurIPS. https://arxiv.org/abs/1711.02213
- Kumar et al. (2024). Scaling Laws for Precision. ICLR 2025. https://arxiv.org/abs/2411.04330
- Li, Zhang, Liu (2016). Ternary Weight Networks. https://arxiv.org/abs/1605.04711
- Liu et al. (2023). LLM-QAT: Data-Free Quantization Aware Training for Large Language Models. https://arxiv.org/abs/2305.17888
- Liu et al. (2025). ParetoQ: Improving Scaling Laws in Extremely Low-bit LLM Quantization. https://arxiv.org/abs/2502.02631
- Ma et al. (2024). The Era of 1-bit LLMs: All Large Language Models are in 1.58 Bits. https://arxiv.org/abs/2402.17764
- Ma et al. (2025). BitNet b1.58 2B4T Technical Report. https://arxiv.org/abs/2504.12285
- Nielsen, Schneider-Kamp (2024). BitNet b1.58 Reloaded: State-of-the-art Performance Also on Smaller Networks. https://arxiv.org/abs/2407.09527
- Ouyang et al. (2024). Low-Bit Quantization Favors Undertrained LLMs. https://arxiv.org/abs/2411.17691
- Park et al. (2022). LUT-GEMM: Quantized Matrix Multiplication based on LUTs. ICLR 2024. https://arxiv.org/abs/2206.09557
- Rastegari et al. (2016). XNOR-Net. ECCV. https://arxiv.org/abs/1603.05279
- Rouhani et al. (2023). Microscaling Data Formats for Deep Learning. https://arxiv.org/abs/2310.10537
- Tang et al. (2023). LUT-NN: Empower Efficient Neural Network Inference with Centroid Learning and Table Lookup. MobiCom. https://arxiv.org/abs/2302.03213
- Wang et al. (2023). BitNet: Scaling 1-bit Transformers for Large Language Models. https://arxiv.org/abs/2310.11453
- Wang et al. (2024). BitNet a4.8: 4-bit Activations for 1-bit LLMs. https://arxiv.org/abs/2411.04965
- Wang et al. (2024b). 1-bit AI Infra: Part 1.1, Fast and Lossless BitNet b1.58 Inference on CPUs. https://arxiv.org/abs/2410.16144 (code: https://github.com/microsoft/BitNet)
- Wei et al. (2024). T-MAC: CPU Renaissance via Table Lookup for Low-Bit LLM Deployment on Edge. EuroSys 2025. https://arxiv.org/abs/2407.00088 (code: https://github.com/microsoft/T-MAC)
- Yin et al. (2019). Understanding Straight-Through Estimator in Training Activation Quantized Neural Nets. ICLR. https://arxiv.org/abs/1903.05662
- You et al. (2020). ShiftAddNet: A Hardware-Inspired Deep Network. NeurIPS. https://arxiv.org/abs/2010.12785
- You et al. (2024). ShiftAddLLM. NeurIPS. https://arxiv.org/abs/2406.05981
- Zhang et al. (2020). TernaryBERT: Distillation-aware Ultra-low Bit BERT. EMNLP. https://arxiv.org/abs/2009.12812
- Wang, Jiacheng et al. (2025). SLMQuant: Benchmarking Small Language Model Quantization for Practical Deployment. https://arxiv.org/abs/2511.13023
- Zhu et al. (2016). Trained Ternary Quantization. ICLR 2017. https://arxiv.org/abs/1612.01064
- Zhu et al. (2024). Scalable MatMul-free Language Modeling. https://arxiv.org/abs/2406.02528

**Small models, scaling, tokenizers, memory**
- Berges et al. (2024). Memory Layers at Scale. https://arxiv.org/abs/2412.09764
- Cheng et al. (2026). Conditional Memory via Scalable Lookup: A New Axis of Sparsity for Large Language Models (Engram). https://arxiv.org/abs/2601.07372
- Dagan et al. (2024). Getting the most out of your tokenizer for pre-training and domain adaptation. ICML. https://arxiv.org/abs/2402.01035
- Eldan, Li (2023). TinyStories: How Small Can Language Models Be and Still Speak Coherent English? https://arxiv.org/abs/2305.07759 (data: https://huggingface.co/datasets/roneneldan/TinyStories)
- Goodman (2001). Classes for Fast Maximum Entropy Training. ICASSP. https://arxiv.org/abs/cs/0108006
- Grave et al. (2016). Efficient softmax approximation for GPUs. ICML 2017. https://arxiv.org/abs/1609.04309
- Hillier et al. (2024). Super Tiny Language Models. https://arxiv.org/abs/2405.14159
- Hoffmann et al. (2022). Training Compute-Optimal Large Language Models. NeurIPS. https://arxiv.org/abs/2203.15556
- Hu et al. (2024). MiniCPM: Unveiling the Potential of Small Language Models with Scalable Training Strategies. https://arxiv.org/abs/2404.06395
- Huang et al. (2025). Over-Tokenized Transformer: Vocabulary is Generally Worth Scaling. ICML. https://arxiv.org/abs/2501.16975
- Inan, Khosravi, Socher (2016). Tying Word Vectors and Word Classifiers. ICLR 2017. https://arxiv.org/abs/1611.01462
- Kaplan et al. (2020). Scaling Laws for Neural Language Models. https://arxiv.org/abs/2001.08361
- Kudo (2018). Subword Regularization. ACL. https://arxiv.org/abs/1804.10959
- Kudo, Richardson (2018). SentencePiece. EMNLP demo. https://arxiv.org/abs/1808.06226
- Lample et al. (2019). Large Memory Layers with Product Keys. NeurIPS. https://arxiv.org/abs/1907.05242
- Lan et al. (2019). ALBERT. ICLR 2020. https://arxiv.org/abs/1909.11942
- Levine et al. (2020). The Depth-to-Width Interplay in Self-Attention. NeurIPS. https://arxiv.org/abs/2006.12467
- Liu et al. (2024). MobileLLM: Optimizing Sub-billion Parameter Language Models for On-Device Use Cases. ICML. https://arxiv.org/abs/2402.14905
- Liu et al. (2024b). Infini-gram: Scaling Unbounded n-gram Language Models to a Trillion Tokens. COLM. https://arxiv.org/abs/2401.17377
- Press, Wolf (2016). Using the Output Embedding to Improve Language Models. EACL 2017. https://arxiv.org/abs/1608.05859
- Sardana et al. (2023). Beyond Chinchilla-Optimal: Accounting for Inference in Language Model Scaling Laws. ICML 2024. https://arxiv.org/abs/2401.00448
- Schmidt et al. (2024). Tokenization Is More Than Compression. EMNLP. https://arxiv.org/abs/2402.18376
- Sennrich, Haddow, Birch (2015). Neural Machine Translation of Rare Words with Subword Units. ACL 2016. https://arxiv.org/abs/1508.07909
- Shi et al. (2019). Compositional Embeddings Using Complementary Partitions. KDD 2020. https://arxiv.org/abs/1909.02107
- Svenstrup et al. (2017). Hash Embeddings for Efficient Word Representations. NeurIPS. https://arxiv.org/abs/1709.03933
- Tao et al. (2024). Scaling Laws with Vocabulary: Larger Models Deserve Larger Vocabularies. NeurIPS. https://arxiv.org/abs/2407.13623
- Xue et al. (2021). ByT5: Towards a token-free future with pre-trained byte-to-byte models. TACL 2022. https://arxiv.org/abs/2105.13626
- Yu et al. (2025). Scaling Embedding Layers in Language Models. https://arxiv.org/abs/2502.01637

**Sequence mixers and attention variants**
- Arora et al. (2023). Zoology: Measuring and Improving Recall in Efficient Language Models. ICLR 2024. https://arxiv.org/abs/2312.04927
- Arora et al. (2024). Simple linear attention language models balance the recall-throughput tradeoff (Based). ICML. https://arxiv.org/abs/2402.18668
- Beltagy, Peters, Cohan (2020). Longformer: The Long-Document Transformer. https://arxiv.org/abs/2004.05150
- Dao, Gu (2024). Transformers are SSMs (Mamba-2). ICML. https://arxiv.org/abs/2405.21060
- Feng et al. (2024). Were RNNs All We Needed? https://arxiv.org/abs/2410.01201
- Gu, Goel, Re (2021). Efficiently Modeling Long Sequences with Structured State Spaces (S4). ICLR 2022. https://arxiv.org/abs/2111.00396
- Gu, Dao (2023). Mamba: Linear-Time Sequence Modeling with Selective State Spaces. https://arxiv.org/abs/2312.00752
- Katharopoulos et al. (2020). Transformers are RNNs: Fast Autoregressive Transformers with Linear Attention. ICML. https://arxiv.org/abs/2006.16236
- Peng et al. (2023). RWKV: Reinventing RNNs for the Transformer Era. EMNLP Findings. https://arxiv.org/abs/2305.13048
- Peng et al. (2024). Eagle and Finch: RWKV with Matrix-Valued States and Dynamic Recurrence. https://arxiv.org/abs/2404.05892
- Peng et al. (2025). RWKV-7 "Goose" with Expressive Dynamic State Evolution. https://arxiv.org/abs/2503.14456
- Poli et al. (2023). Hyena Hierarchy: Towards Larger Convolutional Language Models. ICML. https://arxiv.org/abs/2302.10866
- Sun et al. (2023). Retentive Network: A Successor to Transformer for Large Language Models. https://arxiv.org/abs/2307.08621
- Xiao et al. (2023). Efficient Streaming Language Models with Attention Sinks. ICLR 2024. https://arxiv.org/abs/2309.17453 (proceedings: https://proceedings.iclr.cc/paper_files/paper/2024/hash/5e5fd18f863cbe6d8ae392a93fd271c9-Abstract-Conference.html)
- Yang et al. (2023). Gated Linear Attention Transformers with Hardware-Efficient Training. ICML 2024. https://arxiv.org/abs/2312.06635

**Mixture of experts, adaptive compute, decoding**
- Clark et al. (2022). Unified Scaling Laws for Routed Language Models. ICML. https://arxiv.org/abs/2202.01169
- Fedus, Zoph, Shazeer (2021). Switch Transformers. JMLR. https://arxiv.org/abs/2101.03961
- Krajewski et al. (2024). Scaling Laws for Fine-Grained Mixture of Experts. ICML. https://arxiv.org/abs/2402.07871
- Leviathan, Kalman, Matias (2022). Fast Inference from Transformers via Speculative Decoding. ICML 2023. https://arxiv.org/abs/2211.17192
- Schuster et al. (2022). Confident Adaptive Language Modeling. NeurIPS. https://arxiv.org/abs/2207.07061
- Shazeer et al. (2017). Outrageously Large Neural Networks: The Sparsely-Gated Mixture-of-Experts Layer. ICLR. https://arxiv.org/abs/1701.06538

**Retrieval**
- Borgeaud et al. (2021). Improving language models by retrieving from trillions of tokens (RETRO). ICML 2022. https://arxiv.org/abs/2112.04426
- Guu et al. (2020). REALM: Retrieval-Augmented Language Model Pre-Training. ICML. https://arxiv.org/abs/2002.08909
- Karpukhin et al. (2020). Dense Passage Retrieval for Open-Domain Question Answering. EMNLP. https://arxiv.org/abs/2004.04906
- Khandelwal et al. (2019). Generalization through Memorization: Nearest Neighbor Language Models. ICLR 2020. https://arxiv.org/abs/1911.00172
- Khattab, Zaharia (2020). ColBERT. SIGIR. https://arxiv.org/abs/2004.12832
- Lewis et al. (2020). Retrieval-Augmented Generation for Knowledge-Intensive NLP Tasks. NeurIPS. https://arxiv.org/abs/2005.11401

**Distillation and data synthesis**
- Agarwal et al. (2023). On-Policy Distillation of Language Models: Learning from Self-Generated Mistakes (GKD). ICLR 2024. https://arxiv.org/abs/2306.13649
- Beyer et al. (2021). Knowledge distillation: A good teacher is patient and consistent. CVPR 2022. https://arxiv.org/abs/2106.05237
- Cho, Hariharan (2019). On the Efficacy of Knowledge Distillation. ICCV. https://arxiv.org/abs/1910.01348
- Furlanello et al. (2018). Born Again Neural Networks. ICML. https://arxiv.org/abs/1805.04770
- Gu et al. (2023). MiniLLM: On-Policy Distillation of Large Language Models (reverse KL). ICLR 2024. https://arxiv.org/abs/2306.08543
- Gunasekar et al. (2023). Textbooks Are All You Need. https://arxiv.org/abs/2306.11644
- Hinton, Vinyals, Dean (2015). Distilling the Knowledge in a Neural Network. https://arxiv.org/abs/1503.02531
- Hsieh et al. (2023). Distilling Step-by-Step! ACL Findings. https://arxiv.org/abs/2305.02301
- Jiao et al. (2019). TinyBERT. EMNLP Findings 2020. https://arxiv.org/abs/1909.10351
- Kim, Rush (2016). Sequence-Level Knowledge Distillation. EMNLP. https://arxiv.org/abs/1606.07947
- Mirzadeh et al. (2019). Improved Knowledge Distillation via Teacher Assistant. AAAI 2020. https://arxiv.org/abs/1902.03393
- Sanh et al. (2019). DistilBERT. https://arxiv.org/abs/1910.01108
- Wang et al. (2020). MiniLM: Deep Self-Attention Distillation. NeurIPS. https://arxiv.org/abs/2002.10957
- Wang et al. (2022). Self-Instruct. ACL 2023. https://arxiv.org/abs/2212.10560
- Zhang et al. (2023). Towards the Law of Capacity Gap in Distilling Language Models. https://arxiv.org/abs/2311.07052

**Evaluation and statistics**
- Banbury et al. (2021). MLPerf Tiny Benchmark. NeurIPS Datasets and Benchmarks. https://arxiv.org/abs/2106.07597
- Card et al. (2020). With Little Power Comes Great Responsibility. EMNLP. https://arxiv.org/abs/2010.06595
- Chiang et al. (2024). Chatbot Arena: An Open Platform for Evaluating LLMs by Human Preference. ICML. https://arxiv.org/abs/2403.04132
- Dror et al. (2018). The Hitchhiker's Guide to Testing Statistical Significance in Natural Language Processing. ACL. https://aclanthology.org/P18-1128/
- Gao et al. (2020). The Pile: An 800GB Dataset of Diverse Text for Language Modeling. https://arxiv.org/abs/2101.00027
- Howcroft et al. (2020). Twenty Years of Confusion in Human Evaluation. INLG. https://aclanthology.org/2020.inlg-1.23/
- Li, Weston, Roller (2019). ACUTE-EVAL: Improved Dialogue Evaluation with Optimized Questions and Multi-turn Comparisons. https://arxiv.org/abs/1909.03087
- Magar, Schwartz (2022). Data Contamination: From Memorization to Exploitation. ACL. https://arxiv.org/abs/2203.08242
- Min et al. (2023). FActScore. EMNLP. https://arxiv.org/abs/2305.14251
- van der Lee et al. (2019). Best practices for the human evaluation of automatically generated text. INLG. https://aclanthology.org/W19-8643/
- Warstadt et al. (2019). BLiMP: The Benchmark of Linguistic Minimal Pairs for English. TACL 2020. https://arxiv.org/abs/1912.00582

**Hardware-aware NAS, latency models, TinyML**
- Banbury et al. (2020). MicroNets: Neural Network Architectures for Deploying TinyML Applications on Commodity Microcontrollers. MLSys 2021. https://arxiv.org/abs/2010.11267
- Cai, Zhu, Han (2018). ProxylessNAS. ICLR 2019. https://arxiv.org/abs/1812.00332
- Cai et al. (2019). Once-for-All. ICLR 2020. https://arxiv.org/abs/1908.09791
- David et al. (2020). TensorFlow Lite Micro: Embedded Machine Learning on TinyML Systems. MLSys 2021. https://arxiv.org/abs/2010.08678
- Li et al. (2021). HW-NAS-Bench. ICLR. https://arxiv.org/abs/2103.10584
- Liberis, Dudziak, Lane (2020). muNAS: Constrained Neural Architecture Search for Microcontrollers. https://arxiv.org/abs/2010.14246
- Lin et al. (2020). MCUNet: Tiny Deep Learning on IoT Devices. NeurIPS. https://arxiv.org/abs/2007.10319
- Lin et al. (2021). MCUNetV2: Memory-Efficient Patch-based Inference for Tiny Deep Learning. NeurIPS. https://arxiv.org/abs/2110.15352
- Lin et al. (2022). On-Device Training Under 256KB Memory. NeurIPS. https://arxiv.org/abs/2206.15472
- Tan et al. (2018). MnasNet: Platform-Aware Neural Architecture Search for Mobile. CVPR 2019. https://arxiv.org/abs/1807.11626
- Wang et al. (2020b). HAT: Hardware-Aware Transformers. ACL. https://arxiv.org/abs/2005.14187
- Williams, Waterman, Patterson (2009). Roofline: An Insightful Visual Performance Model for Multicore Architectures. CACM. https://doi.org/10.1145/1498765.1498785
- Wu et al. (2018). FBNet: Hardware-Aware Efficient ConvNet Design via Differentiable NAS. CVPR 2019. https://arxiv.org/abs/1812.03443
- Zhang et al. (2021). nn-Meter: Towards Accurate Latency Prediction of Deep-Learning Model Inference on Diverse Edge Devices. MobiSys. https://doi.org/10.1145/3458864.3467882

**Platform and prior work**
- W65C816S datasheet (WDC, 2024 revision). https://www.westerndesigncenter.com/wdc/documentation/w65c816s.pdf
- SNESdev wiki, Multiplication and Timing. https://snes.nesdev.org/wiki/Multiplication , https://snes.nesdev.org/wiki/Timing
- fullsnes (Martin Korth). https://problemkaputt.de/fullsnes.htm
- elya-snes (custom ternary transformer on a stock SNES, emulator only). https://github.com/Scottcjn/elya-snes
- llama2.c and tinyllamas (stories260K). https://github.com/karpathy/llama2.c , https://huggingface.co/karpathy/tinyllamas
- tiny1m (MIT, tok512, revision fdacad8). https://huggingface.co/shibatch/tiny1m
- Repository receipts: `docs/math.md`, `docs/65816-optimization.md`, `docs/model-lab.md`, `docs/qwen-study.md`, `docs/research.md`, `docs/prior-art.md`, `docs/decisions.md` (D4, D19, D20).

---

## Appendix A. Prototype

The cost-model prototype is an unpublished scratch crate, `costmodel/` (Rust 2024, no dependencies). `cargo run --release` prints:

- A. calibration from the repository's measured receipts and the held-out row-to-projection check;
- B. bus-cycle accounting of the lookup kernel from the WDC cycle table and SNES region speeds;
- C. a functional simulation of biased group tables with exact 16-bit `adc` carry semantics, including the guard;
- D. the candidate table in Section 3.3.

A copy of the earlier design-study fitter (an unpublished local prototype) was run from a scratch directory so that no build output entered the repository; its GEMM probe gave 1.2 to 3.3 GFLOP/s single-threaded and 3.7 to 12.8 GFLOP/s on 16 threads on the Ryzen 7 7840U.

Limitations of the prototype: kernel constants for custom designs are cycle-table estimates; element-wise and attention constants are guesses bracketed by an optimistic and a pessimistic set; the stock decomposition attributes all non-loop time at position 1 without per-stage receipts. It is a planning tool until H1 passes.
