# Quantization-aware training and small cores for the 65816

> **Status.** Literature survey, December 12, 2026. Host-side research only: nothing here was built or run, and nothing changes the ROM or the parity ladder. Every 65816 clock figure is an estimate with no parity tier, priced with the repository's cost-model constants; #87 measures the kernels. Where this page disagrees with the [start-here page](README.md), the start-here page wins. The plan that uses this survey is [model-program.md](model-program.md).

This survey extends `docs/models/arch-experiments.md`, `docs/models/language-models.md` sections 2 to 5 and `docs/models/model-design-spec.md` sections 2 and 9, and does not repeat what they cite unless a new detail changes a decision.

**Citation rule used.** Every arXiv ID below was resolved on 12 December 2026 through the arXiv API or the arXiv abs page, and the title was matched. Non-arXiv items were checked through their DOI (doi.org content negotiation) or the publisher or project page named beside them. Numbers are quoted from the abstract or the paper's HTML; where a number came from a search summary of the body and was not read on the page, it is marked [summary]. Every 65816 clock figure is an **estimate with no parity tier** unless stated, priced with the repository's own constants (ternary group-of-3 lookup 19.3 opt / 46.3 pes master clocks per weight, PPU-multiplier MAC about 313 clocks, 21,477,273 master clocks per second, 357,955 per 60 Hz field).

**Format of each finding.** Claim. Scale shown. URL. Transfer judgment for a 3.58 MHz 65816 with 128 KiB WRAM, 4 to 6 MiB ROM and 10^5 to 10^6 active weights.

---

## 0. Short answer

1. **Bit-exactness is a training-side contract, not an export step.** Two 2026 papers show that export rounding silently flips 0.8% to 1.8% of ternary codes in shipped checkpoints, and that power-of-two scales are what make two integer kernels agree bitwise. The QAT forward must be the integer reference: the same rounding mode (the repo uses round-half-up on magnitude at runtime and ties-to-even only in the offline converter), static power-of-two scales, and the same lookup-table nonlinearities. On a GPU this can be made exact by keeping every matmul operand integer-valued and every accumulator under 2^24.
2. **Ternary below 10M parameters has a real, architecture-dependent penalty, and the "2x width" rule is not reliable.** BitNet b1.58 Reloaded's own table shows 2x width matching float at 6M to 12M but not at 24M to 48M; a 2026 controlled study at 60K parameters measured ternary penalties of +5.3% (transformer) to +28.1% (gated diagonal SSM). Our own float vs ternary recurrent gap (1.237 vs 1.493 bpb, +21%) sits in that range. Because 2-bit costs the same clocks as ternary in the group-of-3 kernel, precision of the gate projection and the head is the cheapest lever to test.
3. **Schedules matter more than quantizer details.** Starting in float and switching to ternary beats ternary from step 0 at 1B (switch at 20%), the compute-optimal QAT fraction grows with tokens per parameter byte (about 0.2 at our 4M-token runs, 0.4 to 0.5 at 100M to 500M tokens if the fit extrapolates), and at 60K parameters the float-then-ternary win appears only if the stage-2 learning rate is about 10x the usual fine-tuning rate.
4. **Recall is a state-size problem, and vector-state recurrences are the worst case.** A 2026 study finds MQAR recall of about S/32 associations for a state of S entries, and that channel-wise (diagonal) decay often fails to learn long retention at all. A single gated-delta head with dk = dv = 16 (256 entries, about 8 associations) costs about 0.25M clocks per token, roughly a tenth of a 64-key window head, and is the cheapest recall fix on this CPU.
5. **ROM capacity: token-indexed tables beat routed capacity on this console, but independent small-scale replications of Engram are negative.** STEM (ICLR 2026) replaces the FFN up-projection with a per-layer token-indexed table, which removes a third of FFN multiply work as well as adding ROM capacity. Mixture of Lookup Experts precomputes whole experts into per-token tables. Engram-style hashed n-gram memory switched itself off in a 2026 hybrid model that already had short convolutions. Our 0.26 bpb n-gram gain was measured in a data-starved regime and must be re-measured at 100M+ tokens.
6. **Multi-token prediction hurts small models as a training loss, even with a curriculum (1.3B evidence), and early exit at 85M with a shared head fails.** Neither is worth console clocks for quality. MTP heads remain a possible drafting device after the base model ships.
7. **Multiplication-free side models fit the 65816 natively** (section 6): logic gate networks bit-sliced across 16 game entities, Tsetlin machines for text routing, binary fuse filters as a fact guard, and model-based arithmetic coding for a ROM fact bank whose decode is free when the decoded text is prefilled into the LM anyway.

---

## 1. QAT that matches an exact integer kernel

### 1.1 Findings

**F1.1 Export rounding flips ternary codes.** "Lost in the bf16 Cast" audits released ternary checkpoints (BitNet b1.58 2B-4T, Falcon-E, BitCPM). Re-quantizing the shipped fp32 latents disagrees with the deployed codes on 0.83% to 1.77% of codes; most disagreements are bf16 values exactly on the ternary threshold, which ties-to-even maps to zero. After fine-tuning at low learning rates, the documented export can revert most of the change (GSM8K strict 58.79% to 0.78% on Falcon-E-1B). The fix that worked: write the trained codes directly. Scale: 0.5B to 2B. https://arxiv.org/abs/2610.07853
*Transfer: direct and important.* Our pipeline has the same shape (float latents, offline converter using `round_ties_even`). The trainer must emit the codes it used in its last forward pass, and CI should assert that the exporter reproduces them byte for byte.

**F1.2 Power-of-two scales make different integer kernels agree bitwise.** Injecting faults into an INT8 pipeline on Qwen3, every epilogue fault (scale precision, double rounding, multiplication order, truncation, fused ordering) moves outputs by at most one bf16 spacing, so tolerance-based conformance cannot see them. Requantizing every weight scale to its nearest power of two made CUTLASS and Triton agree bitwise on 196/196 and 252/252 linear layers (against 8/196 and 10/252 with the original scales) and gave byte-identical generations at 1.7B, 8B and 14B. https://arxiv.org/abs/2609.00363
*Transfer: strong.* It is independent evidence for the repository's planned static power-of-two scales: they remove the per-row mantissa multiply (part of the stock 5,466 clocks per row outside the loop) and they remove a class of host-vs-cartridge disagreements.

**F1.3 One static shift per layer is trainable.** ShiftQAT is the production QAT flow for the MAX7800x CNN accelerators, whose contract is power-of-two per-tensor symmetric scales, 8-bit activations and biases, integer-only arithmetic and one statically configured shift per layer. It propagates activation scales statically through residuals and concatenations, so each layer's requantization is one offline shift, and stays within 2.9 points of FP32 on ImageNet at W4A8 and matches the W8A8 drop of less constrained QAT. It also notes that Jacob et al. style QAT normally violates such a contract (non-power-of-two multipliers, 32-bit biases). https://arxiv.org/abs/2610.21695
*Transfer: strong as a recipe.* It is the closest published analogue to a 65816 contract. Its residual-scale propagation is exactly the problem of the repo's Q11 residual stream.

**F1.4 Dyadic integer-only inference.** HAWQ-V3 runs the whole graph with integer multiply, add and bit shift, no float and no integer division, with requantization by dyadic numbers (b / 2^c). https://arxiv.org/abs/2011.10680
*Transfer:* dyadic scales are the general form; with b forced to 1 they are the shift-only scales above. Where a per-row scale is unavoidable (head, gate), a dyadic b of 8 bits costs one PPU multiply per row.

