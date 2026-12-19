# Pretraining data, scaling and distillation at tiny scale

> **Status.** Literature survey, December 12, 2026. Host-side research only: no training job was run for it, and nothing changes the ROM or the parity ladder. Each finding was shown at the scale named beside it; every judgment for our 1M to 30M models is an extrapolation to be tested by the experiments in section 7. Training rates are host GPU rates, not console speeds. Section 5a uses the trainer's measured throughput. Where this page disagrees with the [start-here page](README.md), the start-here page wins. The plan that uses this survey is [model-program.md](model-program.md).

**Scope.** Console students of 0.26M to about 30M stored parameters, 0.3M to 2.5M weights active per token, int8 today and ternary planned, a 512-piece in-house BPE (about 1.8 bytes per token on chat), context 256. Training on one RTX 4090 with the Rust (Burn) trainer, a corpus of about 3.5B tokens, and local Apache-2.0 teachers (Qwen4-35B-A3B in llama.cpp) whose tokenizer differs from ours.

**Not re-surveyed.** Everything in `docs/models/model-design-spec.md` section 9 and `docs/models/language-models.md` section 8 is treated as known. That includes Chinchilla, Kaplan, Sardana (beyond Chinchilla), Tao (vocabulary scaling), TinyStories, Textbooks Are All You Need, MiniCPM (WSD), SmolLM2, MobileLLM, MiniLLM, GKD, Kim and Rush, Hinton, Beyer (patient teacher), the capacity gap law, Mirzadeh (teacher assistant), Press and Wolf, Inan, Over-Tokenized Transformer, Scaling Laws for Precision and Low-Bit Quantization Favors Undertrained LLMs. They are referred to by name only where a new finding needs them.

**Own results used as anchors** (from `docs/models/arch-experiments.md` and the December 12 pretraining runs):
- Logit distillation from `stories260K` (same vocabulary, a teacher no bigger than the student) gave 0.025 to 0.038 bits per byte at zero inference cost. It stacked with ROM n-gram tables.
- On the current corpus, a 1.1M model reached 1.68 dev bits per byte at 0.9B tokens, and a 3.5M model reached 1.49 and was still falling.
- In the TinyStories study, every curve was still falling at 2M to 4M tokens. A 2x token increase moved the B2 int8 model from 1.637 to 1.439.

**Verification.** 50 arXiv identifiers were resolved in one batch through the arXiv API (`export.arxiv.org/api/query?id_list=...`) on December 12, 2026, and their titles matched. A further 20 or so were checked one at a time on their arXiv abstract pages, because the API began returning empty responses (rate limit). Where only the title was checked and the claim comes from the abstract alone, the entry says so. The rental prices come from two live pricing pages, fetched the same day. "Transfer" is my judgment for our setting, not a claim from the paper.

---

## 0. Short answer

1. **For console students, data and compute bind together today, and data binds first once the trainer loop is fixed.** At the measured rate a student sees about 12B tokens per GPU-day (section 5a). Model size is fixed by the console's cycle budget, not by training cost. For each target shape, the job is to train as long as the data supports. Over-trained models scale predictably (Gadre et al.). Up to about 4 epochs of repeated data is nearly as good as fresh data, and returns fade by about 16 (Muennighoff et al.). With 3.5B unique tokens, that gives a useful ceiling of roughly 10B to 14B seen tokens. For a 1.1M model that is about 10,000 tokens per parameter, which is SmolLM2-class over-training. More GPU time beyond that buys little. More good unique data buys a lot.
2. **The best use of extra compute is a same-vocabulary "big brother" teacher (30M to 100M on tok512).** Use it for logit distillation and for scoring data. Distillation pays when one teacher serves many students (Busbridge et al., Distillation Scaling Laws), and we have many: every size, the int8 and ternary variants, and the per-game fine-tunes. Our own gain from a 260K teacher was small because that teacher was tiny.
3. **Use Qwen4 for text and for selecting data, not for cross-tokenizer logits.** Rephrasing and generation gave about 3x faster pretraining in WRAP. MiniPLM-style difference sampling is tokenizer-agnostic and was shown across model families. Cross-tokenizer logit methods (ULD, DSKD, ALM, byte-interface distillation) work at 1B to 8B. Only one unreviewed 2026 paper shows them on students under 100M. They are a research bet, not a default.
4. **Use WSD or linear decay to zero, with a high-quality cooldown mix.** One long run then yields many usable checkpoints and a data-scaling curve at no extra cost (Hägele et al.). Linear decay to zero beats 10x cosine decay, and the advantage grows with tokens per parameter (Bergsma et al., Straight to Zero). Upsampling the best domain data during the final decay is a cheap, proven lever (Blakeney et al.).
5. **Hyperparameter transfer barely matters for the students, because direct sweeps are cheap.** It matters for the big brother. Use muP or CompleteP there, or simply a learning-rate sweep at 2 or 3 widths. Weight decay and warmup do much of what muP does in practice (Kosson et al. 2025).
6. **Tokenizer: the output head is the console's real cost, so optimize displayed bytes per second.** If the 512 vocabulary spends slots on byte fallback for bytes that never occur, reclaim them. SuperBPE is proven only at 200k vocabularies and should be tested, not adopted. Keep embeddings untied: ROM makes the parameter saving from tying worthless, and decoupling buys flexibility.

---

## 1. Data quality versus quantity

