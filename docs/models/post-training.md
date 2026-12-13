# Post-training and knowledge for tiny assistants

> **Status.** Literature survey, December 12, 2026. Host-side research only: nothing here was built, trained or run, and nothing changes the ROM or the parity ladder. Each finding was shown at the scale named beside it; the transfer judgments for our 1M to 30M models are opinions to be tested by the experiments in section 7. Console speeds and sizes are estimates with no parity tier. Where this page disagrees with the [start-here page](README.md), the start-here page wins. The plan that uses this survey is [model-program.md](model-program.md).

Scope: supervised fine-tuning (SFT), self-distillation, preference optimization and RL, tool use, knowledge capacity and retrieval, and evaluation, for models from 1M to 100M parameters, judged for transfer to the console assistant (1M to 30M stored parameters, 0.3M to 2.5M active per token, 256-token context, int8 now and ternary planned, `User:` / `Bot:` / `Call:` / `Result:` plain ASCII turns).

Not re-surveyed (already in `docs/models/model-design-spec.md` section 9 and `docs/models/language-models.md` section 8): RETRO, REALM, RAG, DPR, ColBERT, kNN-LM, product-key memory, Engram, MobileLLM, SmolLM2, TinyStories, Super Tiny Language Models, GKD, MiniLLM, sequence-level KD, Self-Instruct, Textbooks Are All You Need, Chatbot Arena, FActScore, ACUTE-Eval, Dror et al., Card et al., the constrained-decoding papers (Geng, Outlines, SynCode, XGrammar, grammar-aligned decoding), Self-Refine, Large Language Monkeys, Snell et al., Olmo 3, OLMo 2. Where one of these carries a finding that matters here, it is named as "already cited" and not counted as new.

Verification: every arXiv identifier in the bibliography was resolved either through the arXiv export API (title matched) or through the arXiv abstract page (title matched) on Dec 12, 2026. Non-arXiv links returned HTTP 200 unless marked. Numbers quoted below were read from the abstract or the paper's HTML text; where a number came from a secondary source it says so.

---

## 0. Summary

1. Tiny chat models are real. Micro language models of 8.8M to 29.5M parameters, pretrained on 1.5B tokens of chat text and fine-tuned on 323M tokens, follow a multi-turn chat format and score about 3.0 of 5 on a GPT-4o rubric against 3.6 for SmolLM2-135M-Instruct (Cheng et al. 2026). That is the closest published evidence to our 1M to 30M band, and it says turn following at this size is feasible; it does not say facts are.
2. The knowledge-capacity claim checks out with caveats. Allen-Zhu and Li (Physics of LMs 3.3) show at least 2 bits per parameter at 1000 exposures per fact, at least 1 bit per parameter at 100 exposures, no loss at int8, more than 2x loss at int4 (about 0.7 bits per parameter), on synthetic biographies, for GPT-2 models from about 1M to 0.5B parameters. Junk data at 7/8 of the mix can cut useful capacity by up to 20x at 100 exposures. So a 3.5M model holds at most about 875 KB of facts in the ideal case and realistically tens to a few hundred KB from a 3.5B-token Wikipedia mix. Ternary has no direct measurement; int4's result suggests it will be lower than int8.
3. SFT should not try to teach facts. Fine-tuning on facts the base model does not know is learned slowly and linearly increases hallucination (Gekhman et al. 2024). For a tiny model, almost every teacher-rewritten fact is unknown. Route those to `Call:` lookups or hedged answers.
4. Loss masking: reply-only loss is the standard, but two papers find that a small weight (0 to 0.5) on prompt tokens helps when replies are short and data is small, which is our regime (Shi et al. 2024; WIT 2025). Mask `Result:` lines (runtime-supplied), as SmolLM3 masks tool results.
5. Preference and RL at sub-100M: works but fragile. Models trained from scratch at 150M collapse onto one pretraining output format under PPO and GRPO; GRPO was less stable than PPO; expert iteration was weaker but did not collapse (Echo Chamber). PPO on 70M to 500M models fails in three reproducible ways (silent LoRA freezing, bf16 ratio overflow, reward-model collapse) and only helps when the SFT model is fluent and the reward discriminative (2607.25091). RL gains require prompts at the model's edge of competence (Interplay, 100M from scratch). ORPO at OPT-125M beat SFT and PPO and roughly tied DPO.
6. Tool use: self-supervised tool use only emerged at about 775M in Toolformer, but supervised tool-call SFT works far lower (MobileLLM 125M/350M close to LLaMA-2 7B on API calling, already cited; FunctionGemma 270M, BFCL simple 61.6, needs task fine-tuning). Nothing published shows reliable calling below 100M; our fixed, tiny tool set plus a grammar-constrained `Call:` line is the best bet, and the measurement must include abstention and over-calling.
7. Retrieval is the larger knowledge source on this console. RETRO's gain is constant from 172M to 7.5B and worth about 10x parameters; off-the-shelf BM25 prepended in context gives a 2 to 3x model-size gain for GPT-2; a 29 MB TF-IDF plus QA-pair system reached 26.8% on open-domain NQ in EfficientQA. Out of the box, small instruct models ignore retrieved context (2603.11513), so faithfulness must be trained: counterfactual Results (Longpre et al.) and distractor Results (RAFT, Zhang et al.).
8. A ROM fact index the 65816 can query is standard IR: hashed terms, posting lists with 8-bit precomputed impact scores, score-at-a-time with early stop (Lin and Trotman), host-side document expansion (doc2query). Lexical BM25 gets 59.1% top-20 on NQ over 21M passages; top-1 over a curated store is the number we must measure ourselves.
9. Judges: only the largest judges align well with humans; percent agreement hides 10-point score gaps; small judges are lenient; judges prefer their own family's text (Thakur et al.; Panickssery et al.). Our teacher and judge are both local Qwen-family models, so self-preference is a live risk. Use paired item-level statistics and power analysis (Miller 2024).

---

## 1. SFT recipes for very small chat and instruction models

