# Model and cartridge experiment protocol

Use this alongside the [model program](model-program.md) and [training playbook](training-playbook.md). The goal is to improve the playable cartridge at a fixed board, response budget and quality target. Keep a simple control for every model and measure what the learned component contributes.

## Fit and measure the board

For a tied transformer with vocabulary V, model width d, hidden width h, L layers and KV width k, the learned parameter count is `V*d + d + L*(2*d*d + 2*d*k + 3*d*h + 2*d)`. The stock shape has 260,032 parameters. The two trained assistant shapes have 1,105,536 and 3,513,088 parameters. Grouped-query attention reduces KV width while preserving the number of query heads. Count key/value payload, scales, alignment and per-layer placement separately in the WRAM ledger. [Grouped-query attention](https://aclanthology.org/2023.emnlp-main.298/)

| Code packing | Maximum on 4 MiB | Maximum on 6 MiB |
| --- | ---: | ---: |
| Three weights per byte | 10,223,616 | 16,515,072 |
| Four weights per byte | 13,631,488 | 22,020,096 |
| Five weights per byte | 17,039,360 | 27,525,120 |

These code-only ceilings reserve 768 KiB. Account for mixed precision, padding, lookup data, scales, program, audio, text and facts in the built image. An 8-bit byte offset can address at most 128 disjoint 16-bit entries, so the simple lookup supports all 81 four-trit patterns. Five ternary weights have 243 patterns. A different kernel, activation constraint or weight codebook is required. Verify end-to-end quality at equal ROM bytes before choosing it. BitNet establishes feasibility of ternary training at another scale. These experiments decide whether it works here. [Capacity math](capacity-math.md) · [BitNet b1.58](https://arxiv.org/abs/2402.17764)

Fit time from native component measurements. Include table builds per distinct input, row setup and output, grouped weights with partial groups rounded up, requantization, recurrent and attention work, dispatch, and the live screen and audio workload. Vary row width, row count, fast and slow bank reads, and mirror and long WRAM tables. Check the fitted model against held-out projection sizes and a whole token on both cores. Keep emulated master clocks, fields and physical measurements distinct. Dividing by 21.477 MHz gives NTSC master-clock seconds for the timed work, subject to the clock and workload assumptions. The [native T0 projection checks](../verification.md#native-ternary-projections) include setup for groups of three and four. The [four-level input study](../verification.md#four-level-activation-lookup) changes the input representation. Report its quality separately. Whole-token ternary costs with the display active remain open (#87, #133).

An exact dot product requires representable operands and partial sums. To prove correctness under any reduction order, bound the sum of absolute products against the relevant arithmetic limit. Width 688 at int8 magnitudes up to 127 allows 11,096,752, above signed 24-bit maximum 8,388,607. A candidate needs a stricter proved activation or row bound, a checked wider accumulator, or an explicit chunking contract. Test ties, endpoint and saturation behavior per operation and compare the actual CPU and CUDA executors to the versioned reference (#94, #121, #122). [Stock arithmetic and bounds](../math.md)

For Fast, measure time from controller confirm to first useful response, full-turn latency and interrupt delay by prompt length. Record model time alongside the rule and card paths. For Quality, compare routed candidates at equal board bytes and a measured active compute budget. For Overnight, compare Quality, wider routing, a dense writer and a plan/draft/revise control on identical long-form requests. Count every prefill, generated and discarded token, save, check and replay in the total budget. At 30 to 90 seconds per token a full day contains at most 960 to 2,880 raw token slots before those costs [derived from estimates, no parity tier]. Use unseen requests with names removed or swapped and plausible distractors. Confirm the quality gain by blinded paired judgments and factual checks. Research on adaptive inference effort supplies the comparison to try. The cartridge measurements decide where it helps. [Test-time compute](https://arxiv.org/abs/2408.03314)

## Budget the turn before training

Use the [turn accounting rules](../math.md#work-through-the-last-decision) to compare a generated answer with a direct tool response. The counts include BOS. A cached prefix must be identical to the first IDs of the complete prompt including any boundary merges. Reuse only an exact prefix with compatible state. A retrieved passage encoded independently has different earlier context. Rotating keys alone cannot reconstruct the missing attention. Evaluate separately trained block attention as a new architecture if needed. [Block-Attention](https://arxiv.org/abs/2409.15355)

```sh
tokens4snes-cli turn-budget --prompt-ids 40 --call-ids 4 --result-ids 12 --reply-ids 30
tokens4snes-cli turn-budget --prompt-ids 40 --call-ids 4 --reply-ids 0
tokens4snes-cli turn-budget --prompt "What is the capital of Peru?" --reply-ids 8 --shape s2
```

| Stock scenario | Forward passes | Classifiers | Dense MACs | Estimated first / complete, bus seconds |
| --- | ---: | ---: | ---: | ---: |
| Read result and generate answer | 85 | 34 | 22,710,912 | 575.842 / 1,020.539 |
| Tool renders a template | 43 | 4 | 10,478,592 | 404.440 / 404.440 |

Both rows are projections with **no turn parity**. Only the three FastROM source positions have T1/T2 parity. First means the first sampled reply ID or the last call ID that triggers the template. Tool execution and screen updates still cost time. In the template case the tool writes the answer without feeding the result back into the model. This saves 42 forward passes in this example. It cannot correct a wrong call or argument. Compare time to a useful answer and successful task completion on both paths.

### Matched-cost assistant study

Treat the [earlier architecture study](arch-experiments.md) as a TinyStories screening result on estimated costs. Repeat on assistant text before choosing a core. A proposed 1 or 4 second mean live budget (no parity tier) needs a resized int8 baseline. The fixed stock model already costs 7.21 bus seconds at position 1 (FastROM, T1/T2 parity). Keep it outside the matched arms. If a baseline cannot fit a budget, mark that cell infeasible. Require the same board, tokenizer and instrumented workload per comparison. Fit on development traces and check a disjoint set of turn lengths and tool paths before using a 5% cost tolerance.

1. Compare a scaled int8 transformer, a windowed ternary transformer, a recurrent ternary core and the same recurrent core with hashed bigrams and trigrams. Check measured table construction and cache costs first. Charge padding and each unique input separately. Keep a dense control with equivalent active cost.
2. Test experts and product-key storage one at a time against the recurrent memory control. Hold tool access, fact records, result presentation and allowed actions fixed. Isolate retrieval, copying and simplified teacher data through paired additions. Report model-off, rules-only and oracle-call controls. Score tool selection, arguments, resulting state, grounded answer and unsupported assertions separately.
3. List each run by architecture, budget, data version, initialization and seed before launch. For example, eight arms at two live inference budgets of 1 and 4 seconds (proposed, no parity tier) and three seeds take 48 fits. Adding three of those arms at 16 and 64 seconds takes 18 more. The 1 and 4 second points are the first two rungs of the same inference-cost ladder. A separate training-token ladder requires its own run count. Reuse only identical runs. Count vocabulary sweeps and repeats separately. Forecast GPU time from each shape's measured local tokens per second and actual token budget, including validation and checkpoint time.
4. Predeclare primary endpoints, pairings and multiplicity correction across arms and budgets. Plan power by independent family count and observed discordance. Use family-level paired intervals, report the spread across seeds, and check lower success and upper error bounds against declared thresholds. Reusing families across seeds does not create independent observations. Recheck the winner after integer conversion and then against native traces.

## Freeze the evidence before training

- Define source revision, byte digest, license, language, allowed use, normalization, parent checkpoint and any teacher or rewrite lineage. Keep evaluation exposure from upstream checkpoints explicit where it cannot be reconstructed. Fingerprint actual token and index bytes, tokenizer, selected windows and masks. Verify index bounds, split counts and hashes when loading a release candidate (#88, #104, #127, #153).
- Assign scenario or source-document families before making paraphrases, counterfactuals, translations, tool variants or teacher rewrites. Scan both exact duplicates and near duplicates across train, dev and test with known positive and negative fixtures (`tokens4snes-train overlap-scan --check-fixtures` and `tokens4snes-train overlap-scan --input <corpus.txt>`). Scan all conversation turns, tagged and untagged text, and derived artifacts in scope. Keep public fixed probes as diagnostics. Version the independent sealed families separately. [Training data deduplication](https://aclanthology.org/2022.acl-long.577/)
- Verify tool traces by executing the declared local handler and recording expected argument values and final state. Use independently authored negative and reset cases for release evaluation. Useful failures include a familiar tool with bad arguments, an unsupported tool, an ambiguous request, plausible but wrong tool output, a stale card and a power cut during a write (#138 to #141). [State-based tool evaluation](https://arxiv.org/abs/2406.12045)
- Use the same raw prompts, data families and references for competing tokenizers. Track bytes and turns seen as well as tokens. Compare both matched data exposure and matched GPU time when vocabulary or framing changes. For judge-assisted data selection, establish blinded independent labels, disagreement and abstention rates, missing-result reporting, and answer-order and length controls before using scores (#134, #136, #137).

### Source checks for the current development wave

The five assistant files and three pilot shards are text training inputs. The local runs use no external teacher. Record upstream generation separately from local teacher inference. Keep the following provenance in the release review (#49, #171).

| Pinned source card | Development use | Additional review |
| --- | --- | --- |
| [Instruction following and chat v4](https://huggingface.co/datasets/nvidia/Nemotron-SFT-Instruction-Following-Chat-v4/blob/53cb67a8ecb33dc445f9f3a2d23460d02ec7c3c6/README.md) | Three OpenMDW-1.1 files | WildChat and LMArena prompt terms |
| [Agentic SFT v4](https://huggingface.co/datasets/nvidia/Nemotron-SFT-Agentic-v4/blob/18b60c5a9925a85b6c45a6b6ca53e57a18701a51/README.md) | OpenMDW-1.1 tool calls | Persona grounding under CC BY 4.0 |
| [Agentic v1](https://huggingface.co/datasets/nvidia/Nemotron-Agentic-v1/blob/ea36074628ef1a48692015d15980d3b9525d0b46/README.md) | CC BY 4.0 interactive agent data | Glaive function-calling source under Apache 2.0 |
| [Specialized v1](https://huggingface.co/datasets/nvidia/Nemotron-Pretraining-Specialized-v1/blob/8c4581f6d27b77bf4b71ed957dcb227263fd5931/README.md) | CC BY 4.0 STEM-SFT and RQA pilot shards | Check the model distribution notices for Qwen, DeepSeek and Phi-4 |
| [Specialized v1.2](https://huggingface.co/datasets/nvidia/Nemotron-Pretraining-Specialized-v1.2/blob/26596ceb5e32355d31efb6703c6b960eeab0c275/README.md) | Generative shard filtered to CC BY 4.0 rows | Check sample licenses and the DeepSeek distribution notice |

For the 18 prompt-weight trials the six stock runs start from the published stock checkpoint. The other twelve start from the two pilot parents. Earlier runs using the Wiki-Rewrite mix remain separate host experiments under the share-alike decision in #171. A license label or a matching digest alone cannot clear a checkpoint for distribution. Preserve the release hold for each lineage pending review of notices, attribution and intended use.

## Compare whole tasks

Write down the baseline, primary outcome, meaningful improvement, cost cap and stopping rule before a sweep. Keep the same starting checkpoint and paired seed where possible. Report individual seeds and scored target counts. For reply weighting, hold the runtime result mask fixed across arms and vary the user/system prompt weight. The earlier all-token baseline also scored result text and remains a historical comparison (#142). Use development families for selecting thresholds and schedules. A sealed run confirms the frozen candidate.

Keep per-case records with stable case and family IDs, checkpoint and corpus digests, seed, timing, scorer version and discrete outcomes. Pair candidate and control on the same families. Resample whole families for intervals on deltas and recompute ratio metrics such as bits per byte inside each resample. For sparse binary strata, report counts and interval bounds with the actual denominator. Size a confirmation set for the desired bound and power using dev data. Seeds and turns within a scenario share information and cannot inflate the independent sample count (#96, #139). [Paired bootstrap comparison](https://aclanthology.org/W04-3250/) · [Binomial intervals](https://doi.org/10.1214/ss/1009213286)

The current 11/24 versus 7/24 tool-name matches for the 3.5M arms are preliminary. The aggregate report lacks per-case pairing and neither count tests argument values or final state. Report rule-only and model-off controls, correct action and arguments, authorized effects, grounded answer, latency and recovery separately. Use paired player or listener comparisons for qualities that a deterministic scorer cannot see.

## Refine the cartridge

Pack each promising dev candidate and exercise the normal controller route, including cancel, resume and power cuts when the cartridge saves. Keep a ranked ledger of failures and refine the model, data, cartridge behavior or measurement that caused them. Use a fresh sealed confirmation set if findings from a previous sealed run guided changes. Promotion requires the task-specific quality gain, the declared integer contract, byte-exact native parity and the board budget. GPU float runs choose what to pursue. Publish the model suite only after refinement, rights review and reproducibility checks (#49, #153, #171).