| # | Finding | Scale shown | Source | Transfer to Tokens4SNES |
|---|---|---|---|---|
| 1.1 | FineWeb-Edu: a classifier trained on Llama-3-70B "educational value" annotations, thresholded at 3, filters web text. It gives large gains on knowledge and reasoning benchmarks over unfiltered FineWeb at equal tokens. | Ablation models of about 1.8B on tens to hundreds of billions of tokens | Penedo et al. 2024, https://arxiv.org/abs/2406.17557 | **Medium.** Our Wikipedia 3 GB is unfiltered. A linear classifier in Rust trained on a few thousand Qwen4 or Qwen3.8 judgments (the local judge already exists) is cheap. Gains measured on MMLU-type tasks will not show at 1M to 3.5M. The likely gain for us is cleaner, more explanatory prose per token. Filter moderately (see 1.7), because we will repeat data. |
| 1.2 | DCLM: a fastText bigram classifier (positives: OpenHermes 2.5 and r/ExplainLikeImFive) beat other filters. Filtering is the single biggest lever in their benchmark. | Ablations from 412M upward; 7B on 2.6T tokens | Li et al. 2024, https://arxiv.org/abs/2406.11794 | **High as a method.** A hashed bigram linear classifier is about 100 lines of Rust. ELI5-style positives match the assistant's register. The cheap first filter for Wikipedia and Nemotron text. |
| 1.3 | Nemotron-CC: ensembles of classifiers plus synthetic rephrasing of low-quality text keep many more unique tokens at similar quality. Aimed at long-horizon training (15T tokens). | 8B on 1T to 15T tokens | Su et al. 2024, https://arxiv.org/abs/2412.02595 | **High.** Same problem as ours (a data-limited, long horizon), and part of our corpus already comes from Nemotron. Rephrase rather than discard. |
| 1.4 | Rephrasing the Web (WRAP): rephrasing C4 "like Wikipedia" or as question-answer pairs speeds pretraining about 3x and lowers perplexity. Gains come from style diversity plus real data. | 350M to 1.3B | Maini et al. 2024, https://arxiv.org/abs/2401.16380 | **High.** This is what the `assist-teach` rewrites do. Keep real text in the mix (WRAP found synthetic-only worse). The local Qwen4 server at about 270 completion tokens per second (make-your-own.md) is the bottleneck: about 23M Qwen tokens per day, or roughly 50M of our tokens. |
| 1.5 | phi-1.5: a 1.3B model trained mostly on about 30B tokens of synthetic "textbook" data rivals models 5x larger on reasoning. | 1.3B | Li et al. 2023, https://arxiv.org/abs/2309.05463 | **Medium.** Confirms the synthetic textbook direction. The license chain must be Apache-teacher-only, so the method transfers and their data does not. |
| 1.6 | SimpleStories: 2M stories each in English and Japanese, generated with parameterized diversity. It claims the smallest model that outputs grammatical text, with better sample efficiency than TinyStories. MIT license; generated by gpt-4o-mini (dataset card). | Tiny models (below TinyStories sizes) | Finke et al. 2025, https://arxiv.org/abs/2504.09184 ; card https://huggingface.co/datasets/SimpleStories/SimpleStories | **High for method, low for data.** Parameterized prompting (theme, register, vocabulary level) is the right recipe for our Qwen4 generator, and the Japanese half fits `docs/models/japanese-support.md`. The data is OpenAI-generated, so like TinyStories it is research-only under the owner's teacher policy. |
| 1.7 | Data filtering is not compute-agnostic. The best filter depends on how many times the data will be repeated: high-quality data loses utility when repeated, so aggressive filtering hurts at large compute. | CLIP-scale vision-language | Goyal et al. 2024, https://arxiv.org/abs/2404.07177 | **Medium, by analogy.** We will see each token 2 to 4 times. Keep a quality-weighted mix, not a hard top-10% cut. |
| 1.8 | Scaling Data-Constrained LMs: up to about 4 epochs of repetition is nearly as good as unique data. Returns decay, and are negligible by about 16 epochs. Code data and loosened filters help stretch the budget. | Up to 9B parameters, 900B tokens | Muennighoff et al. 2023, https://arxiv.org/abs/2305.16264 | **High.** Sets our token ceiling: 3.5B unique times 4 is about 14B useful tokens. Not tested at 1M parameters, where models are less able to memorize, so repetition may be even safer. Test it (E2). |
| 1.9 | To Repeat or Not To Repeat: multi-epoch training degrades larger models more, and dropout helps. | Up to a few billion (T5-style) | Xue et al. 2023, https://arxiv.org/abs/2305.13230 | **Medium.** Tiny models underfit, so the risk is lower. Note it for the 30M to 100M teacher. |
| 1.10 | Perplexity pruning with a 125M reference model improves downstream quality of models 30x larger and reaches baseline in fewer steps. | 125M reference, 1B to 3B trained | Ankner et al. 2024, https://arxiv.org/abs/2405.20541 | **High.** Our 1.1M or 3.5M checkpoints are the reference model. Pruning is a cheap scoring pass. |
| 1.11 | Rho-1: selective language modeling. Train only on tokens with high excess loss relative to a reference model. Large gains on math in continued pretraining. | 1B and 7B | Lin et al. 2024, https://arxiv.org/abs/2404.07965 | **Low to medium.** It needs a good reference model, and tiny students may need every token. Try it only in the cooldown phase. |
| 1.12 | Domain upsampling in the last 10% to 20% of training gives several points on MMLU and GSM8K at no extra cost. It is also a cheap way to measure a dataset's utility. | 7B, 1T tokens | Blakeney et al. 2024, https://arxiv.org/abs/2406.03476 | **High.** Upsample chat, assistant-format and the best Qwen rewrites during the WSD cooldown. Already consistent with "reply-only loss" in the current branch. |
| 1.13 | Data Mixing Laws: loss on each domain is predictable as a function of the mixture, fitted from small runs. | Up to 1B | Ye et al. 2024, https://arxiv.org/abs/2403.16952 | **Medium.** Our mix has only 3 to 4 components, so a 6 to 9 point mixture sweep at 1.1M on 200M tokens is a direct substitute. |
| 1.14 | Second BabyLM Challenge: the best submissions changed the training data and the objective. Performance tracked training FLOPs closely. | 10M to 100M words | Hu et al. 2024, https://arxiv.org/abs/2412.05149 | **Medium.** Small-data regime evidence that data choices dominate clever curricula. |
| 1.15 | On TinyStories, data quality mattered more than quantity. Small duplication was harmless; 100% duplication collapsed accuracy. | Small LMs (sizes not given in the abstract) | Sajith and Kathala 2024, https://arxiv.org/abs/2411.15821 | **Low** (weak study). Consistent with 1.8. |
| 1.16 | Dataset scaling in a tiny attention-only decoder: about 30% of the data gave about 90% of full-data token accuracy, with smooth diminishing returns. | Tiny decoder (size not given in the abstract) | Wiegand et al. 2026, https://arxiv.org/abs/2604.09389 | **Low.** Token accuracy hides the tail. A reminder to read bits per byte, not accuracy. |

### Optimal tokens per parameter when inference cost dominates

Chinchilla's 20 tokens per parameter is irrelevant here. Sardana et al. (already cited) show the optimum moves toward smaller, longer-trained models as inference demand grows. For a console model, inference demand is effectively infinite, and the size is fixed by cycles anyway. Two newer results make "train as long as data allows" safe:

- **Gadre et al. 2024**, https://arxiv.org/abs/2403.08540 : 104 models from 0.011B to 6.9B. Loss stays predictable under heavy over-training (for example, 32x past compute-optimal), and fits from runs using about 300x less compute predicted the large runs. *Transfer: high.* Fit `L(N, D)` from short runs and extrapolate to choose the stopping point.
- **Besiroglu et al. 2024**, https://arxiv.org/abs/2404.10102 : refitting the Chinchilla data showed the original parametric fit was unreliable (too-narrow intervals, optimizer issues). *Transfer: high for method.* Fit with a Huber loss and bootstrap the intervals. Do not trust a 3-point fit.