| # | Claim | Scale shown | Source | Transfer to 1M to 30M, 256 ctx, int8/ternary |
|---|---|---|---|---|
| 1.1 | Decoder-only models of 8.79M, 14.43M, 17.11M, 28.85M and 29.50M parameters (RMSNorm, RoPE, GQA, SwiGLU, tied embeddings, 12,288 BPE vocab) were pretrained on 1.485B tokens of chat text (UltraChat, MOSS, instruction sets), then SFT on 323.4M tokens, 3 to 4 epochs, lr 5e-4, seq 1024. GPT-4o rubric mean about 3.0 of 5 vs 1.9 for LaMini-GPT-124M and 3.6 for SmolLM2-135M-Instruct; judge vs human Pearson r = 0.803. Multiple-choice scores roughly at LaMini level. Used as an on-device opener (first 4 to 8 words) for a cloud continuator. Loss masking not stated. | 8.8M to 29.5M | Cheng et al. 2026, https://arxiv.org/abs/2604.19642 | **High.** Same size band. Two cautions: a 12K vocab spends a large share of an 8.8M budget on embeddings (our 512-piece vocab does not), and their task is short openers, close to our 1 to 3 sentence answers. Their pretraining was chat-only; ours is Wikipedia/STEM/QA, so expect weaker turn following unless chat data enters pretraining (see 1.6). |
| 1.2 | SmolLM2-135M-Instruct: SFT on smol-smoltalk, then DPO on UltraFeedback; IFEval 29.9 vs 17.2 for SmolLM-135M-Instruct. | 135M | Model card, https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct | **Medium.** Shows the full SFT then DPO pipeline works at 135M and that instruction following stays weak (IFEval under 30) even there. Expect our turn-format compliance to be high but content-level instruction following to be low. |
| 1.3 | SmolLM3 recipe: SFT 1.8B tokens for 4 epochs; loss masked on user turns and tool results; preference stage APO (a DPO variant) with chosen = larger-model output and rejected = small-model output; model soup merged 0.9/0.1 with a mid-training checkpoint. | 3B | HF blog, https://huggingface.co/blog/smollm3 | **Medium.** Directly reusable pieces: mask `Result:` lines; build preference pairs as teacher rewrite (chosen) vs our own student sample (rejected); checkpoint averaging is cheap. 4 epochs is a reasonable SFT ceiling. |
| 1.4 | Instruction Modelling (loss also on the prompt) improves 21 benchmarks in many settings, most when instructions are long relative to outputs and when SFT data is small; the gain is attributed to less overfitting. | 7B-class models (LLaMA-2, OPT families) | Shi et al. 2024, https://arxiv.org/abs/2405.14394 | **Medium to high.** Our replies are 1 to 3 sentences and prompts often longer: the exact regime where prompt loss helped. Tiny models overfit SFT sets quickly. Worth an ablation (experiment E1). |
| 1.5 | Weighted Instruction Tuning: prompt-token weight 0 to 0.5 with response weight 0.5 to 1 "consistently results in the best-performing models"; such models are also better starts for preference alignment. | 1B to 8B (smallest Llama-3.2-1B) | Chatterjee et al. 2025 (WIT), https://arxiv.org/abs/2507.07817 | **Medium.** Same direction as 1.4. Our reply-only setting is weight 0; test 0.1 and 0.3. |
| 1.6 | Instruction Pre-Training: augmenting pretraining corpora with synthesized instruction-response pairs (200M pairs, 40+ task types) improves base models trained from scratch and makes later instruction tuning more effective. | from-scratch small models and Llama3-8B continual | Cheng, D. et al. 2024, https://arxiv.org/abs/2406.14491 | **High.** Supports putting chat-format and `Call:`-format text into the last pretraining phase rather than only into SFT. Combined with 1.1 (chat-only pretraining at 8.8M worked). |
| 1.7 | Instruction tuning of 100M and 140M BabyLM models (loss on targets only) gave small consistent fine-tuning gains; a sequential curriculum (conversation, then QA) beat a merged mix; zero-shot linguistic gains did not appear. | 100M, 140M | CLASS-IT 2025, https://arxiv.org/abs/2510.25364 | **Medium.** Suggests ordering SFT data (general chat first, tool and QA last) instead of one shuffled mix; a cheap ablation. |
| 1.8 | Small Model Learnability Gap: models of 3B or less learn better from shorter, simpler chains and from smaller teachers than from long chains of strong teachers; mixing long and short ("Mix Distillation") is best. | 0.5B to 3B students | Li et al. 2025, https://arxiv.org/abs/2502.12143 | **High in direction.** Our teacher is a 35B-A3B MoE; its rewrites should be simplified to what a 3.5M model can fit: short sentences, common words, one fact per sentence. Consider mixing in rewrites from a much smaller Apache-2.0 model. |
| 1.9 | Distillation scaling laws: with an existing teacher, distillation beats supervised learning up to a student compute level that scales with student size; teacher strength beyond a point does not help. | 143M to 12.6B students | Busbridge et al. 2025, https://arxiv.org/abs/2502.08606 | **Medium.** Supports teacher rewrites for our tiny students, and supports a capacity-gap concern (already cited: Zhang et al. capacity gap). Sequence-level distillation is all we can afford with a llama.cpp teacher. |
| 1.10 | LIMA: 1,000 curated examples suffice for 65B alignment ("superficial alignment"). | 65B | Zhou et al. 2023, https://arxiv.org/abs/2305.11206 | **Low.** Superficial alignment assumes the base already knows the content. A 3.5M base does not; tiny models need much more SFT data and many epochs, as 1.1 used 323M tokens. |
| 1.11 | Repeating data up to about 4 epochs is nearly as good as unique data in pretraining; returns decay after. | up to 9B | Muennighoff et al. 2023, https://arxiv.org/abs/2305.16264 | **Medium.** Guides how often to repeat SFT and fact data. Tulu 3 used 2 SFT epochs; SmolLM3 used 4. |
| 1.12 | Tulu 3: open, documented SFT then DPO then RLVR pipeline with decontaminated evals. | 8B, 70B | Lambert et al. 2024, https://arxiv.org/abs/2411.15124 | **Low to medium.** Process template (decontamination, held-out evals per skill) transfers; the scale does not. |

**How small can a model follow a turn format?** Direct evidence: 8.8M (1.1), with chat-heavy pretraining. Indirect: TinyStories-Instruct (already cited) followed instruction fields at single-digit millions on a narrow domain. Our stock-shape 260K students follow the format on emulator (repo receipts), which is evidence of format but not of content. Nothing published tests a 256-token context with tool turns below 100M.

---

## 2. Self-distillation, preference optimization and RL at small scale

| # | Claim | Scale | Source | Transfer |
|---|---|---|---|---|
| 2.1 | STaR: generate rationales, keep the ones reaching the correct answer, fine-tune, repeat. | GPT-J 6B | Zelikman et al. 2022, https://arxiv.org/abs/2203.14465 | **Medium.** No room for rationales in 256 tokens; the loop (sample, filter, retrain) transfers to filtering whole replies. |
| 2.2 | ReST: grow (sample) and improve (filter by reward, fine-tune) offline loop. | MT models | Gulcehre et al. 2023, https://arxiv.org/abs/2308.08998 | **Medium.** Offline and cheap; the judge or a verifier is the filter. |
| 2.3 | ReST-EM: expectation-maximization self-training with binary reward beats human-data SFT on math and code. | PaLM 2 | Singh et al. 2023, https://arxiv.org/abs/2312.06585 | **Low to medium.** Large scale, but the binary-reward loop matches our verifiable tool tasks. |
| 2.4 | RAFT: reward-ranked fine-tuning (best-of-k, then SFT). | LLaMA-7B, diffusion | Dong et al. 2023, https://arxiv.org/abs/2304.06767 | **Medium.** Simplest RL substitute. |
| 2.5 | Rejection-sampling fine-tuning helps less capable models more, and more distinct correct paths help more. | LLaMA 7B to 65B | Yuan et al. 2023, https://arxiv.org/abs/2308.01825 | **Medium to high.** Our students are weak, so the "helps weaker models more" direction is favorable, but only if pass@k at k=8 or 16 is non-zero on the prompt set. |
| 2.6 | TinyGSM: 12.3M synthetic problems; a 1.3B generator plus a 1.3B verifier reach 81.5% GSM8K, above the GPT-3.5 teacher (77.4%). | 1.3B | Liu et al. 2023, https://arxiv.org/abs/2312.09241 | **Medium.** Verifier plus sampling is the stronger lever at small scale; on the console, a deterministic verifier (Call grammar, Result-copy check) is free while a neural verifier is not. |
| 2.7 | Expert iteration with RL comparison: EI, PPO and return-conditioned RL perform similarly on reasoning; little exploration beyond SFT. | 7B, 13B | Havrilla et al. 2024, https://arxiv.org/abs/2403.04642 | **Medium.** Prefer EI (cheap, offline) first. |
| 2.8 | Echo Chamber: models pretrained from scratch at 150M and 1B; PPO, GRPO and EI on math. RL rapidly converges to the output format of a single pretraining distribution; at 150M, pass@64 declines late in training; GRPO "was less stable than PPO and often experienced a brief collapse"; EI lags PPO (below 45% vs about 60%) but shows no format collapse. | 150M, 1B | Zhao et al. 2025, https://arxiv.org/abs/2504.07912 | **High.** Closest RL evidence to our size, from scratch. Expect any RL stage to amplify whatever reply style dominates our pretraining and SFT mix. EI is the safe first step. |
| 2.9 | Interplay of pre-, mid-training and RL: 100M Qwen2.5-style model, 10B tokens, synthetic tasks. RL yields real pass@128 gains only with pretraining headroom and RL data at the edge of competence (fails at pass@1, succeeds at pass@k); mid-training beats RL-only at equal compute; process rewards reduce reward hacking. | 100M from scratch | Zhang, Neubig, Yue 2025, https://arxiv.org/abs/2512.07783 | **High.** Filter RL prompts to those the student solves sometimes. Spend compute on mid-training with tool-format data before RL. |
| 2.10 | PPO on 70M to 500M (Pythia, SmolLM2): three reproducible failures (silent LoRA freezing in PEFT/TRL, bf16 importance-ratio overflow, policy collapse from reward-model error); fixes: fp32 PPO updates, reward whitening, ratio guards, weight rollback. "Capacity-headroom hypothesis": success needs a fluent SFT model (PPL under 20) and a discriminative reward. | 70M to 500M | 2026, https://arxiv.org/abs/2607.25091 | **High.** Directly applicable engineering checklist. Our models are full-parameter (no LoRA), so the first failure does not apply; the fp32 and rollback advice does. Our SFT perplexity on the assistant dev split is a go/no-go gate. |
| 2.11 | Spurious rewards: GRPO with random rewards raised Qwen2.5-Math-7B MATH-500 by 21.4 points (true reward 29.1) via a clipping bias that amplifies pretraining priors; the effect fails on Llama3 and OLMo2. | 1.5B to 7B | Shao et al. 2025, https://arxiv.org/abs/2506.10947 | **High as a control.** Any RL result we report needs a random-reward arm run with the same budget. |
| 2.12 | RLVR improves pass@1 but base models have higher pass@k at large k; distillation, not RL, adds new patterns. | 7B to 32B | Yue et al. 2025, https://arxiv.org/abs/2504.13837 | **Medium.** For a tiny model the base is weak; teacher distillation is the main way new behavior enters. |
| 2.13 | GRPO on a 1.5B model with 7,000 samples: fast gains, then instability and length problems with longer training. | 1.5B | Dang and Ngo 2025, https://arxiv.org/abs/2503.16219 | **Low to medium.** Instability at 1.5B suggests worse at 3.5M; length is capped by our 256 tokens anyway. |
| 2.14 | SimpleRL-Zoo: zero-RL across 10 base models from 0.5B; small models need format rewards relaxed and data difficulty matched. | 0.5B to 32B | Zeng et al. 2025, https://arxiv.org/abs/2503.18892 | **Medium.** Difficulty matching echoes 2.9. |
| 2.15 | DPO: closed-form preference loss, no reward model. | up to 6B in paper | Rafailov et al. 2023, https://arxiv.org/abs/2305.18290 | **Medium.** Cheap; risk in 2.19. |
| 2.16 | ORPO: odds-ratio penalty added to SFT, no reference model. At OPT-125M, win rate vs SFT 84.0% (HH-RLHF) and 73.2% (UltraFeedback); vs PPO 66.1% and 71.4%; vs DPO 41.7% and 48.8%; advantage over DPO grows with size. | 125M to 7B | Hong et al. 2024, https://arxiv.org/abs/2403.07691 | **High.** The only DPO-family method with published 125M numbers here: at the smallest scale DPO was as good or better; ORPO saves a reference forward pass. |
| 2.17 | SimPO: length-normalized, reference-free reward with a target margin. | 7B to 9B | Meng et al. 2024, https://arxiv.org/abs/2405.14734 | **Low to medium.** Length normalization is relevant because judges favor length (5.4). |
| 2.18 | KTO: learns from binary desirable/undesirable labels; matches or exceeds DPO from 1B to 30B. IPO addresses DPO overfitting to deterministic preferences. | 1B to 30B | Ethayarajh et al. 2024, https://arxiv.org/abs/2402.01306 ; Azar et al. 2023, https://arxiv.org/abs/2310.12036 | **High fit to our data.** Our judge emits pass/fail per reply, which is KTO's input format; no pairing needed. |
| 2.19 | Likelihood displacement: DPO can lower the probability of the chosen reply and move mass to replies of opposite meaning (refusal 74.4% to 33.4% on Llama-3-8B-Instruct); filtering pairs with very similar embeddings (CHES) mitigates. | 8B (and smaller in paper) | Razin et al. 2024, https://arxiv.org/abs/2410.08847 | **Medium to high.** Our pairs (teacher rewrite vs student sample of the same short answer) are often near-duplicates, the risky case. Track chosen log-prob during DPO. |
| 2.20 | Zephyr: distilled SFT then distilled DPO on AI-feedback preferences. | 7B | Tunstall et al. 2023, https://arxiv.org/abs/2310.16944 | **Medium.** Template for teacher-only preferences without humans. |