**F1.5 Weight oscillation in low-bit QAT.** Quantized weights oscillate between two grid points near decision boundaries, which corrupts statistics and adds training noise, especially at 4 bits or less; the paper proposes dampening and iterative freezing. Scale: MobileNet-class CNNs. https://arxiv.org/abs/2203.11086
*Transfer: moderate.* Ternary has one large deadzone boundary per sign, so this is the same phenomenon as F2.6 (deadzone trapping). Freezing oscillating codes near the end of training also makes the exported codes stable, which helps F1.1.

**F1.6 Learned step size and asymmetric offsets.** LSQ+ adds a learnable offset and better initialization to LSQ for activations with skewed signed ranges (Swish, GELU). https://arxiv.org/abs/2004.09576 (LSQ itself is already cited in the LM study.)
*Transfer: partial.* Learned step sizes are fine during training, but at export each must be snapped to a power of two. The practical rule is LSQ on log2(scale) with a straight-through round on the exponent, which is what ShiftQAT's static propagation needs.

**F1.7 Better gradient surrogates than STE.** StableQAT derives a Fourier-series surrogate for the rounding gradient that contains STE as a special case and reports more stable 2 to 4 bit QAT at negligible overhead. https://arxiv.org/abs/2601.19320 QuEST trains with Hadamard-normalized weights and activations and a "trust" gradient that masks large-error elements, and reports stable training down to 1-bit weights and activations. https://arxiv.org/abs/2502.05003
*Transfer: weak to moderate.* Both are training-side only and do not change the deployed integer graph, so they are safe to try. The Hadamard step is not: an online Hadamard transform costs d log d adds per vector on the 65816 and BitSkip (F5.4) found Hadamard catastrophic at 85M. Do not adopt BitNet v2 style Hadamard activations (https://arxiv.org/abs/2504.18415, 4-bit activations at scale) on the console.

**F1.8 Sub-100M QAT schedules do not depend on bit-width (INT8/INT6), and INT4 below 50M is noise-dominated.** A 1,345-run factorial study of from-initialization QAT for 3M to 350M decoder LMs finds the best warmdown is 33% at every FP16/INT8/INT6 cell; for INT4 below 50M no schedule preference is significant. Recommendation: tune the schedule once in float and reuse it for INT8/INT6 QAT. https://arxiv.org/abs/2605.25966
*Transfer: direct for int8 parts* (embeddings, n-gram tables, any int8 head). It does not cover ternary.

### 1.2 How to guarantee train/deploy bit-exactness (implementation detail)

This combines F1.1 to F1.4 with what `docs/math.md` already fixes. It is a design, not a result.

1. **One integer graph, two executors.** Write the deployed model once as an integer graph (int8 activations, ternary or 2-bit codes, int16 or int32 accumulators, static shifts, lookup tables for sigmoid, SiLU and rsqrt). The Rust integer reference executes it; the trainer's forward pass executes the same graph through fake-quant, and backward uses STE or a surrogate (F1.7).
2. **Make the GPU forward exact, not approximate.** Keep every matmul operand integer-valued: int8 activations (|x| <= 127) and codes in {-1, 0, +1} or {-2..1} are exact in bf16, fp16 and TF32. Accumulate in fp32: any sum of magnitude below 2^24 is exact, and a width-384 ternary row with int8 inputs is at most 48,768. Disable split-K or non-deterministic reductions only if sums could exceed 2^24; below it, fp32 addition of integers is exact in any order. Do element-wise integer ops (shifts, clamps, LUT gathers) in int32 tensors.
3. **Match the rounding mode exactly.** The cartridge rounds right shifts half-up on the magnitude (`docs/math.md`, `rescale_acc` and the Q11 paths). `torch.round` is ties-to-even, so it disagrees on every exact half. Implement `sign(x) * floor((|x| + 2^(s-1)) >> s)` as the fake-quant activation rounding. Keep ties-to-even only where the converter uses it (offline weight quantization), and prefer to bypass even that by exporting codes directly (F1.1).
4. **Static power-of-two scales, propagated.** Per-tensor activation shifts, chosen by LSQ on log2 scale during training and frozen for the last 10% to 20% of steps. Fold weight scales into the following RMSNorm gain (scale-invariant) where possible; where not (head logits, recurrent gate), use one dyadic per-row multiplier (F1.4).
5. **Nonlinearities are tables in both places.** The trainer forward indexes the same 256-entry or 512-entry table the ROM holds (sigmoid for the minGRU gate, SiLU, exp for the sampler); backward uses the analytic derivative of the smooth function.
6. **Exactness checks in CI.** (a) Trainer forward logits equal integer-reference logits on every position of a fixed set (0 mismatches, not a tolerance; F1.2 shows tolerances hide whole fault classes). (b) Exported codes equal the trainer's last-forward codes byte for byte. (c) Clamp counters as in the stock T3 gate.

Int4 is not recommended for weights on this CPU (design spec 2.1: about 58 clocks per weight), and F1.8 finds nothing special about int4 schedules below 50M. Int8 activations remain the right default: BitSkip (F5.4) found 8-bit activations without Hadamard competitive with full precision at 85M while 4-bit and Hadamard variants degraded.

---

## 2. Ternary and 1.58-bit at very small scale

### 2.1 Findings

**F2.1 Reloaded, read from its own tables: 2x width is not a law.** BitNet b1.58 Reloaded trains 4-layer Mistral-like LMs of 6M, 12M, 24M and 48M parameters (hidden 32 to 256, BPE 8,000, 135M-token corpus for 10 epochs). At lr 1e-3, 16-bit hidden 32 scores perplexity 77.8 against ternary hidden 64 at 67.4 (ternary wins); 16-bit 64 is 36.7 against ternary 128 at 36.8 (matched); 16-bit 128 is 22.3 against ternary 256 at 28.7 (not matched). Ternary was trained at lr 1e-2 and 16-bit at 1e-3. Median scaling was worse than mean at lr 1e-3 for hidden 32 to 128 and better at every size at lr 1e-2. https://arxiv.org/abs/2407.09527
*Transfer: the most relevant data point, and more pessimistic than the LM study's summary.* The width rule held only at the smallest widths and broke at hidden 128 to 256, which is our d80 to d192 range. Median vs mean is not decisive; absmean stays the default.

**F2.2 At 60K parameters, baseline shape and recipe dominate, and gated SSMs pay the largest ternary penalty.** A controlled re-examination (98 byte-level TinyStories runs, three seeds per cell, one laptop) finds parameter-matched transformers span 22.6% in validation loss from depth/width choice alone at a 16M-byte budget, and the shape ranking reverses with budget. At 130M bytes the ternary penalty is +5.3% for the best transformer, +19.5% for a routed block and +28.1% for a gated diagonal SSM (absolute 0.116, 0.326, 0.425 nats per byte), with the caveat that transformer positional embeddings stayed in full precision. A 90/10 float-then-ternary schedule beats all-ternary by 4.7% only at a stage-2 lr of 3e-3 (about 30x the 1e-4 pretraining peak, and still rising at the top of the sweep); at 1e-4 it is 15.3% worse. Quantizer: per-tensor absmean recomputed each step, STE, no activation quantization. https://arxiv.org/abs/2609.29397
*Transfer: direct and cautionary.* Our recurrent family is a gated diagonal recurrence, and our measured penalty (+21% bpb) is in the same band. Two consequences: (1) every architecture comparison needs a per-family shape sweep, which the arch study did not do (it says so in its section 6); (2) any float-then-ternary arm must sweep the stage-2 lr upward, not reuse a fine-tuning rate.

**F2.3 Atome LM: ternary on microcontrollers with bit-exact parity.** An Apache-2.0 project ships a ternary, zero-heap LM (60K default, 944K flagship, byte-level, hybrid SSM + sparse attention + local conv routed per token) with bit-exact Python, C99 and Cortex-M3 (QEMU) parity; the 944K model runs at about 1 token/s on an ESP32 with no PSRAM, flash-bound. Its own page states a float model wins again past about 1M parameters. Project page https://github.com/TilelliLab/atome-lm (secondary: project README, not peer reviewed; the 60K claim is the one F2.2 re-examines).
*Transfer:* a working precedent for a three-way parity chain on a tiny target, and a second voice (after F2.1) that ternary's relative standing worsens toward 1M parameters.

**F2.4 Start in float, then switch (1B evidence).** Continual QAT on OLMo-1B (about 42B tokens): float then 1.58-bit with the switch at 20% of training ended at loss about 3.09 against 3.15 for 1.58-bit from scratch and 2.95 for float; later switches were worse; keeping the Adam state damps the transition spike but final losses were similar; gradual phase-in gave no lasting benefit. https://arxiv.org/abs/2502.11895 (already cited by the design spec; the 20% switch and optimizer-state details are new here.)

**F2.5 How much of training should be QAT.** Compute-Optimal QAT (86M to 2.2B; 1, 2, 4, 6 bits, not ternary) finds the loss-optimal QAT fraction grows with tokens per parameter byte S = D / (N B / 8), fitted as f = exp(ln S - a / ln S) / S with a = 6.7297 (log base not stated; natural log gives plausible values). It also fuses the learning-rate cooldown into the QAT phase instead of re-warming. https://arxiv.org/abs/2509.22935
*Transfer, with extrapolation flagged.* For the B1 recurrent core (N = 0.22M, B = 1.58, so about 43 KB of weight bits): 4M tokens gives S about 92 and f about 0.22; 100M tokens gives S about 2,300, f about 0.42; 500M tokens gives S about 11,600, f about 0.49. These are 3 orders of magnitude below the paper's smallest model and are a starting grid, not a prediction. Read with F2.2: the stage-2 lr must be swept.

**F2.6 Deadzone trapping.** Tequila finds that absmean ternary QAT leaves many weights trapped at the deadzone boundary with uninformative STE gradients; it reactivates them as dynamic biases that merge into static parameters after training, so the deployed model is still pure ternary plus a bias. https://arxiv.org/abs/2509.23809
*Transfer: good.* A per-row bias is one add per output row on the 65816 (folded into the biased table constant). Worth an ablation once the baseline schedule is fixed.

**F2.7 Scaling: ternary models gain more from data than from parameters.** Spectra 1.1 fits ternary scaling laws and reports TriLMs benefit more from more training data than from more parameters. https://arxiv.org/abs/2506.23025
*Transfer:* consistent with the arch study's reading that all its models are data-starved. It argues for 100M to 1B training tokens before any width decision, which is cheap at our sizes on a 4090.

**F2.8 Ternary SSMs and zero-ratio collapse.** Ternary Mamba (grouped QAT with distillation from a pretrained Mamba-2 1.3B) reports a new instability, zero-ratio collapse, caused by learnable quantization scales, absent in from-scratch training, and finds post-hoc corrections that work for transformers fail for SSMs because error accumulates through the recurrence. https://arxiv.org/abs/2606.18114 Slender-Mamba trained a fully ternary Mamba-2 170M from scratch on 150B tokens, including a ternary embedding and head, at parity with float (COLING 2025, https://aclanthology.org/2025.coling-main.316/).
*Transfer:* if scales are learned (F1.6), monitor the fraction of zero codes per tensor and clamp it; recurrent error accumulation argues for higher precision on the gate path (F2.2).

**F2.9 Zero density is high and exploitable for storage, not for this kernel.** Across 29 ternary LLMs zeros are up to 51.5% of weights; a presence bitmap plus sign vector stores 2 - z bits per weight. https://arxiv.org/abs/2609.16338
*Transfer: none for speed.* The group-of-3 lookup costs the same regardless of zeros, and ROM is not binding. Useful only as a sanity metric (zero ratio per tensor).

**F2.10 TernaryLM (already cited)** remains the only from-scratch TinyStories ternary decoder, at 132M parameters and 12.9M tokens. https://arxiv.org/abs/2602.07374 Nothing in 2025 to 2026 trains a ternary model in our 0.2M to 1.3M range on subword text with seeds, other than F2.2 (byte-level, 60K).

### 2.2 Recipe implied

- Absmean per-tensor ternary as the baseline; per-row dyadic scale only where folding into a norm is impossible.
- **Gate projection (z in the minGRU block) and the output head at 2-bit (four levels, same 19.3 to 46.3 clocks per weight and a 64-entry group-of-3 table per the design spec)** as the first precision ablation, because the gated path carries the largest measured ternary penalty (F2.2) and error accumulates through the recurrence (F2.8).
- Float warm start, switch at a fraction from the F2.5 grid, keep Adam state, stage-2 lr swept from 1x to 30x the float peak (F2.2, F2.4), cooldown fused into the QAT phase (F2.5).
- Shape sweep per family and budget (F2.2), not one hand-picked shape.

---

## 3. Recurrent and linear cores at 256 to 1,024 context

### 3.1 Findings

**F3.1 Recall capacity scales with state entries: about S/32 associations.** On MQAR, linear attention and DeltaNet retrieve about S/32 associations at vocabulary 8,192 (S/36 at 32,768) for a recurrent state of S entries; head layout and parameter count matter little at fixed S. Diagonal (channel-wise decay) variants D-GLA and KDA fall far behind at the same S: 30.7% and 43.7% of their key channels learn half-lives under one token, and copying of 4,096 tokens drops to 66.8% and 48.5% against about 90% for LA and DeltaNet. Standard LM training does not teach linear models to copy; adding in-context sentence repetition (10% rate, last 20% of training) and a thresholded long-context loss reweighting improves extraction by 18.5 points at a cost of about 2 perplexity. Scale: MQAR models with d 32 to 512; LMs at 340M and 15B tokens. https://arxiv.org/abs/2611.32969
*Transfer: decisive for sizing.* A minGRU layer is a vector state (d entries, diagonal gates), the weakest class. At d = 80 to 192 it holds roughly 2 to 6 associations at best, and probably fewer because diagonal gates fail to learn long retention. One gated-delta head with dk = dv = 16 holds 256 entries, about 8 associations; dk = dv = 24 holds 576, about 18. The data trick (repeat sentences containing names) costs zero console clocks.

**F3.2 Hybrids: recall needs some softmax attention, and gated-delta backbones hybridize best.** A 72-model study (340M and 1.3B) finds language modeling stable across linear-to-full ratios while recall improves sharply with more full attention below 3:1; it recommends HGRN-2 or Gated DeltaNet with one softmax layer per 3 to 6 linear layers. https://arxiv.org/abs/2507.06457 Part 4.2 of Physics of Language Models finds, at 1.3B to 8B and 1 to 2T tokens, that linear models matching transformers on benchmarks still cannot reliably retrieve from a 500-token context. https://arxiv.org/abs/2611.24963
*Transfer:* our 4-layer cores sit at the 3:1 boundary if one layer is a recall layer. The question for the console is which recall layer: windowed attention (1.5M to 4.1M live clocks per layer at d96, design spec 2.2) or one gated-delta head (below).

**F3.3 Canon layers: short causal convolution with a residual explains much of what fancy linear mixers do.** Canon layers are weighted sums of a few neighbouring token representations, inserted before attention, inside attention, before the MLP or inside the MLP, with a residual. In synthetic and academic-scale pretraining they lift linear attention to rival Mamba2 and Gated DeltaNet, never hurt, and need no nonlinearity. https://arxiv.org/abs/2512.17351 At 1.3B to 8B, with Canon, plain gated linear attention matches Gated DeltaNet and beats Mamba2, so "the extra machinery may do little more than mix neighboring tokens"; most of the gain comes from later layers, not the first. https://arxiv.org/abs/2611.24963
*Transfer: very good.* Our token shift is a 2-tap Canon-A at one place. A 3 or 4 tap causal conv with residual, per channel, before the mixer and before the FFN in every layer costs d x 4 multiplies per insertion (about 4 x 96 x 313 = 0.12M clocks with the PPU) or about d x 4 adds if taps are constrained to {-1, 0, +1} or powers of two. The 4-tap history is 4 x d bytes of WRAM per insertion.

**F3.4 Forgetting needs training length proportional to state size.** Stuffed Mamba shows models fail to forget when trained on contexts too short for their state, and that the minimum training length to learn forgetting scales linearly with state size. https://arxiv.org/abs/2410.07145
*Transfer: favourable.* Our states are tiny (hundreds of entries), so 256 to 1,024 token training windows are long enough. Train at the deployment context, and test at 2x it, because the cartridge may run conversations longer than the window.

**F3.5 Gate learning needs short-dependency examples.** On controlled long-memory tasks, LSTM, minGRU and minLSTM approach chance when every training sample needs long memory, and reach 100% when short-dependency samples are mixed in. https://arxiv.org/abs/2610.14279
*Transfer:* a curriculum point for the recall probe and for game dialogue data: include near and far restatements of the same fact.

**F3.6 minGRU on tiny exact-memorization tasks.** In ROTE (models under 4M parameters), minGRU is the smallest and fastest (median 0.067M parameters) but rolls out less faithfully than GRU or linear attention (exact match 0.787 vs 0.925 GRU, 0.912 linear attention). https://arxiv.org/abs/2609.31918
*Transfer: weak* (symbolic sequences), but it is the only 2026 tiny-scale comparison including minGRU, and it points the same way as F3.1.

**F3.7 Gated DeltaNet is the strongest small-width recall baseline in 2026 MQAR work.** At d = 64 and 128 Gated DeltaNet performed best among baselines in Kalman Linear Attention's hard MQAR setting (T = 2,048, vocabulary 256). https://arxiv.org/abs/2602.10743 (stated in the paper's results per its search summary [summary]). Gated DeltaNet itself: https://arxiv.org/abs/2412.06464 (cited by the design spec).
*Transfer:* supports a gated-delta recall layer over any other matrix-state layer for us. Mamba-3 (https://arxiv.org/abs/2603.15569) and RWKV-7 (https://arxiv.org/abs/2503.14456, heads of 64 x 64 state) are heavier per state entry and are rejected for the console by the design spec; nothing new changes that.

### 3.2 State and cost per layer on the 65816 [estimate]

| Mixer | State entries per layer | Bytes (16-bit) | Approx. associations (S/32) | Mixer clocks per token beyond projections |
| --- | ---: | ---: | ---: | ---: |
| minGRU, d = 96 | 96 | 192 | at most 3, likely fewer (diagonal) | 29k to 86k (design spec) |
| + Canon 4-tap before mixer and FFN | +2 x 4 x 96 history | +768 (int8) | n/a | 0.04M (adds) to 0.24M (PPU) |
| Gated delta, 1 head, dk = dv = 16 | 256 | 512 | about 8 | about 0.25M (3 x 256 products x 320) |
| Gated delta, 1 head, dk = dv = 24 | 576 | 1,152 | about 18 | about 0.55M |
| Window attention, 64 keys + 4 sinks, 2 q heads x 48 | 68 x 48 x 2 KV | 6.5 KiB | exact within window | 1.5M to 4.1M (unmeasured constants) |

At a Lantern-class token of about 15M to 37M live clocks, a single 16 x 16 gated-delta head is about 1% to 2% of a token; a window head is about 10% to 25%. The delta rule needs a normalized key (an L2 norm, one rsqrt lookup per token per head) and a per-token scalar beta and decay (two small dot products), which are small next to the 768 state products.

---

## 4. ROM-side capacity per byte

### 4.1 Findings

**F4.1 STEM: replace the FFN up-projection with a per-layer token-indexed table.** STEM keeps the gate and down projections dense and replaces the up-projection with a layer-local embedding lookup indexed by the current token, removing about a third of FFN parameters from per-token compute; it gives up to 3% to 4% downstream gains at 350M and 1B, trains stably, and keeping the gate path dense was critical. ICLR 2026. https://arxiv.org/abs/2601.10639
*Transfer: the best compute-per-ROM-byte idea found.* On the console it both adds ROM capacity and removes work: for a d96 ff256 SwiGLU layer the up-projection is 24,576 ternary weights (0.47M to 1.14M clocks) and becomes one 256-wide int8 row read plus 256 elementwise products of gate activation by table value (about 256 x 313 = 0.08M clocks with the PPU, or fewer if the table is ternary or 2-bit and the product becomes a lookup). ROM per layer at V = 512: 512 x 256 = 128 KiB int8. It composes with hashed n-gram indexing (index the table by a hashed bigram instead of the token) for more capacity at the same cost.

**F4.2 Mixture of Lookup Experts: experts that read only the embedding become per-token tables.** MoLE trains FFN experts whose input is the token embedding, activates all of them with a router on the hidden state, and re-parameterizes each expert into a per-token lookup table before inference; at equal FLOPs it matches MoE accuracy (better in 4 of 5 matched pairs). ICML 2025. https://arxiv.org/abs/2503.15798
*Transfer: very good.* With V = 512 and d = 96 each expert table is 48 KiB; E experts cost E row reads plus an E-way router (d x E weights) and E x d scalar-by-vector products. It is strictly more expressive than a single token table and still has no runtime expert compute.

**F4.3 Engram replications at small scale are negative or null.** Metis-1.6 (hybrid Mamba-2 and attention MoE, 2.9B and 10.2B) reports that a 1.77B-parameter hashed 2-gram and 3-gram memory "learned to switch itself off"; the report attributes it to early Mamba-2 causal convolutions that already compute local n-gram features [summary], and the released checkpoints drop the memory. https://arxiv.org/abs/2610.37903 An independent consumer-hardware replication (GitHub t-hertel/Engram, not peer reviewed) found perplexity gains that did not transfer to downstream tasks in small Qwen3.5 models (https://github.com/t-hertel/Engram). Engram itself (https://arxiv.org/abs/2601.07372) and its 2026 follow-ups (FactorEngram, https://arxiv.org/abs/2609.35578; Memory Grafting, https://arxiv.org/abs/2605.20948, which fills n-gram memory offline from a frozen model's hidden states and falls back to hashing) are positive at 340M and above.
*Transfer: a warning about our largest measured gain.* Our cores also have local mixing (token shift; Canon would add more), and the arch study measured the 0.26 bpb gain at 4M training tokens, where a count-like table learns faster than a starved core. Memory Grafting is interesting for us: the grafting model can be `stories260K` or `tiny1m` run offline over frequent n-grams, giving the tables contextual values without learning them from scratch.

**F4.4 Over-encoding: loss falls log-linearly with input vocabulary.** Over-Tokenized Transformer sums 1-gram to n-gram hashed input embeddings and reports about 0.015 lower loss per 4x input vocabulary, at every model size tried; removing the 1-gram table hurts most, and a larger output vocabulary can hurt small models. https://arxiv.org/abs/2501.16975 SCONE learns n-gram embeddings with a separate model during training and precomputes them. https://arxiv.org/abs/2502.01637 LongCat's study finds embedding scaling beats expert scaling in identified regimes. https://arxiv.org/abs/2601.21204
*Transfer:* already our (d) design. The decisive detail is "1-gram plus 2-gram plus 3-gram summed", which (d) does. Keep the output vocabulary small (512 or less).

**F4.5 Per-layer token injection.** TIDE injects K token-indexed memory blocks into every layer through a depth-conditioned router, targeting under-trained rare-token embeddings and collapse of similar tokens in small models. https://arxiv.org/abs/2605.06216 MoME replaces each token's single memory row by a mixture of M slots gated by the hidden state and beats value-embedding, bigram and STEM baselines at sub-billion scale. https://arxiv.org/abs/2609.15126
*Transfer: moderate.* Both are ROM reads plus small gates; MoME's gate costs M x d products per layer. Rank behind STEM and MoLE until a tiny-scale result exists.

**F4.6 Product keys and learned routing.** No 2025 to 2026 result tests product-key memory below 100M parameters (searched; none found). The design spec's cost estimate (0.7M to 1.8M clocks, about 100x Engram) stands. Hash Layers (cited) remain the right MoE form if any.

### 4.2 Ranking per ROM byte for a 1M to 3M active-weight core [judgment]

1. **STEM-style token-indexed up-projection** (F4.1): negative clocks (removes a third of FFN work), 128 KiB per layer at V = 512, evidence at 350M to 1B. Highest expected quality per clock.
2. **Hashed 1+2+3-gram input tables** (F4.4, our (d)): about 0.05% of a token, 0.4 to 1.6 MiB, large gain measured by us at 4M tokens, negative replications at scale when local mixing exists (F4.3). Must be re-measured at 100M+ tokens.
3. **MoLE lookup experts** (F4.2): small clock cost, 48 KiB per expert, ICML evidence at LLM scale.
4. **Game-state-routed experts** (design spec 2.4): zero router cost; adapter evidence only.
5. **TIDE / MoME per-layer memory** (F4.5).
6. **Product-key memory**: 100x Engram's clocks, no small-scale evidence.

---

## 5. Multi-token prediction and early exit at tiny scale

**F5.1 MTP is worse than next-token prediction for small models.** Gloeckle et al. state that "multi-token prediction models are worse than the baseline for small model sizes, but outperform the baseline at scale"; on small induction tasks 2-token prediction helped below 100M non-embedding parameters. https://arxiv.org/abs/2404.19737 (the design spec flagged this as unverified; it is now confirmed from the paper's text.)

**F5.2 A curriculum narrows but does not close the gap.** At 1.3B and 3B on MiniPile, static 4-head MTP gave 1.18 BPB against 1.08 for NTP; the forward curriculum gave 1.16; in a 10B-token check NTP perplexity 47 vs forward-curriculum 57 vs reverse 50. Forward curriculum keeps most of the speculative-decoding speedup, reverse loses it. https://arxiv.org/abs/2505.22757

**F5.3 Alternatives that are easier as auxiliary losses.** Token Order Prediction (rank upcoming tokens by proximity, one extra unembedding) outperforms NTP and MTP at 340M to 7B. https://arxiv.org/abs/2508.19228 MTP-D self-distillation raises MTP head acceptance by 7.5%. https://arxiv.org/abs/2603.23911 "Multi-Token Prediction Done Right" decomposes the MTP gradient into a self-distillation KL term and a noisy residual that interferes increasingly with scale. https://arxiv.org/abs/2610.38331 None of these tests below 100M.
*Transfer for 5.1 to 5.3:* as a quality loss for 10^5 to 10^6 parameter models, MTP is expected to hurt. TOP costs only a training-time head and is the one auxiliary loss worth a cheap test. MTP as a **drafting** head is a separate, later question (design spec 2.6), and the 8 KiB mirror limit on concurrent table builds still applies.

**F5.4 Early exit with a shared head fails at 85M.** BitSkip (ternary BitLinear, LayerSkip-style exits, 85M, WikiText-2) finds that earlier layers' gradients through one shared LM head act as noise and concludes per-layer heads or distillation-based exits are needed; it also found Hadamard transforms catastrophic for training stability and plain 8-bit activations competitive with full precision. https://arxiv.org/abs/2510.23766 A 2026 study of early-exit readouts on frozen small models reports the standard confidence criterion failing badly on arithmetic (10 to 28 of 60 correct vs 60 at full depth) [summary of https://arxiv.org/abs/2609.14144, not read in full].
*Transfer:* confirms the design spec's position: early exit only where a grammar fixes the legal set to 1 to 4 tokens, with a distilled per-layer probe, never as a general speedup on free text.

---

## 6. Multiplication-free model families that fit the 65816 natively

Use cases judged: **D** decisions in action games within 25% of a 60 Hz field (about 89,500 master clocks, roughly 12,000 to 15,000 CPU cycles); **P** picture critic; **R** tool router (text to one of a few tools); **F** fact verification (hallucination guard).

### 6.1 Differentiable logic gate networks (DLGN)

**Findings.**
- Petersen et al. 2022 learn networks of two-input gates (choice among 16 Boolean functions per gate, relaxed during training, discretized after). Accuracies and sizes: MONK-1 100% (144 gates), Adult 84.8% (1,280 gates), Breast Cancer 76.1% (640), MNIST 97.69% (48K gates) and 98.47% (384K), CIFAR-10 51.27% (48K) to 62.14% (5.12M). Over a million MNIST images per second on one CPU core, by bit-slicing many samples into machine words. https://arxiv.org/abs/2210.08277 (numbers from the paper's tables, read on the ar5iv rendering)
- Convolutional DLGN (NeurIPS 2024): logic-gate tree convolutions, OR pooling and residual initialization reach 86.29% on CIFAR-10 with 61M gates. https://arxiv.org/abs/2411.04732
- 2025 to 2026: Gumbel noise with STE removes much of the train/inference discretization gap and speeds training (https://arxiv.org/abs/2506.07500); a reparameterization shrinks gate parameters logarithmically and converges in 8.5x fewer steps (https://arxiv.org/abs/2510.03250); fully trainable connections reach 98.45% MNIST with one layer of 8,000 gates and 98.92% with two, about 50x fewer gates than fixed connections (https://arxiv.org/abs/2607.09399); a recurrent DLGN reaches 5.00 BLEU on WMT'14 En-De against 5.41 for a GRU (https://arxiv.org/abs/2508.06097); output layers scale to 2,000 classes with temperature tuning (https://arxiv.org/abs/2509.25933).

**65816 mapping [estimate, design not measured].** The 16-bit accumulator gives 16 gate evaluations per `AND`, `ORA` or `EOR` only when the 16 bits are independent instances of the same gate. Two layouts work:
1. **Bit-slice across entities.** Pack one input bit for each of up to 16 enemies or objects into a word. Every gate of the network then runs for all 16 entities at once, with any connectivity: about 3 to 5 instructions per gate (load, op, optional `EOR #$FFFF` for negation, store) at about 4 to 5 CPU cycles each, so about 15 to 25 CPU cycles (100 to 200 master clocks) per gate for 16 entities, about 6 to 12 master clocks per gate per entity. A 1,280-gate policy (Adult-sized) is about 130k to 260k master clocks for 16 entities: 1.5 to 3 fields at 25%, or one field for 4 to 8 entities. This is the natural fit for D.
2. **Bit-aligned connectivity for one instance.** Constrain training so bit i of each output word reads bit i of its two input words, and store each gate's Boolean function as algebraic normal form masks: `out = c0 ^ (a & c1) ^ (b & c2) ^ (a & b & c3)`. About 13 instructions per 16 gates (about 28 master clocks per gate). Whether this connectivity constraint costs accuracy is untested; F6.1's trainable-connection result suggests connectivity choice matters a lot.
**Fit.** D: **excellent** (bit-sliced, deterministic, Mode 7 safe, no multiplier, tables in ROM). P: **poor**; good image accuracy needs 10^7 gates. R: **fair**, only over binary features (bag-of-token bits); the recurrent text result is weak. F: **not the right tool** (use filters, 6.4).

### 6.2 Weightless and lookup-table networks

**Findings.** ULEEN (weightless network: RAM nodes addressed by hashed input bit tuples, trained with a BNN-inspired method) reaches 98.46% MNIST with a model under 1 MB (262 KiB in the DWN paper's comparison table) and runs on FPGA at 14.3M inferences per second. https://arxiv.org/abs/2304.10618 Differentiable Weightless Neural Networks (interconnected LUTs trained by extended finite differences) beat XGBoost on a low-power microcontroller under strict memory limits and reach 97.8% MNIST with 2,092 6-input LUTs on FPGA. https://arxiv.org/abs/2410.11112 LogicNets and PolyLUT turn quantized neurons with small fan-in into truth tables (PolyLUT: 96% MNIST, 70,673 LUTs). https://arxiv.org/abs/2004.03021 , https://arxiv.org/abs/2309.02334

**65816 mapping [estimate].** A 6-input LUT node is: gather 6 input bits into an index (about 6 x (load, shift or `ROL`) = 30 to 40 CPU cycles unless inputs are pre-packed), then one ROM byte read and a bit test. About 300 master clocks per node, so about 300 nodes per decision at the 25% field budget. ULEEN's H3 hash (XOR of fixed random words selected by set input bits) is XOR-only and fits the CPU, but costs one `EOR` per set bit per hash. ROM, which is plentiful, holds the tables.
**Fit.** D: **good** for small discrete state (a 2,000-LUT DWN is about 7 fields at 25%, too slow for per-frame use; 200 to 300 LUTs fit). P: **fair at best** (MNIST-class only). R: **fair**. F: no.

### 6.3 Tsetlin machines and on-device learning

**Findings.** A Tsetlin machine learns conjunctive clauses over Boolean literals with teams of Tsetlin automata, each a single integer updated by increment and decrement; recognition and learning are bit manipulation. https://arxiv.org/abs/1804.01508 2026 text work reaches BERT-comparable accuracy on several text classification tasks with a fully symbolic non-negated TM bootstrapped from LLM-generated data. https://arxiv.org/abs/2604.12223 Online learning on microcontrollers: TinyOL keeps the network in flash and trains only a last layer in RAM on streaming data, and notes that offline batch training still wins with enough data and epochs. https://arxiv.org/abs/2103.08295 On-device training under 256 KB uses quantization-aware gradient scaling and sparse updates. https://arxiv.org/abs/2206.15472 In games: dynamic scripting adapts rule weights online under explicit speed, robustness and efficiency requirements for commercial game AI, and can scale difficulty to the player (Spronck et al., Machine Learning 63(3), 2006, DOI 10.1007/s10994-006-6205-6, checked via doi.org); Hunicke's Hamlet system makes the case for and evaluates dynamic difficulty adjustment (ACE 2005, DOI 10.1145/1178477.1178573, checked via doi.org). Black & White (2001) is the best-known commercial creature that learned from the player, reportedly with perceptrons for desires and decision trees for opinions (secondary sources only, e.g. https://en.wikipedia.org/wiki/Black_%26_White_(video_game); not verified against the original postmortem).

**65816 mapping [estimate].** Clause evaluation over 16 packed literals is `LDA input; AND include_mask; CMP include_mask` (about 15 CPU cycles per 16 literals per clause). A TM with 100 clauses over 128 literals is 800 word steps, about 12k CPU cycles, inside one decision budget. TM training updates are increments on 8-bit automaton states in WRAM, saved to battery SRAM. A perceptron or logistic bias update on a d = 32 int8 feature vector is 32 PPU multiplies plus adds, under 15k master clocks. Dynamic-scripting rule weights are a few dozen bytes.
**Fit.** D: **excellent for player adaptation** (adapt a bias layer or rule weights from wins and losses, persist in SRAM). R: **good** (TM over bag-of-token literals; interpretable clauses for tool choice; trainable on host, optionally adapted on device). P: poor. F: no. On-device adaptation of the LM itself (TinyOL-style last-layer updates on the head) is possible in principle but would break the bit-exact replay contract unless the update is logged and replayed; restrict it to side models.

### 6.4 Compression and filters for a ROM fact bank

**Findings.** Language Modeling Is Compression shows arithmetic coding with an LM is a lossless compressor whose length tracks log loss, and that large models compress well only when model size is ignored. https://arxiv.org/abs/2309.10668 Bellard's ts_zip (RWKV 169M int8) gets 1.084 bits per byte on enwik9 against 1.707 for xz, with symmetric cost (one forward pass per token to decode) and a coder built for bit-reproducible decoding across hardware (https://bellard.org/ts_zip/, project page). Xor filters store approximate set membership within 23% of the lower bound and binary fuse filters within 13% (8% with slower queries), both smaller than Bloom filters (44%). https://arxiv.org/abs/1912.08258 , https://arxiv.org/abs/2201.01174 Bloom's original (CACM 1970, DOI 10.1145/362686.362692, checked via doi.org).

**65816 mapping [estimate].**
| Fact-bank encoding | Bits per text byte | Decode cost | Notes |
| --- | ---: | --- | --- |
| tok512 IDs, 9 bits fixed | about 4.5 (9 / 2.01 bytes per token) | trivial | random access per line |
| Static range coder over token unigram | about 3.5 to 4 | about 200 to 400 clocks per token per symbol table search | 1 KiB table |
| Hashed order-2 context model + range coder | about 2.5 to 3 | about 1k to 3k clocks per token | ROM tables 64 to 256 KiB |
| Our LM + arithmetic coding | about 1.2 to 1.5 (arch study bpb) | one full forward pass per token (about 1 s) plus a 512-entry CDF | free if the decoded fact is prefilled into the LM anyway |
The last row is the platform-specific point: when a retrieved fact must enter the LM's context (prefill), the model already runs one forward pass per fact token, so decoding an LM-coded fact costs only the CDF and range-decoder steps. Determinism is already guaranteed by the parity discipline, which is exactly what ts_zip needs. The cost is a 512-way cumulative sum per token (about 512 adds plus an exp-table read per logit, roughly 30k to 50k clocks) and a dependency of the fact bank on the exact model revision.
**Fact guard.** A binary fuse filter with 8-bit fingerprints over canonicalized (entity, relation, value) triples uses about 9 bits per triple at a false-positive rate of 1/256; 100,000 triples are about 110 KiB of ROM. A query is a 16-bit hash (two or three PPU multiplies or a table hash), three ROM byte reads and two `EOR`s: under 1k CPU cycles. It answers "was this triple authored as true" and works only where the generation is slot-structured, which is the grammar-constrained and retrieve-and-fill path the design spec already prefers.
**Fit.** F: **excellent** (binary fuse over triples). R: indirect. D and P: no.

---

## 7. Recommendations, ordered by expected quality per console clock

1. **Adopt the bit-exact QAT contract now** (section 1.2): integer-valued GPU forward, round-half-up on magnitude, static power-of-two activation shifts frozen late, LUT nonlinearities in the forward, codes exported directly, zero-mismatch CI check. Cost on the console: negative (static shifts remove per-row multiplies). It protects every other result from the 0.8% to 1.8% code flips seen in F1.1.
2. **Token-indexed up-projection (STEM) in every FFN, indexed by token or hashed bigram.** Removes a third of FFN multiply work and adds about 128 KiB of ROM per layer (F4.1). Highest expected quality per clock among architecture changes.
3. **Keep the hashed 1+2+3-gram input tables, but re-measure at 100M to 500M tokens and seed them offline (Memory Grafting) from `tiny1m` or `stories260K`.** Treat the 0.26 bpb gain as a data-starvation artifact until shown otherwise (F4.3).
4. **2-bit for the recurrent gate projection and the output head, ternary elsewhere.** Same clocks per weight in the group-of-3 kernel; targets the path with the largest measured ternary penalty (F2.1, F2.2, F2.8). Add Tequila-style deadzone biases as a second step (F2.6).
5. **Float warm start, then ternary, with the QAT fraction from the F2.5 grid (about 0.2 at 4M tokens, 0.4 to 0.5 at 100M+), Adam state kept, and the stage-2 learning rate swept 1x to 30x.** Zero console cost (F2.2, F2.4, F2.5).
6. **Canon-style 3 or 4 tap causal convolution with residual before the mixer and before the FFN**, taps constrained to adds where possible (F3.3). Under 2% of a token.
7. **One gated-delta recall head (dk = dv = 16 or 24) instead of windowed attention as the hybrid layer, plus repetition-based recall data.** About 1% to 4% of a token for about 8 to 18 associations (F3.1, F3.2, F3.7). Keep the window head as the control.
8. **Per-family shape sweeps before any family comparison** (F2.2). Training-side only.
9. **Do not spend clocks on MTP or general early exit.** Try Token Order Prediction as a free auxiliary loss once; use early exit only on grammar-fixed steps with distilled probes (F5.1 to F5.4).
10. **Side models without multiplies:** bit-sliced logic gate networks for per-entity action decisions, Tsetlin machines for the tool router, binary fuse filters over fact triples as the hallucination guard, LM-coded fact text where it is prefilled anyway (section 6).

---

## 8. Falsifiable experiments, each under one day on one RTX 4090

All use the pinned tok512 tokenizer, a fixed held-out split scored on the **integer path** (section 1.2), 3 seeds unless stated, and a paired bootstrap over excerpts. Model sizes are 0.2M to 1.3M weights, so a 100M to 500M token run is minutes to a few hours; the limit is the scan and fake-quant kernels, not FLOPs.

**E1. Exactness and cost of the static contract.** Train B1 `c_80_3_224` twice for 100M tokens: (a) per-token absmax int8 activations with float scales (arch study recipe), (b) the section 1.2 contract (static power-of-two shifts, round-half-up, LUT sigmoid in the forward). Export (b) to the Rust integer reference.
*Metrics:* logit mismatches between trainer forward and integer reference on 500 held-out stories; held-out bpb of (b) minus (a). *Pass:* 0 mismatches and bpb cost at most 0.02 (CI upper bound). *Fail:* any mismatch (fix the contract before any other experiment), or cost above 0.04 (then try learned per-row dyadic scales on the gate and head only).

**E2. Precision allocation at equal clocks.** At B1 shape, 200M tokens: all-ternary; ternary with 2-bit gate projection; ternary with 2-bit gate and 2-bit head; all 2-bit; float reference.
*Metric:* integer-path bpb. *Decision:* adopt the cheapest arm within 0.01 of the best low-bit arm. Reject the "precision of the gate matters" hypothesis if 2-bit gate improves on all-ternary by less than 0.02 bpb (3 seeds, seed sd about 0.005). Also report the float-minus-ternary gap at 200M tokens against the 0.256 measured at 4M; if it shrinks below 0.10, the width rule question is less urgent than data.

**E3. QAT schedule.** B1 shape, 200M tokens: ternary from step 0 (lr swept 3e-3, 1e-2); float then ternary at f in {0.2, 0.45} of tokens, stage-2 peak lr in {1x, 3x, 10x} the float peak, Adam state kept, cooldown inside the ternary phase.
*Metric:* integer-path bpb. *Pass:* best switch arm beats best from-scratch arm by at least 0.02 bpb (CI lower bound above 0.005). *Fail:* under 0.01, then keep from-scratch ternary (simpler). Secondary: does the best f land within 0.15 of the F2.5 prediction (0.42 at this S)?

**E4. Recall layer.** 4-layer d96 cores, 300M tokens of TinyStories plus a synthetic name-binding stream (entity introduced before position 32, cue after position 128, 256 and 512 context): (a) 4 minGRU; (b) 3 minGRU + 1 gated-delta head dk = dv = 16; (c) 3 minGRU + 1 window-64 + 4 sinks attention layer; (d) = (b) with 10% sentence repetition in the last 20% of training.
*Metrics:* closed-set recall accuracy on 500 held-out probe items (Wilson CI), bpb, cost-model clocks. *Pass for (b):* recovers at least 50% of the (c) minus (a) recall gap at no more than 25% of (c)'s extra clocks, with bpb within 0.01 of (c). *Pass for (d):* at least 5 points recall over (b) with bpb cost at most 0.01. Also record whether recall falls with the vector-state width as F3.1 predicts (S/32).

**E5. ROM capacity per byte.** Fix ROM at about 1.5 MiB extra and train B1 cores for 500M tokens: (a) none; (b) hashed 1+2+3-gram input tables (current (d)); (c) STEM token-indexed up-projection in all layers; (d) STEM indexed by hashed bigram; (e) MoLE with 4 lookup experts; (f) (b) + (c).
*Metrics:* integer-path bpb gain over (a), divided by ROM MiB and by added (or saved) cost-model clocks; per-frequency-bucket loss. *Decision:* keep any arm whose gain is at least 0.02 bpb (CI lower bound above 0.01). Kill the n-gram input tables as default if (b) gains less than 0.03 at 500M tokens (it gained 0.262 at 4M). Prefer (c) or (d) over (b) if within 0.01, since they save clocks.

**E6. Auxiliary losses and exits.** B1 core, 200M tokens: NTP; NTP + 2-head MTP with forward curriculum; NTP + Token Order Prediction; NTP + per-layer distilled exit probes (evaluate exit only at positions whose grammar mask allows at most 4 tokens, using a synthetic slot-filling stream).
*Metrics:* integer-path bpb; for exits, fraction of layers skipped at matched top-1 agreement of at least 99% on constrained positions. *Decision:* keep MTP or TOP only if bpb improves by at least 0.005 (CI lower bound above 0); predicted from F5.1 to F5.2 that MTP fails. Keep exits only if at least 20% of layers are skipped on constrained positions at 99% agreement.

---

## 9. Bibliography (new in this report)

All arXiv entries resolved on 12 December 2026 via the arXiv API or abs page; titles matched.

**QAT and integer inference**
- Lost in the bf16 Cast: Exporting Ternary Language Models Can Revert Most Low-Learning-Rate Code Changes (2026). https://arxiv.org/abs/2610.07853
- Deterministic LLM Inference Across GPU Kernels: Power-of-Two INT8 Quantization Scales and the Limits of Tolerance-Based Conformance (2026). https://arxiv.org/abs/2609.00363
- ShiftQAT: Quantization-Aware Training for the Numerical Contract of a Fixed-Function Edge CNN Accelerator (2026). https://arxiv.org/abs/2610.21695
- Yao et al. HAWQV3: Dyadic Neural Network Quantization (2020). https://arxiv.org/abs/2011.10680
- Nagel et al. Overcoming Oscillations in Quantization-Aware Training (2022). https://arxiv.org/abs/2203.11086
- Bhalgat et al. LSQ+: Improving low-bit quantization through learnable offsets and better initialization (2020). https://arxiv.org/abs/2004.09576
- StableQAT: Stable Quantization-Aware Training at Ultra-Low Bitwidths (2026). https://arxiv.org/abs/2601.19320
- QuEST: Stable Training of LLMs with 1-Bit Weights and Activations (2025). https://arxiv.org/abs/2502.05003
- BitNet v2: Native 4-bit Activations with Hadamard Transformation for 1-bit LLMs (2025). https://arxiv.org/abs/2504.18415
- Mapping the Schedule x Bit-Width Boundary in Sub-100M Quantisation-Aware Training (2026). https://arxiv.org/abs/2605.25966
- Compute-Optimal Quantization-Aware Training (2025). https://arxiv.org/abs/2509.22935
- Scaling Law for Quantization-Aware Training (2025). https://arxiv.org/abs/2505.14302 (context only)
- Power-of-Two Quantization-Aware-Training (PoT-QAT) in Large Language Models (2026). https://arxiv.org/abs/2601.02298 (context only; PoT weights, not scales)

**Ternary at small scale**
- Nielsen, Schneider-Kamp. BitNet b1.58 Reloaded (2024), tables re-read. https://arxiv.org/abs/2407.09527
- Baseline Shape Decides the Verdict: A Controlled Re-Examination of Ternary Language Models at 60K Parameters (2026). https://arxiv.org/abs/2609.29397
- Atome LM project (2026, not peer reviewed). https://github.com/TilelliLab/atome-lm
- Continual Quantization-Aware Pre-Training (2025). https://arxiv.org/abs/2502.11895
- Tequila: Trapping-free Ternary Quantization for Large Language Models (2025). https://arxiv.org/abs/2509.23809
- Spectra 1.1: Scaling Laws and Efficient Inference for Ternary Language Models (2025). https://arxiv.org/abs/2506.23025
- Ternary Mamba: Grouped Quantization-Aware Training of W1.58A16 State Space Models (2026). https://arxiv.org/abs/2606.18114
- Yu et al. Slender-Mamba: Fully Quantized Mamba in 1.58 Bits From Head to Toe (COLING 2025). https://aclanthology.org/2025.coling-main.316/
- Breaking the 1.58-bit Barrier for Ternary LLMs (2026). https://arxiv.org/abs/2609.16338
- When are 1.58 bits enough? A Bottom-up Exploration of BitNet Quantization (2024). https://arxiv.org/abs/2411.05882 (context)
- Spectra (2024). https://arxiv.org/abs/2407.12327 (already cited; ID rechecked)

**Recurrent cores and recall**
- Eliciting the Recall Capacity of Linear Attention (2026). https://arxiv.org/abs/2611.32969
- A Systematic Analysis of Hybrid Linear Attention (2025). https://arxiv.org/abs/2507.06457
- Allen-Zhu. Physics of Language Models: Part 4.1, Architecture Design and the Magic of Canon Layers (2025). https://arxiv.org/abs/2512.17351
- Physics of Language Models: Part 4.2, Canon Layers at Scale where Synthetic Pretraining Resonates in Reality (2026). https://arxiv.org/abs/2611.24963
- Stuffed Mamba: Oversized States Lead to the Inability to Forget (2024). https://arxiv.org/abs/2410.07145
- The RNN Homunculus: Learning to Gate Long-Term Memory (2026). https://arxiv.org/abs/2610.14279
- ROTE: Benchmarking Neural Memorization on Complexity-Controlled Symbolic Sequences (2026). https://arxiv.org/abs/2609.31918
- Kalman Linear Attention (2026). https://arxiv.org/abs/2602.10743
- Jelassi et al. Repeat After Me: Transformers are Better than State Space Models at Copying (2024). https://arxiv.org/abs/2402.01032
- Hymba: A Hybrid-head Architecture for Small Language Models (2024). https://arxiv.org/abs/2411.13676 (context)

**ROM-side capacity**
- STEM: Scaling Transformers with Embedding Modules (ICLR 2026). https://arxiv.org/abs/2601.10639
- Jie et al. Mixture of Lookup Experts (ICML 2025). https://arxiv.org/abs/2503.15798
- Think Twice: The Metis-1.6 Technical Report (2026). https://arxiv.org/abs/2610.37903
- Engram small-scale replication (not peer reviewed). https://github.com/t-hertel/Engram
- FactorEngram (2026). https://arxiv.org/abs/2609.35578
- Memory Grafting: Scaling Language Model Pre-training via Offline Conditional Memory (2026). https://arxiv.org/abs/2605.20948
- Scaling Embedding Layers in Language Models (SCONE) (2025). https://arxiv.org/abs/2502.01637
- Scaling Embeddings Outperforms Scaling Experts in Language Models (2026). https://arxiv.org/abs/2601.21204
- TIDE: Every Layer Knows the Token Beneath the Context (2026). https://arxiv.org/abs/2605.06216
- MoME: Mixture-of-Memory Embeddings for Context-Aware Sparse Lookup (2026). https://arxiv.org/abs/2609.15126
- N-Grammer: Augmenting Transformers with latent n-grams (2022). https://arxiv.org/abs/2207.06366 (context)

**Multi-token prediction and early exit**
- Gloeckle et al. Better and Faster Large Language Models via Multi-token Prediction (2024). https://arxiv.org/abs/2404.19737
- Aynetdinov, Akbik. Pre-Training Curriculum for Multi-Token Prediction in Language Models (ACL 2025). https://arxiv.org/abs/2505.22757
- Predicting the Order of Upcoming Tokens Improves Language Modeling (2025). https://arxiv.org/abs/2508.19228
- Self-Distillation for Multi-Token Prediction (2026). https://arxiv.org/abs/2603.23911
- Multi-Token Prediction Done Right (2026). https://arxiv.org/abs/2610.38331
- BitSkip: An Empirical Analysis of Quantization and Early Exit Composition in Transformers (2025). https://arxiv.org/abs/2510.23766

**Multiplication-free families, on-device learning, compression, filters**
- Petersen et al. Deep Differentiable Logic Gate Networks (2022). https://arxiv.org/abs/2210.08277
- Petersen et al. Convolutional Differentiable Logic Gate Networks (2024). https://arxiv.org/abs/2411.04732
- Mind the Gap: Removing the Discretization Gap in Differentiable Logic Gate Networks (2025). https://arxiv.org/abs/2506.07500
- Light Differentiable Logic Gate Networks (2025). https://arxiv.org/abs/2510.03250
- Fully Trainable Deep Differentiable Logic Gate Networks and Lookup Table Networks (2026). https://arxiv.org/abs/2607.09399
- Recurrent Deep Differentiable Logic Gate Networks (2025). https://arxiv.org/abs/2508.06097
- From MNIST to ImageNet: Understanding the Scalability Boundaries of Differentiable Logic Gate Networks (2025). https://arxiv.org/abs/2509.25933
- ULEEN: A Novel Architecture for Ultra Low-Energy Edge Neural Networks (2023). https://arxiv.org/abs/2304.10618
- Differentiable Weightless Neural Networks (2024). https://arxiv.org/abs/2410.11112
- LogicNets (2020). https://arxiv.org/abs/2004.03021
- PolyLUT (2023). https://arxiv.org/abs/2309.02334
- Granmo. The Tsetlin Machine (2018). https://arxiv.org/abs/1804.01508
- LLM-Guided Semantic Bootstrapping for Interpretable Text Classification with Tsetlin Machines (2026). https://arxiv.org/abs/2604.12223
- TinyOL: TinyML with Online-Learning on Microcontrollers (2021). https://arxiv.org/abs/2103.08295
- Lin et al. On-Device Training Under 256KB Memory (2022). https://arxiv.org/abs/2206.15472
- Spronck et al. Adaptive game AI with dynamic scripting. Machine Learning 63(3), 2006. https://doi.org/10.1007/s10994-006-6205-6
- Hunicke. The case for dynamic difficulty adjustment in games. ACE 2005. https://doi.org/10.1145/1178477.1178573
- Deletang et al. Language Modeling Is Compression (2023). https://arxiv.org/abs/2309.10668
- Bellard. ts_zip (project page). https://bellard.org/ts_zip/
- Graf, Lemire. Xor Filters: Faster and Smaller Than Bloom and Cuckoo Filters (2019). https://arxiv.org/abs/1912.08258
- Graf, Lemire. Binary Fuse Filters: Fast and Smaller Than Xor Filters (2022). https://arxiv.org/abs/2201.01174
- Bloom. Space/time trade-offs in hash coding with allowable errors. CACM 1970. https://doi.org/10.1145/362686.362692

**Searched and not found:** any ternary minGRU or ternary linear-recurrence LM other than MatMul-free LM (already cited); any product-key memory result below 100M parameters; any MTP or early-exit result below 85M parameters; any RWKV-8 paper.