Implication for our sizes (one epoch of 3.5B unique tokens; up to about 4 epochs per Muennighoff):

| Active params | 1 epoch (3.5B) TPP | 4 epochs (14B) TPP | Comment |
|---|---:|---:|---|
| 0.3M | about 11,700 | about 47,000 | Data saturates the model long before 14B; extrapolate first |
| 1.1M | about 3,200 | about 12,700 | Similar ratio to SmolLM2-135M (2T tokens, about 15,000 TPP) |
| 3.5M | about 1,000 | about 4,000 | Measured loss still falling at 0.9B; all 14B probably useful |
| 30M stored, 2.5M active | n/a | n/a | ROM tables (n-gram, experts) are params without compute; count active params for compute and total for capacity |

Precision interaction (already-cited work): over-trained models are more sensitive to post-training quantization. Since we will over-train, ternary must be trained (QAT) for the whole run or a long final phase, not applied afterward.

---

## 2. Scaling-law fitting and hyperparameter transfer at tiny scale

| # | Finding | Scale shown | Source | Transfer |
|---|---|---|---|---|
| 2.1 | A constant learning rate plus a short cooldown (WSD) matches cosine, and one run can be cooled down from several checkpoints to get a whole data-scaling curve. Stochastic weight averaging helps along the trajectory for free. | Small and medium LMs | Hägele et al. 2024, https://arxiv.org/abs/2405.18392 | **Very high.** One run per shape gives the `L(D)` curve. That is our cheapest scaling-law tool. |
| 2.2 | River-valley view of WSD: the stable phase makes hidden progress that the cooldown reveals. Proposes WSD-S, which reuses decayed checkpoints. | Sub-billion to about 1B | Wen et al. 2024, https://arxiv.org/abs/2410.05192 | **High.** Justifies branching cooldowns off the main run. |
| 2.3 | Cooldown shape is a bias-variance trade-off. Balanced shapes (for example 1-sqrt) win, and higher AdamW beta2 during cooldown consistently helps. | Transformers (scale not given in the abstract) | Dremov et al. 2025, https://arxiv.org/abs/2508.01483 | **High.** Two free knobs for the cooldown branch. |
| 2.4 | Linear decay to zero (D2Z) beats 10x cosine decay. A 610M model at 80 TPP with D2Z beat 200 TPP with 10x decay, about 60% compute saved. The gain grows with TPP. | 610M; argued for 7B | Bergsma et al. 2025, https://arxiv.org/abs/2502.15938 | **High.** We are at 1,000 to 10,000 TPP, so decay fully to zero. |
| 2.5 | Optimal learning rate falls as the token horizon grows; a scaling law in horizon. | Up to about 7B | Bjorck et al. 2024, https://arxiv.org/abs/2409.19913 | **High.** Learning rates swept on 200M-token runs will be too high for 10B-token runs. Sweep at two horizons and extrapolate. |
| 2.6 | Step Law: optimal learning rate is a power law in N and D; optimal batch size depends mainly on D. Fit from about 3,700 runs. | Up to about 1B dense plus MoE | Li et al. 2025, https://arxiv.org/abs/2503.04715 | **Medium.** The fitted constants will not carry to 1M, but the functional form does. |
| 2.7 | Critical batch size grows mainly with data size, not model size. | 85M to 1.2B | Zhang et al. 2024, https://arxiv.org/abs/2410.21676 | **High.** Small models do not need small batches per se. The batch can grow over a long run. |
| 2.8 | Small batches, down to 1, train stably and are equal or better per FLOP if Adam beta2 is scaled to keep its half-life fixed in tokens. Gradient accumulation is wasteful on one device. | LMs (sizes in the full paper) | Marek et al. 2025, https://arxiv.org/abs/2507.07101 | **High.** On one 4090, prefer a modest batch with a beta2 half-life rule over accumulation. |
| 2.9 | Power Lines: the AdamW timescale `B/(eta * lambda * D)` has a roughly constant optimum; optimal batch follows a power law in D. | Up to about 3B (Cerebras) | Bergsma et al. 2025, https://arxiv.org/abs/2505.13738 | **High.** When run length changes 10x, rescale weight decay to keep the timescale, not the lambda. |
| 2.10 | Kaplan and Chinchilla disagree because of last-layer FLOPs, warmup and untuned AdamW. Small models need tuned beta2 at small batch. | 5M to 900M | Porian et al. 2024, https://arxiv.org/abs/2406.19146 | **Very high.** At 1M, the 512 x d head is a large share of compute. Count it in N and C, and tune beta2. |
| 2.11 | Small-scale proxies: instabilities at large scale (attention logit growth, output logit divergence) reproduce in small models at high learning rate. qk-layernorm and z-loss fix them. Learning-rate sensitivity is a useful summary metric. | Small proxies to about 1B | Wortsman et al. 2023, https://arxiv.org/abs/2309.14322 | **Medium.** Relevant to the int8 and ternary paths, where logit scale matters for the integer softmax. |
| 2.12 | muP (Tensor Programs V): zero-shot hyperparameter transfer across width. | Up to 6.7B | Yang et al. 2022, https://arxiv.org/abs/2203.03466 | **Medium.** Students are cheap enough to sweep directly. Use it for the big brother. |
| 2.13 | u-muP: unit scaling plus muP. Hyperparameters become nearly independent, with good defaults and easy low precision. | Up to about 7B | Blake et al. 2024, https://arxiv.org/abs/2407.17465 | **Medium.** Attractive with int8 and ternary QAT, because unit-scaled tensors make static scales easier. Unproven for ternary. |
| 2.14 | CompleteP (depth parameterization with alpha = 1) gives learning-rate transfer across depth and 12% to 34% compute savings over muP. | Up to about 1.5B | Dey et al. 2025, https://arxiv.org/abs/2505.01618 | **Medium.** Useful if depth sweeps (3 to 8 layers) are planned. |
| 2.15 | All parameterizations (standard, NTK, muP, mean-field) transfer if per-layer learning-rate constants are tuned. Adam epsilon matters; Adam-atan2 removes it. | Up to about 27B | Everett et al. 2024, https://arxiv.org/abs/2407.05872 | **Medium.** Standard parameterization with a per-layer embedding learning rate is fine for us. |
| 2.16 | In practice, muP's alignment assumptions hold only early in training. Afterwards, weight decay keeps updates stable across width. muP mostly acts as an implicit warmup. | LLM training (ICLR 2026) | Kosson et al. 2025, https://arxiv.org/abs/2510.19093 | **High.** Supports the cheap route: standard parameterization, independent weight decay, a longer warmup, and a sweep at 2 widths. |
| 2.17 | Empirical study of muP transfer: it works in most tested cases, with exceptions for some architectural variants. | Up to 10B | Lingle 2024, https://arxiv.org/abs/2404.05728 (title verified via arXiv search only) | **Low.** Background. |
| 2.18 | DeepSeek LLM fitted optimal learning rate and batch size as power laws of compute. | Up to 67B | DeepSeek-AI 2024, https://arxiv.org/abs/2401.02954 | **Low.** Shows the form only. |