**Judgment for sub-100M RL.** It can work (2.8 to 2.10, 2.16), but the published failure modes are format collapse, reward hacking of a noisy judge, numeric instability and gains that also appear under random reward. For a 1M to 30M student, the defensible order is: SFT, then rejection-sampling fine-tuning against deterministic checks, then KTO or ORPO on judge labels, then GRPO only for verifiable `Call:` correctness with edge-of-competence prompts and a random-reward control.

---

## 3. Tool use in small models

| # | Claim | Scale | Source | Transfer |
|---|---|---|---|---|
| 3.1 | Toolformer self-supervised tool learning: "the ability to leverage the provided tools only emerges at around 775M parameters"; 124M and 355M GPT-2 do equally well with or without tools. | 124M to 6.7B | Schick et al. 2023, https://arxiv.org/abs/2302.04761 (quote from NeurIPS 2023 paper, scaling section) | **Low as a limit.** This is about models discovering when to call through self-supervision and zero-shot prompts. Our students are taught calls by direct SFT on gold traces; 3.2 and 3.3 show that works well below 775M. |
| 3.2 | MobileLLM 125M/350M "demonstrates close correctness to LLaMA-v2 7B in API calling tasks" (already cited paper; finding restated). | 125M, 350M | Liu et al. 2024, https://arxiv.org/abs/2402.14905 | **High.** Smallest published SFT-taught API calling. |
| 3.3 | FunctionGemma 270M: function-calling specialization of Gemma 3 270M; BFCL zero-shot simple 61.6, multiple 63.5, parallel 39.0, live simple 36.2, relevance 61.1, irrelevance 73.7; Mobile Actions 58% base to 85% after task fine-tuning; "not intended for use as a direct dialogue model". | 270M | Model card, https://huggingface.co/google/functiongemma-270m-it (Gemma license; evidence only, not a teacher) | **High in direction.** Even a dedicated 270M caller needs task fine-tuning and handles few, simple tools. Blogs report about 88% first-tool accuracy at 5 simple tools after LoRA (secondary, not cited as evidence). |
| 3.4 | TinyAgent: 1.1B and 7B fine-tuned for function calling, plus tool retrieval to shorten the prompt, match GPT-4-Turbo on their task. | 1.1B, 7B | Erdogan et al. 2024, https://arxiv.org/abs/2409.00608 | **Medium.** Tool retrieval is irrelevant for a fixed set of about 5 to 10 console tools; the "small curated dataset for one tool family" approach transfers. |
| 3.5 | Octopus v2: "functional tokens" (one token per function) let a 2B model beat GPT-4 on its task and cut context by 95%. | 2B | Chen, Li 2024, https://arxiv.org/abs/2404.01744 | **High.** Make each tool name a single vocabulary piece (or a reserved piece in the 512 vocab); it saves positions in a 256 context and removes spelling errors. |
| 3.6 | Hammer: function masking (randomized names) and irrelevance-detection data make on-device callers robust across benchmarks. | 0.5B to 7B | Lin et al. 2024, https://arxiv.org/abs/2410.04587 | **Medium.** Our tool names are fixed, so masking is less needed; irrelevance data (requests that need no tool) is needed. |
| 3.7 | xLAM (1B up) and APIGen: verified synthetic function-calling data (format check, execution check, semantic check). ToolACE similar. | 1B to 8x22B | Zhang et al. 2024, https://arxiv.org/abs/2409.03215 ; Liu et al. 2024, https://arxiv.org/abs/2406.18518 ; Liu et al. 2024, https://arxiv.org/abs/2409.00920 | **High for data.** Apply APIGen's three-stage filter to Qwen-generated `Call:` traces: parse, execute against the real console tool implementations, then judge. |
| 3.8 | Small LLMs are weak tool learners; splitting planner, caller and summarizer roles helps. | 7B class | Shen et al. 2024, https://arxiv.org/abs/2401.07324 | **Medium.** On the console the same weights could serve roles via a `System:` line; a separate tiny caller model would cost ROM, not speed. |
| 3.9 | IFFC: framing calling as an ordinary user-assistant exchange handled by a smaller model beats native calling and survives aggressive quantization. | not stated in abstract | 2026, https://arxiv.org/abs/2608.22472 | **Medium.** Supports our plain-text `Call: name(k=v)` choice over JSON. |
| 3.10 | Format restrictions (JSON/XML) degrade reasoning, more so when stricter. | 7B to frontier | Tam et al. 2024, https://arxiv.org/abs/2408.02442 | **Medium.** Constrain only the `Call:` line with a grammar; leave `Bot:` text free. |
| 3.11 | JSONSchemaBench: constrained-decoding engines differ in coverage and output quality on 10K schemas. | engines | Geng et al. 2025, https://arxiv.org/abs/2501.10868 | **Low.** Our grammar is tiny (name, key=value list); a hand-written 65816 mask is simpler than any engine. |
| 3.12 | BFCL: AST-based call checking at scale, serial and parallel calls, relevance and abstention, multi-turn. | leaderboard | Patil et al. ICML 2025, https://proceedings.mlr.press/v267/patil25a.html | **High for method.** Score `Call:` lines by AST match (name, keys, normalized values), not string match. |
| 3.13 | Action-class diagnostic: split multi-turn failures into wrong action class (TOOL_CALL, ASK, REFUSE, CONFIRM) vs wrong execution; aggregate accuracy hides miscalibration. | panel of models | 2026, https://arxiv.org/abs/2609.00949 | **High for method.** Report a confusion matrix of {answer, call, ask, refuse} for every checkpoint. |
| 3.14 | In a deployed home-automation agent, small models resolve the call/refuse trade-off degenerately: one acted on 87.2% of requests for devices that do not exist, another refused everything. | 0.8B to frontier | 2026, https://arxiv.org/abs/2610.09021 | **High as a warning.** Include unanswerable and out-of-registry requests in the benchmark. |
| 3.15 | Error recovery after a failed call is a separate skill; small models loop on invalid re-calls; Fission-GRPO trains recovery. | 8B | 2026, https://arxiv.org/abs/2601.15625 | **Medium.** Include `Result: {"error": ...}` cases in SFT so the student answers or asks instead of re-calling. |