**A minimal sweep for us.** Fix the console shape. Then:
1. A learning-rate sweep (5 values, 2x apart) at 200M tokens on 2 widths (for example 1.1M and 3.5M), with standard parameterization, independent weight decay and a 1% to 2% warmup.
2. One long WSD run per shape at the best learning rate, scaled down per Bjorck et al.
3. Cooldown branches at 0.25B, 0.5B, 1B, 2B and 4B tokens. Fit `L(D) = E + B / D^beta` with a Huber loss and bootstrap intervals.
4. Stop or continue based on the extrapolated gain per extra GPU-hour.

That is about 10 short runs plus 1 long run per shape, and it answers the tokens-per-parameter question with our data and our quantization.

---

## 3. Knowledge distillation into tiny students

### 3a. Theory and scaling of distillation

| # | Finding | Scale shown | Source | Transfer |
|---|---|---|---|---|
| 3.1 | Distillation Scaling Laws: student loss is predictable from student size, tokens and teacher loss. Distillation beats supervised training when the teacher already exists or serves many students, up to a student compute level that grows with student size. If the teacher is trained for one student only, supervised training is generally better. Very strong teachers can give worse students (a capacity gap shows up in the fits). | Students roughly 0.1B to 12B | Busbridge et al. 2025, https://arxiv.org/abs/2502.08606 | **Very high as a decision rule.** We distill many students (sizes, int8 and ternary, the assistant, per-game fine-tunes) from one teacher, which is the regime where distillation wins. Our students are compute-unconstrained but data-constrained, and KD effectively adds information per token. Expect the gain to persist longer than their compute-limited analysis implies (an extrapolation, untested). |
| 3.2 | Pre-training distillation design space: logits truncated (top-p plus top-k) and stored offline work. Larger students gain more. An average gain of about 1.6% on benchmarks. | GLM-4-9B teacher to 1.9B student | Peng et al. 2024, https://arxiv.org/abs/2410.16215 | **Medium.** Offline sparse logits are practical. With V = 512, full logits are already cheap to store (see 3.4). |
| 3.3 | MiniPLM: difference sampling. Keep documents with the highest `log p_teacher(x) - log p_ref(x)`, using a small reference model. Teacher inference runs offline once and serves any number of students; it works across tokenizers and families (Qwen teacher to Llama and Mamba students). The 500M student matched vanilla KD with 2.2x less compute; about 2.4x data saving in the data-limited setting (alpha = 0.25, 4 epochs). | Teacher 1.8B, reference 104M, students 140M to 1.2B, The Pile | Gu et al. 2024, https://arxiv.org/abs/2410.17215 (numbers from the HTML version) | **Very high.** It is the only teacher-quality method here that is tokenizer-agnostic and offline, and it targets the data-limited, multi-epoch regime we are in. The teacher can be our tok512 big brother, or Qwen4 scoring document likelihood (prefill is much faster than generation, but at 3.5B tokens it is still days on the 4090: run on a subsample). |
| 3.4 | Sparse logit sampling: importance-sampled random logits give unbiased gradients, while top-k caching is biased and miscalibrates the student. | 300M to 3B students | Anshumann et al. 2025, https://arxiv.org/abs/2503.16870 | **Medium.** For V = 512, a 30M teacher running online in the same trainer avoids storage altogether. For offline storage, use sampled logits (about 32 per token, about 100 bytes per token) instead of top-k. |
| 3.5 | Teacher hacking: with a fixed offline dataset, the student over-fits the teacher's flaws. Online generation and data diversity prevent it. | Controlled oracle, teacher and student setup | Tiapkin et al. 2025, https://arxiv.org/abs/2502.02671 | **High.** Do not distill for many epochs over a small teacher-generated set. Distill on the full, diverse 3.5B corpus. |
| 3.6 | Forward-KL distillation helps reasoning and recall in pretraining, but in mid-training it slows factual recall. "Switch Distillation" distills only where teacher entropy is low and uses CE elsewhere. | Post-trained teachers; sizes in the full paper | He et al. 2026, https://arxiv.org/abs/2609.01532 | **Medium.** Cheap to implement in our loss: an entropy-gated KD weight. Worth one ablation. |
| 3.7 | Small Models Struggle to Learn from Strong Reasoners: students of 3B or less learn better from shorter chains of thought or smaller teachers. Mixing helps. | Students of 3B or less | Li et al. 2025, https://arxiv.org/abs/2502.12143 | **High in spirit.** Rewrite Qwen4 output to a short, plain register before training (SimpleStories-style vocabulary control). |
| 3.8 | Gemma 2: the 2B and 9B models were trained with logit KD from a larger teacher on far more tokens than compute-optimal. | 2B and 9B | Gemma Team 2024, https://arxiv.org/abs/2408.00118 | **Medium.** Industrial evidence for "KD plus over-training" for small deployable models. |
| 3.9 | DistiLLM: skew KL plus adaptive off-policy student data, faster and better than MiniLLM and GKD. | GPT-2, OPT and others up to a few billion | Ko et al. 2024, https://arxiv.org/abs/2402.03898 | **Low to medium.** Relevant only for the assistant's instruction phase. |
| 3.10 | The capacity gap in CoT distillation, revisited in a practical setting. | Reasoning LMs | Kajitsuka et al. 2026, https://arxiv.org/abs/2604.08880 (title verified via arXiv search only) | **Low.** Background for choosing the teacher size. |
| 3.11 | On-policy mid-training distillation (beyond passive imitation), and PA1-OPD: one-step prefix-augmented on-policy distillation for pretraining. | Not checked | https://arxiv.org/abs/2611.13855 , https://arxiv.org/abs/2610.19601 (titles verified via arXiv search only) | **Low now.** On-policy KD needs student sampling, which is cheap for our models but adds a loop. Revisit after offline KD works. |