**Smallest reliable calling.** Published: 125M to 270M with task SFT, on few simple tools. Below 100M: no paper. **Constrained decoding** (already cited) guarantees syntax only; semantic choice (which tool, which value, whether to call) must come from training. **Measurement:** (a) syntax validity without the mask (tells you what training achieved), (b) AST exact match with the mask, (c) action-class confusion matrix, (d) irrelevance abstention rate, (e) end-to-end answer correctness after `Result:`, (f) Result faithfulness (section 4.3).

---

## 4. Knowledge: capacity, retrieval, faithfulness, and a ROM index

### 4.1 Capacity

| # | Claim | Scale | Source | Transfer |
|---|---|---|---|---|
| 4.1 | "Language models can and only can store 2 bits of knowledge per parameter, even when quantized to int8." Details from the paper: at 1000 exposures per fact the peak ratio is at least 2 bits/param (GPT-2, about 1M to 0.5B params); at 100 exposures at least 1 bit/param; int8 negligible loss; int4 loses more than 2x (about 0.7 bits/param); 32-expert MoE loses 1.3x to 1.5x; GatedMLP (LLaMA-style) is worse in the under-trained regime, up to 1.3x below GPT-2 at 100 exposures; removing MLPs costs over 1.5x at 100 exposures; 7/8 junk data cuts useful capacity up to 20x at 100 exposures (3x at 300, 1.3x at 1000); prepending a domain token to useful data restores most of it. | 1M to 0.5B, synthetic biographies | Allen-Zhu, Li 2024, https://arxiv.org/abs/2404.05405 (HTML v1 read) | **High, and the owner's "2 bits per parameter" is accurate but is an upper bound.** It is measured on clean, uniform synthetic facts with 100 to 1000 exposures each. 3.5M int8: at most 7 Mbit = 875 KB; realistic for Wikipedia text where most facts appear a few times: far lower. 260K stock: at most 65 KB. Ternary: no measurement; int4 is already 0.7 bits/param, so plan for less. GatedMLP and short training both hurt, which is our regime (llama2.c SwiGLU, few epochs). |
| 4.2 | Total memorization capacity of GPT-style models is about 3.6 bits per parameter, measured on random data with generalization removed; models memorize until full, then begin to generalize. Hundreds of models from 500K to 1.5B. | 500K to 1.5B | Morris et al. 2025, https://arxiv.org/abs/2505.24832 | **High.** Consistent with 4.1: 3.6 bits/param is raw storage of arbitrary bits; 2 bits/param is extractable factual knowledge. Neither is reached by text pretraining. |
| 4.3 | Knowledge storage and extraction (Part 3.1): facts are extractable only if the training data shows them in varied forms (augmentation such as rewrites and permutations); otherwise they are memorized but not retrievable by question. Knowledge manipulation (Part 3.2): models fail at inverse lookup and comparison without chain of thought. | synthetic, GPT-2 scale | Allen-Zhu, Li 2023, https://arxiv.org/abs/2309.14316 ; https://arxiv.org/abs/2309.14402 | **High.** If facts are taught parametrically, each needs several paraphrases in pretraining, not one sentence. Inverse questions ("which country has capital X") should go to lookup. |
| 4.4 | QA accuracy of LMs strongly tracks the number of pretraining documents relevant to the question; long-tail facts are not learned. | up to 176B | Kandpal et al. 2022, https://arxiv.org/abs/2211.08411 | **High.** A 3.5B-token Wikipedia mix teaches the head only. |
| 4.5 | Fine-tuning on new knowledge: unknown facts are learned slowly and, once learned, linearly increase hallucination; LMs mostly acquire facts in pretraining and SFT teaches use. | PaLM 2-M class | Gekhman et al. 2024, https://arxiv.org/abs/2405.05904 | **Very high.** For a tiny model nearly all teacher facts are unknown. Filter or reroute them (experiment E2). |
| 4.6 | Closed-book T5 QA scales with size; retrieval systems beat it at equal size. | 60M to 11B | Roberts et al. 2020, https://arxiv.org/abs/2002.08910 | **Medium.** Closed-book at our size is near zero for open-domain questions. |
| 4.7 | When not to trust LMs (PopQA): parametric memory handles popular entities; retrieval helps long-tail ones and can hurt popular ones; adaptive retrieval (retrieve only for less popular) is best. | 125M to 175B | Mallen et al. 2022, https://arxiv.org/abs/2212.10511 | **High.** Teaches when to `Call: lookup`: when the entity is outside what the model reliably knows, which for us is almost always. |

### 4.2 Retrieval with small models

| # | Claim | Scale | Source | Transfer |
|---|---|---|---|---|
| 4.8 | RETRO's gain is constant from 172M to 7.5B and comparable to about 10x parameters; the 172M model gains up to 10 neighbours. (Already cited paper; finding restated.) | 172M to 7.5B | Borgeaud et al. 2021, https://arxiv.org/abs/2112.04426 | **Medium.** Chunked cross-attention costs compute and WRAM; we would use in-context retrieval instead. |
| 4.9 | In-Context RALM: prepend BM25-retrieved text without changing the model; GPT-2 gains equal a 2 to 3x larger model; BM25 beat off-the-shelf dense retrievers; 345M + BM25 beat 762M. | 110M to 66B | Ram et al. 2023, https://arxiv.org/abs/2302.00083 (TACL) | **High.** The `Result:` line is exactly in-context retrieval, and BM25 is the right retriever for a 65816. |
| 4.10 | Shall we pretrain with retrieval: retrieval-pretrained models gain on knowledge tasks and factuality, less on open-ended generation. | 148M to 9.5B | Wang et al. 2023, https://arxiv.org/abs/2304.06762 | **Medium.** Suggests some pretraining data should already contain fact-then-answer patterns. |
| 4.11 | Atlas: retrieval lets an 11B model beat 540B closed-book on few-shot QA. | 770M to 11B | Izacard et al. 2022, https://arxiv.org/abs/2208.03299 | **Medium.** Same message: memory outside the weights substitutes for parameters. |
| 4.12 | NPM: a nonparametric masked LM that outputs spans from a corpus instead of a vocabulary. | 354M | Min et al. 2022, https://arxiv.org/abs/2212.01349 | **Low to medium.** Copying from a Result is our version. |
| 4.13 | Small instruct models (SmolLM2 360M to 8B) ignore retrieved context: with oracle passages they fail to extract the answer on 85% to 100% of questions they could not answer alone, and context made them lose 42% to 100% of answers they knew. | 360M to 8B, no RAG training | Pandey 2026, https://arxiv.org/abs/2603.11513 | **High as a warning, medium as a limit.** These models were not trained on retrieval traces. Ours will be, but it shows the skill does not come for free at small scale. |
| 4.14 | RAFT (retrieval-augmented fine-tuning): train with the gold document plus distractors, and some examples with no gold document, so the model learns to use and to ignore context. | 7B | Zhang et al. 2024, https://arxiv.org/abs/2403.10131 | **High.** Include wrong and empty `Result:` lines in SFT. |
| 4.15 | Self-RAG: train the model to decide when to retrieve and to critique retrieved passages with reflection tokens. | 7B, 13B | Asai et al. 2023, https://arxiv.org/abs/2310.11511 | **Medium.** The "decide when to retrieve" part maps to `Call: lookup`; critique tokens cost context. |
| 4.16 | Lost in the middle: models use information at the start and end of context best. | 7B+ | Liu et al. 2023, https://arxiv.org/abs/2307.03172 | **Low to medium.** With one short Result right before `Bot:`, position is favorable. |