### 3b. Cross-tokenizer distillation (teacher tokenizer differs from ours)

| # | Finding | Scale shown | Source | Transfer |
|---|---|---|---|---|
| 3.12 | ULD: an optimal-transport loss over sorted probability vectors, needing no vocabulary mapping. | Students about 0.1B to 1B, task-specific | Boizard et al. 2024, https://arxiv.org/abs/2402.12030 | **Low.** Discards token identity. With a 512 vocabulary against a 150k+ teacher vocabulary, the sorted-mass signal is weak. |
| 3.13 | DSKD: projectors put teacher and student into one output space, and cross-model attention aligns tokens across tokenizers. | GPT-2 and TinyLLaMA-class students | Zhang et al. 2024, https://arxiv.org/abs/2406.17328 | **Low to medium.** It needs teacher hidden states online. Qwen4 in llama.cpp does not expose them easily. |
| 3.14 | MinED alignment (from FuseLLM): match tokens across tokenizers by minimum edit distance, then fuse distributions. | 7B | Wan et al. 2024, https://arxiv.org/abs/2401.10491 | **Low.** Built for vocabularies of similar size. |
| 3.15 | Multi-level OT for cross-tokenizer KD (token and sequence levels). | Up to about 7B | Cui et al. 2024, https://arxiv.org/abs/2412.14528 | **Low.** |
| 3.16 | Contextual dynamic mapping (CDM): context-aware token alignment between vocabularies. | About 1B to 7B | Chen et al. 2025, https://arxiv.org/abs/2502.11104 | **Low.** |
| 3.17 | ALM: approximate likelihood matching over aligned text chunks. It enables cross-tokenizer distillation, including to byte-level students, and tokenizer transfer. | 1B to 8B class | Minixhofer et al. 2025, https://arxiv.org/abs/2503.20083 | **Medium.** The principled method: compare likelihoods of the same byte spans. Our tokens are short (about 1.8 bytes), so most Qwen tokens span 2 to 3 of ours, and chunk alignment is tractable. |
| 3.18 | Byte-Level Distillation (BLD): convert the teacher's distribution to next-byte probabilities and add a small byte head to the student. Competitive with or better than more complex methods, but not on every task. | 1B to 8B | Singh et al. 2026, https://arxiv.org/abs/2604.07466 | **Medium.** A byte head on the host-side student is training-only (dropped at export), so it costs nothing on the console. Computing teacher next-byte marginals requires the teacher's top-k logits per position, which llama.cpp can return. |
| 3.19 | Offline cross-tokenizer distillation on a UTF-8 byte clock: precompute teacher logits (top-64 PCA modes, INT4, about 110 bytes per token) and align on byte positions. Students of 86.7M (GPT-2) and 54.7M (byte-level, 260 vocabulary): perplexity 150.1 to 134.8 over 3 seeds. A same-tokenizer 124M teacher recovered about 85% of the gain; the 3B cross-tokenizer teacher added a little more. | Students of 55M to 87M; teachers 3B to 14B | Komireddy 2026, https://arxiv.org/abs/2611.39489 | **Medium, unreviewed, single author.** The only evidence at near-tiny scale. Its finding that a small same-tokenizer teacher recovers most of the gain directly supports the big-brother plan. |
| 3.20 | Further 2026 cross-tokenizer work, mostly on-policy: byte-prefix marginalization, SimCT, X-Token, CSD, dual-vocabulary models, sequence alignment maximization. | Mostly 1B and up | https://arxiv.org/abs/2607.22334 , https://arxiv.org/abs/2605.07711 , https://arxiv.org/abs/2605.21699 , https://arxiv.org/abs/2610.28895 , https://arxiv.org/abs/2609.33816 , https://arxiv.org/abs/2612.16905 (titles verified via arXiv search only) | **Low now.** An active field with no consensus. BLD's authors call cross-tokenizer distillation "an open problem". |

### Which gives the largest gain at our scale

Ranked by expected bits per byte per unit of effort. These are my judgments, to be tested by E3 to E5.

1. **Better data from the teacher (sequence-level).** WRAP-style rewrites and parameterized generation (SimpleStories, phi-1.5). We already do this. The cost is the 270 tok/s generator.
2. **Same-vocabulary big-brother logit KD.** A 30M to 100M tok512 model trained on the corpus plus Qwen text, then online forward-KL into every student. Supporting evidence: Busbridge's many-students regime, our own +0.025 to 0.038 from a teacher only 1x the student's size, the byte-clock paper's 85% from a same-tokenizer teacher, and Gemma 2. The capacity gap means 10M to 30M may beat 100M for a 1M student. Test it.
3. **MiniPLM difference sampling.** Tokenizer-agnostic and offline, and it serves every student. It helps exactly in the data-limited, multi-epoch regime.
4. **Cross-tokenizer logit KD from Qwen4.** Highest ceiling, weakest evidence at our scale, and highest engineering cost. Treat it as a research track.

The teacher-assistant chain (Qwen4 to text, to big brother, to students) is the existing Mirzadeh result and fits naturally.

---

## 4. Tokenizer and vocabulary for tiny models

| # | Finding | Scale shown | Source | Transfer |
|---|---|---|---|---|
| 4.1 | Larger vocabularies improve LMs (English and Japanese), and vocabulary can be swapped during continual training. | Mid-size models | Takase et al. 2024, https://arxiv.org/abs/2406.16508 | **Low to medium.** The opposite pressure applies on the console: the head costs `V x d` per token. Tao et al. (already cited) predict small optimal vocabularies for tiny non-embedding parameter counts. |
| 4.2 | Tokenizer choice measurably changes downstream quality and training cost, especially across languages. | 2.6B | Ali et al. 2023, https://arxiv.org/abs/2310.08754 | **Medium.** Do not change the tokenizer without re-measuring bits per byte. |
| 4.3 | Byte-level BPE: a 256-byte base alphabet means no unknown tokens and no separate fallback table. | NMT | Wang et al. 2019, https://arxiv.org/abs/1909.03341 | **High, conditional.** The stock tok512 reserves byte-fallback IDs (docs/math.md: unknown scalars use one ID per byte) on top of character pieces, so many of the 512 slots are bytes that never occur in English chat. If the in-house vocabulary does the same, dropping unused byte IDs (control characters, invalid UTF-8 leads) could free about 100 or more slots for merges at the same head cost. Measure it first: count byte-ID usage in the corpus. |
| 4.4 | SuperBPE: a second BPE stage that merges across whitespace into "superwords". At 200k vocabulary, 8B: up to 33% fewer tokens, +4.0 points on average over 30 tasks, 27% less inference compute. | 8B, 200k vocabulary | Liu et al. 2025, https://arxiv.org/abs/2503.13423 | **Uncertain.** At 512 slots every superword evicts a subword. For a domain chat model with formulaic phrases, a few dozen superwords could raise bytes per token. That is a direct console speedup, because each token is about 1 s. Test it (E6). |
| 4.5 | Boundless BPE: merges across pre-token boundaries, giving more uniform token frequencies. | Up to about 1B | Schmidt et al. 2025, https://arxiv.org/abs/2504.00178 | Same as 4.4. |
| 4.6 | Byte Latent Transformer: dynamic byte patches scale better than tokens at fixed inference FLOPs. | Up to 8B | Pagnoni et al. 2024, https://arxiv.org/abs/2412.09871 | **Low.** Needs an encoder and decoder per patch, which costs more cycles per output byte on a 65816. |
| 4.7 | Decoupling input and output embeddings lets each be sized independently. A larger output embedding helps transfer, and the parameters can be reallocated. | mBERT-class | Chung et al. 2020, https://arxiv.org/abs/2010.12821 | **High.** On the console, input embeddings are ROM lookups (free compute), and the head is the cost. Untie (already the arch-experiments default) and test an int8 head against a ternary one. The Over-Tokenized Transformer (already cited) says input vocabulary is worth scaling independently. Our ROM n-gram tables are exactly that. |

**Tied versus untied.** The classic results (Press and Wolf; Inan; MobileLLM, all already cited) favor tying when parameters are scarce. On the cartridge, stored parameters are cheap (ROM) and active compute is scarce, so tying's benefit vanishes and its cost (one matrix forced to serve two roles at different precisions) remains. Keep embeddings untied.

**Vocabulary objective.** For the console, measure displayed bytes per second at fixed bits per byte: `(bytes/token) / (cycles of body plus V x d head)`. At d = 96 and V = 512, the head is about 49K weights against a body of about 0.35M, roughly 14% of per-token work. Doubling V to 1,024 adds about 14% cost. That pays only if bytes per token rises more than about 14% (for example 1.8 to 2.05). Test it (E6).

---

## 5. Compute-frugal planning

### 5a. What a fixed 4090 budget buys