### 4.3 Faithfulness to provided Results

| # | Claim | Scale | Source | Transfer |
|---|---|---|---|---|
| 4.17 | Entity-based knowledge conflicts: QA models over-rely on memorized answers when the context is changed; training with corpus-substituted examples (entities swapped, labels updated) cuts the memorization ratio MR = p_o/(p_o+p_s) to negligible levels and improves out-of-distribution generalization. | T5/BERT-class reader models | Longpre et al. 2021, https://arxiv.org/abs/2109.05052 (EMNLP 2021, https://aclanthology.org/2021.emnlp-main.565/) | **Very high.** Cheap to generate: swap the value in `Result:` and the answer together. MR is our faithfulness metric (experiment E3). |
| 4.18 | Context-aware decoding: contrast logits with and without context to favor context. | 7B+ | Shi et al. 2023, https://arxiv.org/abs/2305.14739 | **Low.** Doubles forward passes; unaffordable on the 65816. Train the behavior instead. |
| 4.19 | Context-faithful prompting (opinion-based prompts, counterfactual demos). | large LMs | Zhou et al. 2023, https://arxiv.org/abs/2303.11315 | **Low.** Prompting tricks need capacity we lack; the counterfactual-data idea is the same as 4.17. |
| 4.20 | FaithEval: counterfactual, unanswerable and inconsistent contexts; many models do not stay faithful, and size does not fix it. RAGTruth: word-level hallucination labels for RAG outputs. | 2B to frontier | Ming et al. 2024, https://arxiv.org/abs/2410.03727 ; Niu et al. 2023, https://arxiv.org/abs/2401.00396 | **High for eval design.** Borrow the three task types: counterfactual Result, empty Result, conflicting Results. |

### 4.4 A ROM-resident fact index for the 65816

Evidence base:

| # | Claim | Source | Transfer |
|---|---|---|---|
| 4.21 | EfficientQA (NeurIPS 2020) tracks: unrestricted, under 6 GiB, under 500 MiB, and smallest system reaching 25% on open-domain NQ. The smallest winner (UCLNLP-FB) was 29M in size: a generated QA-pair store with a TF-IDF retriever and an ALBERT-base reranker, 26.78% automatic, 32.45% human "definitely correct". The best organizer baseline above 25% was T5-XL+SSM at 5.65 GB. (Size and scores from the report text via search.) | Min et al. 2021, https://arxiv.org/abs/2101.00133 | **High.** Under 30 MB a QA-pair store with lexical retrieval beat 5.65 GB of parameters. Our budget is about 1 to 2.5 MiB with no neural reranker, so expect lower recall on open-domain questions and much higher recall on questions about a curated store. |
| 4.22 | PAQ/RePAQ: 65M generated QA pairs; retrieving the nearest stored question matches retrieve-and-read accuracy, can be under 500 MB, answers over 1K questions/s, and abstains well when unsure. | Lewis et al. 2021, https://arxiv.org/abs/2102.07033 | **High.** Store facts as (question keywords, answer sentence) pairs generated by the teacher; retrieval matches question to question, which is easier lexically than question to passage. RePAQ's selective answering supports a "not found" Result. |
| 4.23 | BM25 on NQ over 21M Wikipedia passages: 59.1% top-20 and 73.7% top-100 answer recall (DPR, already cited; numbers restated); a replication found 62.9 and 78.3. | Karpukhin et al. 2020, https://arxiv.org/abs/2004.04906 ; Ma et al. 2021, https://arxiv.org/abs/2104.05740 | **Medium.** Top-1 is what fits our context, and top-1 over open Wikipedia is far lower. Curating the store to what the assistant should know is the bigger lever. |
| 4.24 | BEIR: BM25 is a robust zero-shot baseline across 18 datasets; many dense retrievers do worse out of domain. | Thakur et al. 2021, https://arxiv.org/abs/2104.08663 | **High.** Lexical is not a compromise on robustness. |
| 4.25 | Impact-ordered indexes: per-term document scores precomputed and quantized to 8 bits; score-at-a-time evaluation over postings sorted by impact, with early termination at a posting budget, gives anytime ranking with little loss. | Lin, Trotman, ICTIR 2015, https://doi.org/10.1145/2808194.2809477 (DOI returns 403 to scripts; PDF https://cs.uwaterloo.ca/~jimmylin/publications/Lin_Trotman_ICTIR2015.pdf); Mackenzie et al., Wacky Weights, https://arxiv.org/abs/2110.11540 | **Very high.** This is the 65816 design: no division, no float, only 8-bit adds into an accumulator, and a hard cycle cap per query. |
| 4.26 | BM25S: precompute all BM25 term-document scores at index time ("eager sparse scoring") so querying is sparse lookups and sums. | Lu 2024, https://arxiv.org/abs/2407.03618 | **High.** Same idea as 4.25; a good host-side reference implementation to compare our quantized index against. |
| 4.27 | Document expansion by query prediction (doc2query): append predicted questions to each document before indexing; plain lexical retrieval then approaches neural re-ranking quality. DeepImpact learns impact scores for expanded docs. | Nogueira et al. 2019, https://arxiv.org/abs/1904.08375 ; Mallia et al. 2021, https://arxiv.org/abs/2104.12016 | **Very high.** All neural work happens on the host with the local Qwen teacher; the console only sums impacts. |
| 4.28 | Feature hashing: hash features into a fixed table; collisions cost little accuracy. | Weinberger et al. 2009, https://arxiv.org/abs/0902.2206 | **High.** Hash normalized query words (or token-piece n-grams) to a 12 to 16-bit term ID; no string dictionary in ROM. |
| 4.29 | BM25 itself. | Robertson, Zaragoza 2009, The Probabilistic Relevance Framework: BM25 and Beyond, https://doi.org/10.1561/1500000019 (DOI returns 403 to scripts; not machine-checked) | Reference. |

Proposed design (an estimate to be tested, no parity tier): facts as short sentences (one fact each, about 12 to 20 tokens of the 512-piece vocab, about 16 to 24 bytes packed) plus host-expanded keywords; a 4,096-bucket term table (12 KiB) keyed by a hash of the normalized word, each bucket pointing at posting lists sorted by descending 8-bit impact and capped at 64 to 255 entries; postings of 3 bytes (16-bit fact ID, 8-bit impact). At about 6 indexed terms per fact, total cost is about 40 bytes per fact, so 1.5 MiB holds roughly 35K to 40K facts. A query of 3 to 6 terms reads at most about 1,500 postings into a small open-addressing accumulator in WRAM (for example 512 entries of 3 bytes), then returns the top fact as `Result:`. At an assumed 40 to 60 cycles per posting that is 60K to 90K cycles, about 20 to 30 ms at 3.58 MHz: negligible beside seconds per token. The model's job shrinks to emitting `Call: lookup(q=word word word)` and copying from the Result.

Product-key memory and Engram (already cited) are learned parametric lookups; they need training through the memory and do not give an editable, auditable store. The lexical index is the better first step for facts; product keys remain an option for capacity inside the model.

---

## 5. Evaluation of tiny assistants