**Measured throughput (host GPU training rate, not a console speed).** On the RTX 4090 with the Burn CUDA backend at batch 256 x 256 tokens, the 1.1M transformer trains at about 143K tokens per second and the 3.5M at about 129K (pretraining runs of December 12, 2026). The step time barely depends on model size, so the loop is bound by kernel launches and host syncs, not FLOPs ([rust-tooling.md](rust-tooling.md) section 2). A FLOP count (`6 x N_active` per token at 5% to 15% of the card's tensor peak) would allow about 10 times more for the students, and that is the headroom the loop fixes are after. The teacher rows are FLOP estimates.

| Model (active) | Tokens per GPU-day | Basis |
|---|---:|---|
| 1.1M | about 12.4B | measured |
| 3.5M | about 11.1B | measured |
| 30M (big brother) | about 4B to 12B | estimate, 8 to 25 TFLOPS effective |
| 100M (big brother) | about 1.2B to 3.6B | estimate, 8 to 25 TFLOPS effective |

So today **a console student needs a little over one GPU-day for our 14B useful tokens**. Compute and data bind together. If the loop fixes deliver the 2 to 5 times that looks plausible, students become data-bound, and the constraints are data, teacher generation (about 23M Qwen tokens per day locally) and teacher training.

Plans at the measured student rate:

| Budget | Plan |
|---|---|
| **1 GPU-day** | A learning-rate sweep at 2 widths (about 10 runs of 200M tokens). One WSD run of the production student shape to the full 3.5B-token epoch, with cooldown branches at 0.25B to 3.5B. A data-mix check: the last 10% upsampled with chat and rewrites. No teacher. Expected outcome: the `L(D)` curve and the stopping point for this data. |
| **7 GPU-days** | All of the above for 3 student shapes (for example 0.3M, 1.1M, 3.5M, int8 and ternary QAT). Train a 30M tok512 big brother on about 10B tokens (3 epochs), about 1 to 3 days. Distill all students online from it on 2 to 4 epochs. Run MiniPLM difference sampling with the big brother as teacher and the 1.1M as reference. Keep the local Qwen4 generator running on other days (about 23M Qwen tokens per day). |
| **30 GPU-days** | Add a 100M big brother on 10B to 14B tokens, about 4 to 12 days, and compare it with the 30M for the capacity gap. About 15 to 20 days of interleaved Qwen4 generation (about 0.4B to 0.5B Qwen tokens, about 1B of ours, about 30% new unique data). Re-train students on the enlarged corpus with KD. A vocabulary study (E6) and per-game fine-tunes. |

The data mix that maximizes quality, by the evidence above:
- the whole 3.5B corpus, lightly classifier-filtered (drop the bottom 10% to 20%, not a top-10% cut), for 3 to 4 epochs;
- teacher rewrites of the weakest quarter of Wikipedia and Nemotron text (WRAP or Nemotron-CC style), not discards;
- chat and assistant data plus the best rewrites upsampled 3x to 5x in the final 10% to 20% decay.

### 5b. What benefits from bigger rented compute, and what does not

**Benefits:**
1. **Teacher data generation.** This is the binding constraint locally: llama.cpp manages about 270 tok/s on a 35B-A3B model at 4-bit. A rented H100 with a batched server (vLLM or SGLang class, at BF16 or FP8) is commonly reported at several thousand output tokens per second for a 3B-active MoE [estimate, not measured here]. That is plausibly 10x to 30x the local rate. It is also the only step whose output, new unique text, the 4090 cannot cheaply substitute for.
2. **A 100M to 300M same-vocabulary big brother.** Only if the 30M teacher shows a clear gain that grows with teacher size (E3). Otherwise the capacity gap says not to bother.
3. **Massive sweeps.** Only if many independent short runs are needed fast. Usually not worth it: rent cheap 4090s instead of H100s (see 5c).

**Does not benefit:**
- Training the console students. They are tiny, utilization is low, and an H100's advantage shrinks for small matrices. Data-bound, as computed above.
- Evaluation, export, emulator parity.
- Cross-tokenizer logit KD. The research risk is the bottleneck, not FLOPs.

### 5c. Rental prices (late 2026) and what 50 to 500 USD buys

Prices fetched December 12, 2026:
- gpuperhour.com (latest observation 2026-12-13 UTC, secure on-demand): H100 SXM cheapest $2.90/h, 30-day median $3.83/h; H100 PCIe $2.70 and $3.34; A100 80GB SXM $1.12 and $1.64; RTX 4090 $0.47 and $0.64; L40S $0.97 and $1.47. https://gpuperhour.com/
- Economize (updated 10 December 2026): H100 80GB median on-demand $4.94/h; A100 80GB overall median $3.11/h. https://www.economize.cloud/resources/gpu/pricing/
- Search summaries also report late-2026 increases (for example, some providers moving from about $2.99 to $3.99 to $4.39/h for H100 SXM). Treat $3 to $5 per H100-hour as the realistic range.

What it buys (assuming an H100 is about 3x to 6x a 4090 for 30M to 300M training and for batched generation; an estimate):

| Spend | H100 hours at $3 to $5 | Roughly equals on our 4090 | Best use |
|---|---:|---|---|
| $50 | 10 to 17 | 1.5 to 4 GPU-days | **One** batched generation job with an Apache teacher: plausibly 50M to 200M teacher tokens [estimate], against about 23M per day locally. Or about 80 to 100 hours of rented 4090s for a parallel sweep. |
| $500 | 100 to 170 | 2 to 4 GPU-weeks | 0.5B to 2B teacher tokens [estimate] (unique data growth of 15% to 60%), plus a 100M to 300M big brother on about 10B tokens. |

Caveats:
- Decision D23 allows no hosted or paid teacher calls for now and caps any later approved hosted teacher spend at 50 US dollars in total. Rented compute of any kind is a new spend and needs explicit owner approval. Local first, and spend only on something that will not need redoing.
- The highest-value, lowest-redo-risk use is generation with the already-validated teacher and prompts. The generation pipeline should be frozen and judged on a local pilot first.

### 5d. Cheap tricks that substitute for compute

1. **WSD with cooldown branches.** One run gives every checkpoint length and a data-scaling curve (Hägele; Wen; Dremov: higher beta2 in cooldown). Also average the last checkpoints (SWA, Hägele), which is free.
2. **Decay to zero, linearly.** Free quality at high TPP (Bergsma, Straight to Zero).
3. **Repeat data up to about 4 epochs before generating more.** Muennighoff. Do not exceed about 8 epochs on any single source. Never repeat teacher-generated text many times (teacher hacking, Tiapkin).
4. **Extrapolate instead of running to the end.** Fit `L(D)` on cooldown branches and stop when the predicted gain per GPU-day falls below a threshold (Gadre; Besiroglu's fitting cautions).
5. **Grow instead of training from scratch.**
   - G_stack (depthwise stacking of a smaller trained model) reached the same loss with about 54.6% fewer tokens at 7B (Du et al. 2024, https://arxiv.org/abs/2405.15319).
   - LiGO learns a linear growth map from a small to a large model, saving up to 50% of compute (Wang et al. 2023, https://arxiv.org/abs/2303.00980).
   - For us: grow the 1.1M into the 3.5M, and the 30M big brother into the 100M. Unproven below 100M, so check it against a from-scratch run once (E4 option).
6. **Upcycle dense to experts.** Sparse upcycling initializes MoE experts from a dense checkpoint (Komatsuzaki et al. 2022, https://arxiv.org/abs/2212.05055). It maps directly onto the spec's "game-state-routed FFN experts in ROM": train one dense FFN, copy it into the experts, then fine-tune per routing.
7. **Small batch, no gradient accumulation,** with beta2 set by half-life (Marek). Rescale weight decay with run length (Power Lines).
8. **Amortize teacher work.** MiniPLM scores and sampled logits are computed once and reused by every student. An online 30M teacher costs about `2 x 30M` FLOPs per token, about 3x to 10x a student's training step. That is acceptable, since students are not the bottleneck.

---

## 6. Recommendations

1. **Train every console student to data exhaustion, not to a ratio.** Target 3 to 4 epochs of the 3.5B corpus (10B to 14B seen tokens). Use WSD or linear decay to zero, with cooldown branches every doubling of tokens. Pick the stopping point from a fitted `L(D)`.
2. **Switch the schedule** to warmup, then constant, then linear decay to zero over the last 15% to 20%, with beta2 raised in the cooldown. Keep the last-checkpoint average. Measure the gain once against the current cosine-to-10% (E1).
3. **Build the same-vocabulary big brother.** Start with 30M on tok512, trained on the full corpus plus Qwen text. Distill online into all students with forward KL (alpha 0.5, T = 1, matching the existing loss). Add an entropy-gated variant (Switch Distillation) as one ablation. Go to 100M only if E3 shows teacher size still pays.
4. **Use Qwen4 for text, not logits.** Continue parameterized generation in a plain, short register (SimpleStories style, short answers per Li et al. 2025). Rewrite the weakest 20% to 30% of Wikipedia and Nemotron documents instead of discarding them. Keep generated text below about 4 epochs.
5. **Add MiniPLM difference sampling as the data selector.** Teacher: the big brother (or a Qwen4 likelihood pass on a subsample). Reference: the 1.1M student. Keep the top 25% to 50% and train for more epochs on the selected pool.
6. **Add a cheap Rust quality classifier** (hashed n-gram linear model, DCLM style), trained on a few thousand local-judge labels. Use it to down-weight, not hard-drop, the bottom 10% to 20%. Use its top slice plus chat for the cooldown upsampling.
7. **Keep the sweep minimal:** standard parameterization, independent weight decay, a learning-rate sweep at 2 widths and 2 horizons, then extrapolate the learning rate down for long runs (Bjorck). Reserve muP or CompleteP for the big brother if it grows past 100M.
8. **Measure byte-ID usage in the 512 vocabulary.** Reclaim unused byte slots for merges. Evaluate V in {384, 512, 768, 1024}, and a SuperBPE-style second stage, on displayed bytes per second at fixed bits per byte. Keep embeddings untied.
9. **Treat cross-tokenizer logit KD as a research track.** If attempted, start with the byte-interface approach (BLD, or the offline byte clock), with Qwen4 top-k logits from llama.cpp on a 50M-token subsample. Compare against the big brother at equal effort.
10. **Spend rented money, if the owner approves, only on batched teacher generation.** Use a frozen, locally piloted prompt set. That is the one step the 4090 cannot match and whose output never needs redoing. Do not rent for student training.

---

## 7. Falsifiable experiments (each under one day on the RTX 4090)

All experiments use the existing hash dev split, score in float dev bits per byte (`score` verb), and use at least 2 seeds per arm. Seed sd on comparable runs was 0.003 to 0.012 nats. The thresholds below are at least 3x that.

**E1. WSD and decay to zero against cosine, and extrapolation.**
- Setup: 1.1M production shape, 2B tokens. Arm A: cosine to 10%. Arm B: WSD with linear decay to zero over the last 20%, and cooldown branches from the stable phase at 0.25B, 0.5B and 1B.
- Metric: final dev bits per byte, and prediction error of `L(2B)` from a fit on the three branch points.
- Pass: B is at least 0.01 bpb better than A, and the extrapolation error is at most 0.01 bpb.
- Falsified if B is worse than A by more than 0.005, or the extrapolation error exceeds 0.03.
- Scaled local run: two seeds, 0.92B tokens on the CC BY 4.0 pilot corpus. B was lower by 0.0148 and 0.0149 bits per byte at the full length, and a fit on three branch points predicted the final score within 0.0003. Passed at this scale. See [assistant.md](assistant.md#schedule-comparison-on-the-pilot-corpus-128). The 2B-token form has not been run.

**E2. Repetition tolerance at tiny scale.**
- Setup: 1.1M, 2B tokens seen in every arm. Unique pools of 2B (1 epoch), 0.5B (4 epochs) and 0.125B (16 epochs), drawn from the same mix.
- Metric: dev bits per byte.
- Prediction from Muennighoff: the 4-epoch arm is within 0.01 bpb of 1 epoch, and the 16-epoch arm is worse by at least 0.03.
- Falsified if 4 epochs is worse by more than 0.02 (then generate more data before training longer), or 16 epochs is within 0.01 (then tiny models tolerate heavy repetition, and more training time is the cheaper lever).

**E3. Same-vocabulary big-brother KD and the capacity gap.**
- Setup: train tok512 teachers of 10M and 30M for about 4 to 8 hours each on the corpus. Distill the 1.1M student over 1B tokens (forward KL, alpha 0.5, T = 1) from each, against a CE-only baseline at equal tokens.
- Metric: dev bits per byte, plus the held-out assistant benchmark.
- Pass: the 30M teacher improves the student by at least 0.04 bpb (above the 0.025 to 0.038 from the 260K teacher).
- Capacity-gap check: if the 10M teacher beats the 30M, do not build a 100M one.
- Falsified if neither teacher gains more than 0.02 bpb.

**E4. MiniPLM difference sampling on our data.**
- Setup: teacher is the 30M from E3; reference is a 1.1M checkpoint trained on a held-apart 200M slice. Score 1B tokens of documents and keep the top 50% (0.5B), trained 2 epochs. Compare with 1B tokens of uniform data at 1 epoch, both at 1B seen tokens, on the 1.1M student.
- Metric: dev bits per byte on a uniform dev split (not the selected distribution) and on the chat dev split.
- Pass: at least 0.02 bpb better on chat dev and no worse than 0.01 on uniform dev.
- Falsified if the selection is worse on uniform dev by more than 0.02 (over-narrowing).

**E5. High-quality cooldown upsampling.**
- Setup: from one shared stable-phase checkpoint of the 1.1M at 1.5B tokens, run two cooldowns of 300M tokens each. Arm A: the uniform mix. Arm B: chat, assistant data and top-classifier text upsampled 4x.
- Metric: chat dev bpb, Wikipedia dev bpb, held-out assistant benchmark.
- Pass: B improves chat dev by at least 0.03 bpb, with Wikipedia dev worse by no more than 0.01.
- Falsified if the chat gain is under 0.01.

**E6. Vocabulary size and superwords against console cost.**
- Setup: train in-house BPEs at V in {384, 512, 768, 1024}, plus a 512 variant that reclaims unused byte IDs, plus a 512 variant with a SuperBPE second stage. For each, train a model whose per-token cost (body plus `V x d` head, on the repository's cost model) matches the 1.1M production shape, for 1B tokens.
- Metric: dev bits per byte and estimated displayed bytes per second = (bytes/token) / (relative cost per token) [estimate, no parity tier].
- Pass: a vocabulary other than the current 512 is adopted only if it improves bytes per second by at least 10% at no more than 0.01 worse bits per byte.
- Falsified (keep 512) if no arm reaches that bar.

---

## 8. Bibliography (new in this survey, all checked on 2026-12-12)

Resolved through the arXiv API with titles matched: 2406.17557, 2406.11794, 2309.05463, 2305.16264, 2405.18392, 2410.05192, 2406.03476, 2403.08540, 2406.19146, 2404.10102, 2203.03466, 2407.17465, 2505.01618, 2407.05872, 2309.14322, 2401.02954, 2505.13738, 2410.21676, 2502.15938, 2502.08606, 2402.12030, 2406.17328, 2401.10491, 2412.14528, 2503.20083, 2410.17215, 2410.16215, 2502.12143, 2503.16870, 2402.03898, 2503.13423, 2504.00178, 2412.09871, 2404.07965, 2305.13230, 2405.20541, 2412.02595, 2404.07177, 2401.16380, 2507.07101, 2409.19913, 2503.04715, 2502.11104, 2310.08754, 2010.12821, 1909.03341, 2403.16952, 2408.00118, 2504.09184, 2406.16508.

Checked on the arXiv abstract page (title and abstract): 2611.39489, 2604.07466, 2609.01532, 2604.09389, 2603.07365, 2411.15821, 2508.01483, 2510.19093, 2405.15319, 2303.00980, 2212.05055, 2412.05149, 2502.02671.

Titles seen in arXiv API search results only (claims not used beyond the title): 2404.05728, 2604.08880, 2611.13855, 2610.19601, 2607.22334, 2605.07711, 2605.21699, 2610.28895, 2609.33816, 2612.16905, 2602.06797, 2601.09000.

Not arXiv: SimpleStories dataset card (MIT, gpt-4o-mini) https://huggingface.co/datasets/SimpleStories/SimpleStories ; GPU prices https://gpuperhour.com/ and https://www.economize.cloud/resources/gpu/pricing/ .

Dropped because they could not be verified in time: Masked Structural Growth (2305.02869) and bert2BERT (2110.07143). The API rate-limited before their titles could be matched.

Open uncertainties:
- Teacher throughput: the 30M and 100M rows in section 5a are FLOP estimates. Replace them with `bench`.
- Batched H100 generation throughput for Qwen4-35B-A3B: an estimate, not measured.
- The in-house 512 vocabulary keeps tok512's layout, so 259 of its 512 slots are specials and byte fallback ([tokenizer-study.md](tokenizer-study.md)). A layout without the full fallback block is untested.
- Every finding above 100M parameters is an extrapolation to 1M.