| # | Claim | Scale | Source | Transfer |
|---|---|---|---|---|
| 5.1 | MT-Bench: strong LLM judges agree with humans at about the human-human level, with position, verbosity and self-enhancement biases. | GPT-4 judge | Zheng et al. 2023, https://arxiv.org/abs/2306.05685 | **Medium.** Our judge is local and smaller; biases are larger (5.3). |
| 5.2 | LLM judges are not fair evaluators: swapping answer order flips verdicts; balanced position calibration (judge both orders) fixes much of it. | GPT-4, ChatGPT | Wang et al. 2023, https://arxiv.org/abs/2305.17926 | **High.** Always judge pairs in both orders. |
| 5.3 | Judging the judges: only the largest judges reach reasonable human alignment (Scott's pi in the high 80s), still below human-human; percent agreement hides score gaps over 10 points; small judges are lenient and accept "Yes"/"Sure" as answers; a lexical "contains" baseline and Mistral 7B rank models nearly as well as GPT-4 (Spearman 0.99 and 0.98). | 2B to 70B judges | Thakur et al. 2024, https://arxiv.org/abs/2406.12624 | **Very high.** For short factual answers, reference "contains" checks can match a judge for ranking. Report chance-corrected agreement (Scott's pi or Cohen's kappa), not percent agreement. Add dummy-answer probes. |
| 5.4 | Length-controlled AlpacaEval: regression removes the length bias of the auto-annotator. | judge | Dubois et al. 2024, https://arxiv.org/abs/2404.04475 | **High.** Our answers are 1 to 3 sentences; any preference stage must be checked for length drift. |
| 5.5 | Self-preference: LLM evaluators recognize and favor their own generations; the bias correlates linearly with self-recognition. | GPT-4, Llama 2 | Panickssery et al. 2024, https://arxiv.org/abs/2404.13076 | **Very high.** Our SFT targets are Qwen rewrites; a Qwen-family judge will favor students that imitate Qwen style over correct but plain answers. Use a different-family Apache-2.0 judge or reference-based checks, and measure the gap. |
| 5.6 | JudgeBench: on hard objective pairs, many strong judges are near random. Prometheus 2: open judge models trained for rubric grading. | 7B to frontier | Tan et al. 2024, https://arxiv.org/abs/2410.12784 ; Kim et al. 2024, https://arxiv.org/abs/2405.01535 | **Medium.** Prefer objective checks for factual items; use rubric judges only for tone and format. |
| 5.7 | Trust or Escalate: estimate judge confidence (Simulated Annotators) and abstain below a threshold; cascade from a cheap to a strong judge; guarantees human agreement at a chosen level on the items judged. | judges | Jung, Brahman, Choi 2024 (ICLR 2025), https://arxiv.org/abs/2407.18370 | **High.** Let the local judge abstain on low-confidence items and send those to the owner. |
| 5.8 | Adding error bars to evals: CLT standard errors, clustered errors for related items, reduce variance by resampling answers, compare models by question-level paired differences, power analysis before running. | method | Miller 2024, https://arxiv.org/abs/2411.00640 | **Very high.** With n = 400 binary items at 50%, the 95% interval is about plus or minus 4.9 points; paired comparison of two checkpoints narrows it a lot when they agree on most items. Cluster by source conversation. |
| 5.9 | Paired bootstrap resampling for system comparison; the bootstrap itself. | method | Koehn 2004, https://aclanthology.org/W04-3250/ ; Efron 1979, https://doi.org/10.1214/aos/1176344552 | **High.** Use paired bootstrap for non-binary metrics (judge scores, perplexity). |
| 5.10 | Quantifying variance: seed variance is large for small models; completion-style framing reduces it; IRT and item analysis help little. | up to 7B | Madaan et al. 2024, https://arxiv.org/abs/2406.10229 | **High.** Run 2 to 3 seeds for any decision between recipes at 1M to 3.5M. |
| 5.11 | Signal and noise: pick metrics with high signal-to-noise for small-scale decisions; perplexity often beats accuracy; averaging intermediate checkpoints reduces noise. | 375 models | Heineman et al. 2025, https://arxiv.org/abs/2508.13144 | **High.** Track reply perplexity on a fixed dev split alongside judged metrics. |
| 5.12 | tinyBenchmarks: about 100 curated items estimate full-benchmark accuracy well. | method | Maia Polo et al. 2024, https://arxiv.org/abs/2402.14992 | **Medium.** A curated core of 100 to 400 items per skill is enough if paired and stratified. |

---

## 6. Recommendations

1. **Treat facts as a retrieval problem from the start.** At 2 bits per parameter in the ideal case and far less from text pretraining, a 3.5M model stores under 875 KB of facts and in practice much less. A curated ROM store of 1 to 2.5 MiB, queried through `Call: lookup(q=...)`, is likely to hold more usable knowledge than the weights (4.1, 4.2, 4.4, 4.21, 4.22).
2. **Stop SFT from teaching unknown facts.** Score each SFT example against the pretrained base (answer log-probability or greedy match). Keep known-fact answers; rewrite unknown-fact answers into a `Call: lookup` trace or a hedge. Put facts that must be parametric into pretraining with several paraphrases each and a domain tag line (4.3, 4.5, 4.1 result 12).
3. **Keep reply-only loss as the default but ablate a small prompt weight (0.1, 0.3)** and always mask `Result:` lines. Keep loss on `Call:` lines (1.3, 1.4, 1.5).
4. **Move format into pretraining.** Put chat and tool-trace text into the last 5 to 10% of pretraining tokens (mid-training), then SFT in a curriculum: general chat, then tool and QA traces (1.1, 1.6, 1.7, 2.9).
5. **Make teacher rewrites learnable.** Ask the Qwen teacher for short, plain, one-fact-per-sentence replies; mix in replies from a much smaller Apache-2.0 model where quality allows; cap SFT at about 4 epochs and watch dev perplexity (1.8, 1.9, 1.11).
6. **Post-SFT order: rejection-sampling fine-tuning, then KTO or ORPO, then GRPO last.** Use deterministic verifiers first (Call AST match, Result-copy match), judge labels second. Build DPO pairs as teacher rewrite (chosen) vs student sample (rejected) and monitor chosen log-probability for likelihood displacement. Run every RL experiment in fp32 with a random-reward control and prompts filtered to the edge of competence (2.5, 2.8 to 2.11, 2.16, 2.18, 2.19).
7. **Tools: few, single-token, grammar-masked, with abstention data.** Reserve one vocabulary piece per tool name; constrain only the `Call:` line; include no-tool requests, out-of-registry requests and `Result: {"error":...}` recovery cases; generate traces with an APIGen-style parse, execute and judge filter against the real tool implementations (3.3, 3.5, 3.7, 3.10, 3.14, 3.15).
8. **Train faithfulness explicitly.** Add counterfactual Results (value swapped, answer swapped with it), distractor Results and empty Results to SFT; measure the memorization ratio (4.13, 4.14, 4.17, 4.20).
9. **Build the fact index as an impact-ordered, hashed BM25 index with host-side doc2query expansion,** stored as QA-pair or one-fact sentences; query cost is milliseconds on the 65816 (4.22, 4.25 to 4.28).
10. **Evaluate with paired statistics and a validated judge.** Validate the local judge on owner-labeled items with Scott's pi or kappa, judge pairs in both orders, prefer a different-family judge or reference checks to avoid self-preference, let the judge abstain, and run a power analysis before each comparison (5.2, 5.3, 5.5, 5.7, 5.8).

---

## 7. Falsifiable experiments (one RTX 4090, under a day each)

Common setup: the 3.5M int8-target student shape (and the 1M shape where noted), the existing assistant corpus and held-out benchmark, 2 seeds per arm, paired item-level comparison with 95% intervals (CLT for binary metrics, paired bootstrap for scores). Each SFT run at this size is minutes to an hour; the teacher is only needed for E4's expansion and E5's labels.

**E1. Prompt-token loss weight.** Arms: prompt weight 0 (current), 0.1, 0.3; `Result:` always masked. Metrics: turn-format validity, judge pass rate on the held-out benchmark, dev reply perplexity. Threshold: adopt a nonzero weight only if judge pass rate improves by at least 3 points with the paired 95% interval excluding 0 across both seeds, and format validity does not drop by more than 1 point. Falsified if all arms are within the interval of weight 0.

**E2. Known-only SFT vs all-facts SFT (Gekhman test).** Classify each factual SFT example as known or unknown by the pretrained base (greedy exact match of the answer span, or answer log-prob above a threshold set on a dev split). Arm A: all examples. Arm B: known examples kept, unknown ones rewritten as `Call: lookup` traces. Metric: on 300 held-out closed-book factual questions, the confident-wrong rate (a definite factual claim that is wrong) and accuracy on base-known facts. Threshold: arm B cuts the confident-wrong rate by at least 30% relative with known-fact accuracy within 2 points. Falsified if confident-wrong rates are within the paired interval.

**E3. Counterfactual Result training for faithfulness.** Arm A: SFT with only true Results. Arm B: plus 20% counterfactual Results (value and answer swapped together), 10% distractor Results and 5% empty Results. Metrics: memorization ratio MR on 300 counterfactual items, exact copy accuracy on 300 true-Result items, abstention rate on empty Results. Threshold: arm B reaches MR at most 0.10 with true-Result copy accuracy at least 90% and does not lose more than 2 points of true-Result accuracy vs arm A. Run at 1M and 3.5M to see whether faithfulness holds at the smaller size.

**E4. ROM index retrieval quality (CPU only, light).** Build a 30K to 40K fact store (Wikidata-derived one-fact sentences, CC0) and a quantized index as in 4.4, with and without doc2query expansion by the local teacher (5 questions per fact, run overnight or in a GPU gap). Queries: 500 teacher-generated paraphrase questions plus 100 owner-written questions about facts in the store, and 100 about facts not in the store. Metrics: top-1 and top-3 recall, false-hit rate on not-in-store questions at a score threshold, index size, and a host simulation of postings read per query. Thresholds: index under 1.5 MiB; 8-bit quantized top-1 within 1 point of float BM25 (BM25S as reference); expansion adds at least 5 points top-1; top-1 at least 60% on owner-written in-store questions; at most 1,500 postings per query. Falsified (design rejected) if top-1 on owner-written questions stays under 40%.

**E5. Post-SFT method comparison.** From the SFT checkpoint, sample 8 replies per prompt on 5K training prompts; label with deterministic checks (Call AST, Result copy) and the judge. Arms: RFT on passing samples; KTO on pass/fail labels; DPO with teacher rewrite as chosen and a failing student sample as rejected; a random-label KTO control. Metrics: paired judge win rate vs SFT (both orders), Call AST exact match, mean reply length, chosen log-prob trend for DPO. Threshold: an arm is adopted if its win rate is at least 55% with the interval above 50%, AST match does not drop, length grows by under 20%, and it beats the random-label control by at least 5 points. Falsified if no arm beats the random control.

**E6. Judge validation.** The owner labels 300 student replies (pass/fail on correctness, format and Result faithfulness). Compute Scott's pi or Cohen's kappa for the local judge, leniency (judge pass minus owner pass), swap consistency on 200 pairs, dummy-answer acceptance ("Yes", "Sure", empty), and self-preference: judge score difference between a Qwen-style rewrite and a plain correct rewrite of the same answer. Threshold: keep the judge for decisions only if kappa is at least 0.6, swap consistency at least 90%, dummy acceptance under 5%, and self-preference gap under 5 points; otherwise switch decisions to reference-based checks plus a different-family judge, with Trust-or-Escalate style abstention.

---

## 8. Bibliography (new in this survey)

arXiv entries: title matched through the arXiv export API (batches of Dec 12, 2026) or the arXiv abstract page.

**SFT and small instruction models**
- Cheng, Chen, Helwani, Srinivasan, Zettlemoyer, Gollakota (2026). Micro Language Models Enable Instant Responses. https://arxiv.org/abs/2604.19642
- Shi et al. (2024). Instruction Tuning With Loss Over Instructions. https://arxiv.org/abs/2405.14394
- Chatterjee et al. (2025). On the Effect of Instruction Tuning Loss on Generalization (WIT). https://arxiv.org/abs/2507.07817
- Cheng, D. et al. (2024). Instruction Pre-Training: Language Models are Supervised Multitask Learners. https://arxiv.org/abs/2406.14491
- Capone, Bondielli, Lenci (2025). CLASS-IT: Conversational and Lecture-Aligned Small-Scale Instruction Tuning for BabyLMs. https://arxiv.org/abs/2510.25364
- Li et al. (2025). Small Models Struggle to Learn from Strong Reasoners. https://arxiv.org/abs/2502.12143
- Busbridge et al. (2025). Distillation Scaling Laws. https://arxiv.org/abs/2502.08606
- Zhou et al. (2023). LIMA: Less Is More for Alignment. https://arxiv.org/abs/2305.11206
- Muennighoff et al. (2023). Scaling Data-Constrained Language Models. https://arxiv.org/abs/2305.16264
- Lambert et al. (2024). Tulu 3: Pushing Frontiers in Open Language Model Post-Training. https://arxiv.org/abs/2411.15124
- Biderman et al. (2023). Pythia. https://arxiv.org/abs/2304.01373
- SmolLM2-135M-Instruct model card. https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct
- SmolLM3 blog (Hugging Face, 2025). https://huggingface.co/blog/smollm3

**Self-distillation, preference and RL**
- Zelikman et al. (2022). STaR: Bootstrapping Reasoning With Reasoning. https://arxiv.org/abs/2203.14465
- Gulcehre et al. (2023). Reinforced Self-Training (ReST) for Language Modeling. https://arxiv.org/abs/2308.08998
- Singh et al. (2023). Beyond Human Data: Scaling Self-Training for Problem-Solving with Language Models. https://arxiv.org/abs/2312.06585
- Dong et al. (2023). RAFT: Reward rAnked FineTuning for Generative Foundation Model Alignment. https://arxiv.org/abs/2304.06767
- Yuan et al. (2023). Scaling Relationship on Learning Mathematical Reasoning with Large Language Models. https://arxiv.org/abs/2308.01825
- Liu et al. (2023). TinyGSM: achieving >80% on GSM8k with small language models. https://arxiv.org/abs/2312.09241
- Havrilla et al. (2024). Teaching Large Language Models to Reason with Reinforcement Learning. https://arxiv.org/abs/2403.04642
- Zhao et al. (2025). Echo Chamber: RL Post-training Amplifies Behaviors Learned in Pretraining. https://arxiv.org/abs/2504.07912
- Zhang, Neubig, Yue (2025). On the Interplay of Pre-Training, Mid-Training, and RL on Reasoning Language Models. https://arxiv.org/abs/2512.07783
- (2026). Towards Robust Reinforcement Learning for Small-Scale Language Model Agents. https://arxiv.org/abs/2607.25091
- Shao et al. (2025). Spurious Rewards: Rethinking Training Signals in RLVR. https://arxiv.org/abs/2506.10947
- Yue et al. (2025). Does Reinforcement Learning Really Incentivize Reasoning Capacity in LLMs Beyond the Base Model? https://arxiv.org/abs/2504.13837
- Dang, Ngo (2025). Reinforcement Learning for Reasoning in Small LLMs: What Works and What Doesn't. https://arxiv.org/abs/2503.16219
- Zeng et al. (2025). SimpleRL-Zoo. https://arxiv.org/abs/2503.18892
- Shao et al. (2024). DeepSeekMath (GRPO). https://arxiv.org/abs/2402.03300
- DeepSeek-AI (2025). DeepSeek-R1. https://arxiv.org/abs/2501.12948
- Rafailov et al. (2023). Direct Preference Optimization. https://arxiv.org/abs/2305.18290
- Hong, Lee, Thorne (2024). ORPO: Monolithic Preference Optimization without Reference Model. https://arxiv.org/abs/2403.07691
- Meng, Xia, Chen (2024). SimPO: Simple Preference Optimization with a Reference-Free Reward. https://arxiv.org/abs/2405.14734
- Ethayarajh et al. (2024). KTO: Model Alignment as Prospect Theoretic Optimization. https://arxiv.org/abs/2402.01306
- Azar et al. (2023). A General Theoretical Paradigm to Understand Learning from Human Preferences (IPO). https://arxiv.org/abs/2310.12036
- Razin et al. (2024). Unintentional Unalignment: Likelihood Displacement in Direct Preference Optimization. https://arxiv.org/abs/2410.08847
- Tunstall et al. (2023). Zephyr: Direct Distillation of LM Alignment. https://arxiv.org/abs/2310.16944

**Tool use**
- Schick et al. (2023). Toolformer: Language Models Can Teach Themselves to Use Tools. https://arxiv.org/abs/2302.04761 (775M quote: NeurIPS 2023 paper, https://proceedings.neurips.cc/paper_files/paper/2023/file/d842425e4bf79ba039352da0f658a906-Paper-Conference.pdf)
- Patil et al. (2023). Gorilla: Large Language Model Connected with Massive APIs. https://arxiv.org/abs/2305.15334
- Patil et al. (2025). The Berkeley Function Calling Leaderboard (BFCL). ICML 2025. https://proceedings.mlr.press/v267/patil25a.html
- Erdogan et al. (2024). TinyAgent: Function Calling at the Edge. https://arxiv.org/abs/2409.00608
- Chen, Li (2024). Octopus v2: On-device language model for super agent. https://arxiv.org/abs/2404.01744
- Lin et al. (2024). Hammer: Robust Function-Calling for On-Device Language Models via Function Masking. https://arxiv.org/abs/2410.04587
- Zhang et al. (2024). xLAM: A Family of Large Action Models. https://arxiv.org/abs/2409.03215
- Liu et al. (2024). APIGen. https://arxiv.org/abs/2406.18518
- Liu et al. (2024). ToolACE. https://arxiv.org/abs/2409.00920
- Shen et al. (2024). Small LLMs Are Weak Tool Learners: A Multi-LLM Agent. https://arxiv.org/abs/2401.07324
- Taheri et al. (2026). Small Reasoning Models are Instruction Followers in Function Calling. https://arxiv.org/abs/2608.22472
- Tam et al. (2024). Let Me Speak Freely? https://arxiv.org/abs/2408.02442
- Geng et al. (2025). JSONSchemaBench. https://arxiv.org/abs/2501.10868
- (2026). Calibration is the Bottleneck: An Action-Class Diagnostic of Multi-Turn Tool-Calling. https://arxiv.org/abs/2609.00949
- (2026). Not Every Call Needs a Frontier Model: Per-Call-Site Evaluation of Small Language Models in a Deployed Agentic Home-Automation System. https://arxiv.org/abs/2610.09021
- (2026). Robust Tool Use via Fission-GRPO: Learning to Recover from Execution Errors. https://arxiv.org/abs/2601.15625
- FunctionGemma 270M model card (Google, Gemma license). https://huggingface.co/google/functiongemma-270m-it

**Knowledge, retrieval and faithfulness**
- Allen-Zhu, Li (2024). Physics of Language Models: Part 3.3, Knowledge Capacity Scaling Laws. https://arxiv.org/abs/2404.05405
- Allen-Zhu, Li (2023). Part 3.1, Knowledge Storage and Extraction. https://arxiv.org/abs/2309.14316
- Allen-Zhu, Li (2023). Part 3.2, Knowledge Manipulation. https://arxiv.org/abs/2309.14402
- Morris et al. (2025). How much do language models memorize? https://arxiv.org/abs/2505.24832
- Kandpal et al. (2022). Large Language Models Struggle to Learn Long-Tail Knowledge. https://arxiv.org/abs/2211.08411
- Gekhman et al. (2024). Does Fine-Tuning LLMs on New Knowledge Encourage Hallucinations? https://arxiv.org/abs/2405.05904
- Roberts, Raffel, Shazeer (2020). How Much Knowledge Can You Pack Into the Parameters of a Language Model? https://arxiv.org/abs/2002.08910
- Mallen et al. (2022). When Not to Trust Language Models (PopQA). https://arxiv.org/abs/2212.10511
- Ram et al. (2023). In-Context Retrieval-Augmented Language Models. https://arxiv.org/abs/2302.00083
- Wang et al. (2023). Shall We Pretrain Autoregressive Language Models with Retrieval? https://arxiv.org/abs/2304.06762
- Izacard et al. (2022). Atlas. https://arxiv.org/abs/2208.03299
- Min et al. (2022). Nonparametric Masked Language Modeling. https://arxiv.org/abs/2212.01349
- Pandey (2026). Can Small Language Models Use What They Retrieve? https://arxiv.org/abs/2603.11513
- Zhang et al. (2024). RAFT: Adapting Language Model to Domain Specific RAG. https://arxiv.org/abs/2403.10131
- Asai et al. (2023). Self-RAG. https://arxiv.org/abs/2310.11511
- Liu et al. (2023). Lost in the Middle. https://arxiv.org/abs/2307.03172
- Longpre et al. (2021). Entity-Based Knowledge Conflicts in Question Answering. https://arxiv.org/abs/2109.05052 ; https://aclanthology.org/2021.emnlp-main.565/
- Shi et al. (2023). Trusting Your Evidence: Hallucinate Less with Context-aware Decoding. https://arxiv.org/abs/2305.14739
- Zhou et al. (2023). Context-faithful Prompting for Large Language Models. https://arxiv.org/abs/2303.11315
- Ming et al. (2024). FaithEval. https://arxiv.org/abs/2410.03727
- Niu et al. (2023). RAGTruth. https://arxiv.org/abs/2401.00396
- Min et al. (2021). NeurIPS 2020 EfficientQA Competition: Systems, Analyses and Lessons Learned. https://arxiv.org/abs/2101.00133
- Lewis et al. (2021). PAQ: 65 Million Probably-Asked Questions and What You Can Do With Them. https://arxiv.org/abs/2102.07033
- Ma et al. (2021). A Replication Study of Dense Passage Retriever. https://arxiv.org/abs/2104.05740
- Thakur et al. (2021). BEIR. https://arxiv.org/abs/2104.08663
- Lin, Trotman (2015). Anytime Ranking for Impact-Ordered Indexes. ICTIR. https://doi.org/10.1145/2808194.2809477 (403 to scripts; PDF https://cs.uwaterloo.ca/~jimmylin/publications/Lin_Trotman_ICTIR2015.pdf)
- Mackenzie et al. (2021). Wacky Weights in Learned Sparse Representations and the Revenge of Score-at-a-Time Query Evaluation. https://arxiv.org/abs/2110.11540
- Lu (2024). BM25S: Orders of magnitude faster lexical search via eager sparse scoring. https://arxiv.org/abs/2407.03618
- Nogueira et al. (2019). Document Expansion by Query Prediction. https://arxiv.org/abs/1904.08375
- Mallia et al. (2021). Learning Passage Impacts for Inverted Indexes (DeepImpact). https://arxiv.org/abs/2104.12016
- Weinberger et al. (2009). Feature Hashing for Large Scale Multitask Learning. https://arxiv.org/abs/0902.2206
- Robertson, Zaragoza (2009). The Probabilistic Relevance Framework: BM25 and Beyond. https://doi.org/10.1561/1500000019 (403 to scripts; not machine-checked)

**Evaluation**
- Zheng et al. (2023). Judging LLM-as-a-Judge with MT-Bench and Chatbot Arena. https://arxiv.org/abs/2306.05685
- Wang et al. (2023). Large Language Models are not Fair Evaluators. https://arxiv.org/abs/2305.17926
- Thakur et al. (2024). Judging the Judges. https://arxiv.org/abs/2406.12624
- Dubois et al. (2024). Length-Controlled AlpacaEval. https://arxiv.org/abs/2404.04475
- Panickssery et al. (2024). LLM Evaluators Recognize and Favor Their Own Generations. https://arxiv.org/abs/2404.13076
- Tan et al. (2024). JudgeBench. https://arxiv.org/abs/2410.12784
- Kim et al. (2024). Prometheus 2. https://arxiv.org/abs/2405.01535
- Jung, Brahman, Choi (2024). Trust or Escalate: LLM Judges with Provable Guarantees for Human Agreement. https://arxiv.org/abs/2407.18370
- Miller (2024). Adding Error Bars to Evals. https://arxiv.org/abs/2411.00640
- Madaan et al. (2024). Quantifying Variance in Evaluation Benchmarks. https://arxiv.org/abs/2406.10229
- Heineman et al. (2025). Signal and Noise. https://arxiv.org/abs/2508.13144
- Maia Polo et al. (2024). tinyBenchmarks. https://arxiv.org/abs/2402.14992
- Koehn (2004). Statistical Significance Tests for Machine Translation Evaluation. https://aclanthology.org/W04-3250/
- Efron (1979). Bootstrap Methods: Another Look at the Jackknife. https://doi.org/10.1214/aos/1176344552

**Caveats.** Several 2026 entries are single-author or very recent preprints without peer review (2603.11513, 2607.25091, 2608.22472, 2609.00949, 2610.09021, 2601.15625); their numbers are as reported. Entries marked "(2026)" without an author name: names were not extracted. Secondary-source numbers: the EfficientQA 29M system's size and scores (search snippets of the report), the Toolformer 775M quote (search snippets of the NeurIPS paper), and the DPR replication numbers. The ROM index sizing and cycle counts in 4.4 are estimates with no parity tier.
