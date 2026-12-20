# Console assistant: a general, agentic language model

> **Status, December 2026.** Six fine-tuned stock-shape students match the integer reference in two short T1/T2 replays per cartridge mapping on both emulators. All six still miss the development tool prompts. The larger models have host results only. [Compare checkpoints and replays](#prompt-weight-experiment).

## What this model is

A general assistant for the console, not a game character. A player or a program types a request; the model answers in plain text or asks a tool to do the work. It is trained on general chat and tool-use data. Nothing is filtered by topic or age. Data is filtered by form (plain ASCII, no code blocks, tables or links), by length (one exchange fits the cartridge's 256-position cache) and by language (a rough English test, because the vocabulary and the tests are English).

It is the first custom language model target, ahead of any game-specific model. Game models can start from it later.

## What it can be on a SNES

The stock model runs end to end at about 36,000 int8 weights per second (259,328 weights in 7.21 s at position 1; T1/T2 parity, FastROM bus model, measured on the stock kernels), so a model's size is a choice of speed, not a hard limit. Slow is a valid use: an assistant that answers in a minute is fine for background or overnight work.

| Use | Parameters | Time per token | Status |
| --- | --- | --- | --- |
| Interactive, stock shape | 260K | 7.21 s at position 1, 27.75 s at position 255 | T1/T2 parity, FastROM bus model, measured on the stock kernels |
| Radio or teletype pace | about 1M | about 10 to 30 s | estimate, no parity tier |
| Ambient, answers while you play | about 3.5M int8 | about 35 s to 2 min | estimate, no parity tier |
| Overnight | about 15M ternary | about 2.5 min | estimate, no parity tier |

The model does not have to know everything. It has to know when to ask. Facts, arithmetic, the clock and saved notes are cheap for the console to look up and expensive for a tiny model to memorize, so the training data teaches tool calls.

## Turn format

One conversation is plain ASCII lines, each opened by its speaker:

```text
System: Keep answers brief.
User: What is 37 times 12?
Call: multiply(a=37, b=12)
Result: 444
Bot: 37 times 12 is 444.
```

- `User:` is the player or a calling program.
- `Bot:` is the model's answer. A conversation always ends on one.
- `Call: name(key=value, ...)` is a tool request, always on one line. **Planned runtime behavior** (no cartridge or host runtime does this yet; the probes and the benchmark stop the decode at the same point): the runtime stops the model at the end of a `Call:` line, runs the tool and appends a `Result:` line with its output, then lets the model continue. So calls come one at a time, each followed by its own result.
- `System:` is an optional short instruction (160 characters at most). A conversation with a longer system prompt is refused, not trimmed: its answers would follow instructions the model never sees.

Reasoning traces in the source data are dropped: there is no room for them in 256 positions.

## Data

`tokens4snes-train assist-export` converts OpenAI-style `messages` JSONL into this format. It keeps the longest opening of each conversation that fits the token budget and ends on an answer, folds common typography to ASCII, strips Markdown, and refuses code, tables, links and other scripts. The report lists every reason a conversation was refused.

What else the export does:

- **Markdown.** Emphasis marks are removed only as a balanced pair around text (`**Bold**`, `*soft*`). Marks that are content stay: `2**3`, `5*.5`, a blank of `____`, `__init__`, `#1 pick`.
- **English test.** Only what people said is tested (User and Bot text, not calls or results). A text under 25 words passes unless it is plainly another language; a longer one needs at least 12% common English function words.
- **Tool order.** Parallel tool calls are rewritten as one call, then its result, matched by `tool_call_id`. A trace that cannot be put in that order is refused (`ToolOrder` in the report).
- **Openings.** Turns before the first User turn are dropped.
- **Split families.** Each conversation is written with a `<|family:K|>` line keyed by its first User turn (lowercase letters and digits). `corpus` splits by that key, so the same opening question never sits in both the train and the test split. Other corpora keep the document-hash rule.
- **Probes.** A conversation whose first User turn is a probe prompt is refused (`Probe` in the report). The export reads `test/assist/probes.tsv` by default; run it from the repository root or pass `--probes FILE`. It will not run without the probe file.
- **Markers.** Text that contains `<|endoftext|>` or `<|family:`, or a line inside a turn that starts like another turn, is refused (`Marker`).

```sh
tokens4snes-train assist-export --out assist.txt --max-tokens 256 \
  --sources chat.jsonl tool_calling.jsonl
tokens4snes-train corpus --input assist.txt --out corpora/assist --source "..." \
  --revision "t4s-assist-1" --license "openmdw-1.1" --teacher "none" --teacher-license "n/a" --role train
```

Sources, all from NVIDIA's Nemotron releases on Hugging Face:

| Set | License | Use |
| --- | --- | --- |
| Nemotron-SFT-Instruction-Following-Chat-v4 (chat, response-length control, multi-turn) | openmdw-1.1 | General chat, short answers, following instructions |
| Nemotron-SFT-Agentic-v4 (tool_calling) | openmdw-1.1 | Tool calls and answers built from results |

**Teacher rewrites.** `assist-export --too-long FILE` also writes the conversations that were refused only for length. `assist-teach --candidates FILE --out DIR` asks the local teacher (loopback only) to shorten each reference answer to console length, keeps only rewrites that pass the export's own checks, and resumes where it stopped. The teacher's provenance is required and recorded in the run manifest (`--teacher`, `--teacher-revision`, `--teacher-license`, `--runtime`, `--quant`, `--role`), as `teach` requires it. `assist-teach --export FILE --runs DIR...` writes the kept conversations with their split family. No rewrite run has been made yet.

**Reply-only loss.** `train --loss-on replies` scores only the model's own turns: `Bot:` and `Call:` lines and the end of text after them. `User:`, `System:` and `Result:` lines are read but not scored, and plain text without turns is scored in full. The default, `--loss-on all`, scores every token. A reply-only run still logs the all-token dev score in the usual columns, so runs compare, and appends `dev_reply_nats` and `dev_reply_bpb`, the dev score on reply tokens alone. `score --loss-on replies` prints both for any checkpoint.

Weights, corpora and downloads stay outside the repository. Name a model by the SHA-256 of its checkpoint.

## Tests

1. **Dev bits per byte** on the corpus dev split, with `score`.
2. **Behaviour probes.** `tokens4snes-train probe --models a.bin b.bin [--show]` decodes greedily on the held-out prompts in `test/assist/probes.tsv` and stops where the runtime would. Prompt and reply together may fill 256 positions, the cartridge cache (`--positions` changes it). A reply has good form when it opens with `Bot:` or `Call:`, stops at EOS or at the end of a call line, and every call is a well-formed `name(...)`. It passes when it also says an expected answer as a word: `hi` does not match inside `this`, and a number must stand alone. Kinds: `chat` (answer directly), `tool` (should call a tool), `answer` (should answer from a given result). Never train on the probe file; the export refuses conversations that open with a probe prompt. Four of the six `tool` probes (weather, restaurants, currency, flights) ask for tools no cartridge can run. They are known to be out of catalog and will move to an honest-refusal kind when the closed tool catalog is defined.
3. **Held-out benchmark.** `tokens4snes-train heldout --conversations eligible.txt --models a.bin` uses the test bucket of the eligible export. For family-tagged exports, the corpus builder and scorer assign conversations with the same opening question to the same bucket. Each unique test conversation in digest order gives up to two cases from the model's last decision. The tool case compares the tool name and reports response form separately. Answer and chat cases use word-overlap F1 against the reference. Use the [batched protocol](training-playbook.md) for larger runs.
4. **Console parity.** `tokens4snes-cli console-bench --suite inference --emu --model <ckpt> --model-sha256 <sha>` on Snes9x and Mesen-S, SlowROM and FastROM.

## Results

### Reply-only loss on the corrected corpus

The corrected export at `d624652` built 72,630 training conversations (12,679,467 tokens), 639 dev conversations and 579 test conversations. The corpus builder excluded five additional rows that repeated sealed prompts in later turns. Each arm ran on one RTX 4090 with batch 256, sequence length 256, 1,135 updates and learning rate 0.0005. The matched seeds each saw about 50.4M tokens per arm. These are float host results. Both parents used `pre-mix1`, whose publication decision is open (#171).

| Parameters | Loss | Full dev BPB, seeds 1 / 2 | Reply dev BPB, seeds 1 / 2 | Strict probes, seed 1 |
| --- | --- | ---: | ---: | ---: |
| 1.1M | All tokens | 1.14435 / 1.14418 | 1.28882 / 1.28859 | 3/26 |
| 1.1M | Replies only | 1.72124 / 1.73076 | 1.24948 / 1.24820 | 5/26 |
| 3.5M | All tokens | 0.98680 / 0.98765 | 1.05162 / 1.05235 | 6/26 |
| 3.5M | Replies only | 1.52007 / 1.52610 | 1.03252 / 1.03050 | 6/26 |

All four first-seed arms passed zero of six strict tool probes. The bounded evaluator scored both parents and the four first-seed arms on the same 600 cases: 552 chat, 24 tool choice and 24 tool answer.

| Parameters | Checkpoint or loss | Chat form | Chat word F1 | Expected tool name | Tool-answer word F1 |
| --- | --- | ---: | ---: | ---: | ---: |
| 1.1M | Pretrained parent | 173/552 | 0.077 | 0/24 | 0.060 |
| 1.1M | All tokens | 313/552 | 0.160 | 3/24 | 0.390 |
| 1.1M | Replies only | 409/552 | 0.165 | 5/24 | 0.399 |
| 3.5M | Pretrained parent | 211/552 | 0.118 | 0/24 | 0.185 |
| 3.5M | All tokens | 311/552 | 0.199 | 7/24 | 0.564 |
| 3.5M | Replies only | 393/552 | 0.205 | 11/24 | 0.605 |

The reply-only arms score better on reply tokens across both seeds. Tool name matching on this dataset and the separate strict probes measure different behavior. Seed 2 still needs held-out behavior checks. Cartridge integer evaluation and parity for both larger shapes are open under #121 and #142.

**Integer generation.** `probe-int` and `heldout-int` now decode token by token on the host. They reset the integer KV cache for each case. The trainer and CLI use the same transcript rules and evaluator. Greedy ties go to the lowest ID. Either BOS or EOS ends the reply, and a completed call line ends it with a separate syntax check. A new user turn or exhausted budget is an unsuccessful stop. Byte fallbacks are joined before UTF-8 decoding. Verbose output includes prompt IDs, decisions through the stop and the reason. Use [paired decoder comparisons](training-playbook.md) to check whether rounding or precision changes the generated reply. These lexical scores cannot establish correct tool arguments, state changes or factual accuracy. Those require #139.

The corpus manifest SHA-256 is `c471296885cb8cdf721e1630ddb3d8d2ea33fafb2bb1caec47641a7d436ba3cb`. The deduplicated test input export SHA-256 is `96b6d0bcb87e85ae2f51e886ae115f671ce231387c7423433c0cf2cf302abd14`.

### Integer calibration

The seed 1 reply-only students were sensitive to the range of the fixed-point words. The table compares the same weights, data and single-round activation rule with different [fraction counts](../math.md#candidate-int8-study-v1). All numbers are host diagnostics with no native parity. The first 16 dev conversations have 3,177 targets and 5,004 decoded target bytes at sequence length 256. Each score covers all targets including prompt text and EOS. Agreement measures how often the integer and float paths choose the same highest logit. It says nothing about whether an answer is correct.

| Student | R,G,A | Float BPB | Int8 BPB | Agreement | Mean KL (nats) | i16 clamps, residual / norm / other |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1.1M | 11,11,11 | 2.03194 | 2.12211 | 84.67% | 0.08330 | 8,453 / 0 / 5,134 |
| 1.1M | 8,8,9 | 2.03194 | 2.01860 | 90.93% | 0.02561 | 0 / 0 / 0 |
| 3.5M | 11,11,11 | 1.79789 | 2.93385 | 48.13% | 1.49388 | 165,879 / 0 / 108,344 |
| 3.5M | 8,11,11 | 1.79789 | 1.93823 | 79.82% | 0.17504 | 1,062 / 0 / 9,342 |
| 3.5M | 6,6,9 | 1.79789 | 1.81895 | 89.24% | 0.04738 | 0 / 0 / 0 |

The 3.5M residual-only change isolates one large source of error. The others vary multiple scales together. The search tried five settings for 1.1M and eleven for 3.5M. These rows show selected examples. One alternative, 6,6,8, gave lower 3.5M BPB (1.80330) but had 32 residual clamps and weaker agreement (88.26%). Carry 8,8,9 and 6,6,9 into the second development screen below. Neither shape has native parity.

#### Repeat across seeds

[The full receipts and checkpoint hashes](https://github.com/pueo-labs/tokens4snes/issues/121) cover 623 more development conversations (indices 16 through 638), with 54,831 reply targets across 85,417 reply bytes. These earlier reply-only models use the original pretraining mix. The following host results use single rounding and 256-position windows. Agreement measures the fraction of teacher-forced reply targets for which the integer and float models chose the same top token. Clamps cover the whole pass. The final column uses a separate 26-case greedy development probe with a 120-token generation limit.

| Size and seed | R,G,A | Float reply BPB | Integer reply BPB | Agreement | Residual clamps | Lexical passes |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1.1M seed 1 | 8,8,9 | 1.24416 | 1.25697 | 94.36% | 0 | 3/26 |
| 1.1M seed 2 | 8,8,9 | 1.24289 | 1.25469 | 94.42% | 0 | 4/26 |
| 3.5M seed 1 | 6,6,9 | 1.02799 | 1.04709 | 93.36% | 0 | 8/26 |
| 3.5M seed 2 | 6,6,9 | 1.02598 | 1.04810 | 92.97% | 1,246 | 6/26 |

All four scored zero of six on tool calls. The second 3.5M seed also clipped 52 residual lanes during free generation. The first seed serves as a zero-clamp control for the [host residual guard](../math.md#candidate-int8-study-v1). Keep model quality, arithmetic agreement and native parity as separate gates. Development probes have already influenced the experiment design.

The 1.1M checkpoint SHA-256 is `9495292f1b2e64ed09dd6e2565db873f8182e51d15611495d959dfb4dfecb070`. The 3.5M digest is `cb0a8d18360cef3e6cdebe30da019916a9d5aab6de693269bc8870d6e227a948`. Use the manifest above and the [playbook](training-playbook.md) with `--eval-docs 16 --offset-docs 0` to repeat the calibration. This short CPU diagnostic ran during a separate CUDA pilot. It provides no throughput evidence.

### Prompt weight experiment

Should the student predict some of the user request as well as the reply? For each parent and seed, vary the prompt weight and hold the remaining training settings fixed. Weight zero trains on replies only.

Each of the 18 CUDA runs completed 1,135 updates with batch 256, sequence 256, initial learning rate 0.0005 and prompt loss weight 0, 0.1 or 0.3. Tool results stay masked. Seed 1 saw 50,436,399 training IDs per run and seed 2 saw 50,434,797. These are repeated samples. The stock-shape parent was the published checkpoint. The larger parents came from the three-shard [pretraining pilot](https://github.com/pueo-labs/tokens4snes/issues/134). Differences across shapes include the parent data and arithmetic.

Score the final checkpoint of every run. The full development split contains 639 conversations, 55,644 reply targets and 86,679 reply bytes. It includes the 16 calibration documents. Use the corrected [assistant export](https://github.com/pueo-labs/tokens4snes/issues/134), manifest `c471296885cb8cdf721e1630ddb3d8d2ea33fafb2bb1caec47641a7d436ba3cb`. Use legacy 11/11/11 for stock, single rounding 8/8/9 for 1.1M and single rounding 6/6/9 for 3.5M. The separate 26-case lexical screen allows 120 generated IDs and 256 positions. Lower reply bits per byte (BPB) is better. A lexical pass can still be a poor answer.

| Parameters | Prompt weight | Integer BPB, seed 1 / 2 | Integer passes of 26, seed 1 / 2 | Float passes of 26, seed 1 / 2 |
| ---: | ---: | ---: | ---: | ---: |
| 260,032 | 0 | 1.77988 / 1.78328 | 1 / 0 | 1 / 3 |
| 260,032 | 0.1 | 1.78925 / 1.79339 | 2 / 0 | 0 / 0 |
| 260,032 | 0.3 | 1.80133 / 1.80295 | 1 / 1 | 2 / 1 |
| 1,105,536 | 0 | 1.36792 / 1.36812 | 5 / 2 | 3 / 3 |
| 1,105,536 | 0.1 | 1.36986 / 1.36996 | 5 / 6 | 4 / 4 |
| 1,105,536 | 0.3 | 1.37490 / 1.37540 | 2 / 5 | 3 / 3 |
| 3,513,088 | 0 | 1.14091 / 1.13942 | 6 / 6 | 4 / 6 |
| 3,513,088 | 0.1 | 1.14151 / 1.13779 | 4 / 8 | 5 / 6 |
| 3,513,088 | 0.3 | 1.14161 / 1.14089 | 7 / 6 | 4 / 5 |

Zero prompt weight minimized integer reply BPB for five of six shape and seed pairs. Keep it as a control. The 3.5M model with weight 0.1 passed 8 of 26 probes on seed 2 and 4 of 26 on seed 1. Its best run had 2 of 5 answer hits and 6 of 15 chat hits. Every run missed all six tool prompts in both float and integer generation. Repeating the same prompts across seeds does not create new independent cases. No model passed a release gate.

**Stock cartridge checks.** Each of the six 260,032-parameter checkpoints ran two replays on both SlowROM and FastROM in Snes9x and Mesen-S. All 48 runs matched the integer reference at T1/T2 for the generated IDs, layer receipts, cache and final logits. The emulators agreed on the frame count for each board and replay.

| T1/T2 matched, four output IDs | SlowROM frames | FastROM frames |
| --- | ---: | ---: |
| BOS only, four processed positions | 2,464 to 2,476 | 2,056 to 2,065 |
| Greeting, 11 input IDs and 14 processed positions | 9,860 to 9,902 | 8,208 to 8,243 |

For intuition, divide the BOS frame count by 60 and then by four. That gives about 10.3 seconds per output ID on SlowROM and 8.6 on FastROM for this T1/T2 matched short emulator run, including startup. The greeting takes about 137 seconds total on FastROM under the same approximation. The prompt consumes most positions. Its four output IDs reached only `Bot:` or `Bot: I`. The host chose the stop. These replays establish short-prefix agreement. They do not time a steady stream, a complete useful answer or a physical console. The two larger models have host scores only.

[All checkpoint digests and fine-tuning receipts](https://github.com/pueo-labs/tokens4snes/issues/142) · [Development tools and controls](https://github.com/pueo-labs/tokens4snes/issues/138) · [Reproduction commands](training-playbook.md)

### Retaining chat during tool training

On December 14, 2026, eight local CUDA runs started from the same 260,032-parameter stock chat checkpoint (seed 1, prompt weight 0.1). Each pair below varies only the fine-tuning seed, 138 then 139. Each run used 800 updates, 32 windows per batch, length 96, peak learning rate 0.001 and prompt weight 0.1. The primary set contains tool traces and no-call contrasts. The replay set draws ordinary training conversations from the corrected chat corpus. Both runs with zero replay reproduced the previous tool-only endpoints byte for byte.

The table reports host integer results at the final update with legacy rounding and 11 fraction bits in each activation group. Chat reply loss uses 639 development conversations, 86,679 bytes and 55,644 targets. The parent scored 1.78925 bits per byte. Lower is better. The unfamiliar wording set has 30 calls and 30 no-call requests. Exact requires ordered arguments and the correct effect. The familiar wording check reuses 30 calls in two template forms and has no negatives. All are development checks.

| Replay windows / 32 | Tool windows over 800 updates | Chat reply BPB | Exact calls / 30 | False calls / 30 | Familiar calls / 60 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 25,600 | 7.01736 / 7.00847 | 1 / 1 | 12 / 5 | 58 / 58 |
| 8 | 19,200 | 1.92672 / 1.92762 | 2 / 1 | 3 / 4 | 58 / 58 |
| 16 | 12,800 | 1.86795 / 1.86269 | 0 / 0 | 3 / 1 | 54 / 56 |
| 24 | 6,400 | 1.83531 / 1.82805 | 0 / 0 | 3 / 0 | 1 / 0 |

Eight replay windows retained the familiar calls and reduced the damage to chat loss. Increasing replay to 24 brought chat loss closest to the parent while losing almost all familiar calls. The best unfamiliar score was still 2 of 30. Keep the chat parent and use these mixtures as controls. A low loss alone does not demonstrate a useful answer. The same update count gives different amounts of tool practice and different target weights. Compare exposure-matched runs and a [number-copying control](tool-slots.md) before changing the assistant route. No sealed set was used.

[Training recipe](training-playbook.md#retention-during-tool-training) · [Run evidence](https://github.com/pueo-labs/tokens4snes/issues/138)

### Earlier runs

As of December 12, 2026. Bits per byte is the float dev score from `score` and lower is better. The chat runs below used the default all-token loss and a corpus from the first version of the export (document-hash split, the earlier English and Markdown rules). Corpora built after the export fixes will differ, so new runs do not compare with these rows to the last digit.

**Stock shape (260K), first chat corpus** (93,284 conversations, 15.9M training tokens, 6,000 steps at batch 64):

| Run | Start | Learning rate | Dev bits per byte |
| --- | --- | --- | ---: |
| parent | `stories260K` | 0.0005 | 1.42250 |
| scratch | random | 0.001 | 1.42140 |

The two runs end level, so at this size the model is limited by capacity, and the `stories260K` start gives no lasting advantage.

**Behaviour probes** (26 held-out prompts; form means a well-formed reply or call, pass means it also contains an expected answer). These counts were taken with the first, more lenient scoring (substring matches, no check of the call line, 512 positions) and have not been rerun under the current rules, which can only lower them:

| Model | Form | Pass |
| --- | ---: | ---: |
| `stories260K` | 0 | 0 |
| parent run | 5 | 0 |
| scratch run | 11 | 1 |

A 260K model learns the turn format on some prompts and almost never the content. That is the baseline larger models have to beat.

**Console parity.** One checkpoint of the parent run (step 500) matched the Rust integer reference on Snes9x and Mesen-S in both mappings: generated token IDs, all 1,360 KV-cache bytes, the final logits and every layer checksum (T1/T2 parity; 2,467 SlowROM frames and 2,058 FastROM frames for the receipt prompt). The receipt covers that checkpoint only. The step-6,000 models scored above have not been replayed on either emulator, and the receipt says nothing about answer quality.

**Larger shapes, host only.** Pretraining on about 3.5B tokens of general text (Wikipedia, STEM and question-answer text, chat), 256-token windows, batch 256. These dev scores are on the general mix, so they do not compare with the chat scores above.

| Shape (dim, hidden, layers, heads, KV heads) | Parameters | Tokens seen | Dev bits per byte |
| --- | ---: | ---: | ---: |
| 128, 344, 6, 8, 2 | about 1.1M | 0.91B | 1.68162 |
| 256, 688, 5, 8, 1 | about 3.5M | 1.40B | 1.45536 |

Both runs saw well under one pass of the mix (3.535B training tokens), and both are float scores on the host. The mix includes Wikipedia-derived text under CC BY-SA 4.0 and GFDL, so these checkpoints are host experiments until the share-alike decision in #171.

A separate pilot uses three pretraining shards filtered to CC BY 4.0, with 257,769,591 training tokens. The 1.1M scratch run reached 1.09518 float BPB after 922,946,748 tokens on its own development distribution. The corpus manifest SHA-256 is `2bbbabbeb3c9d7d40ccbd0ac45520a73322038965b89305150f67fe303ce4f22` and the checkpoint SHA-256 is `b6a3e62006af58cd5dd5f40eadd0634245debb964d4a3badc15669d5190735ae`. Score the two pretraining recipes on common data before comparing them. The larger assistant plan is in [model-program.md](model-program.md) section 6 and the commands are in [training-playbook.md](training-playbook.md).

### Schedule comparison on the pilot corpus (#128)

A scaled form of experiment E1 in [pretraining-and-distillation.md](pretraining-and-distillation.md) ran on the same CC BY 4.0 pilot corpus with the 1.1M shape, seeds 1 and 2, batch 256, sequence 256 and peak learning rate 0.002. The cosine arm decays to 10% of peak. The warmup-stable-decay arm is one trunk per seed with a linear decay to zero over the last 20% and `--decay-beta2 0.99`. Its 3,000, 6,000 and 12,000 update rows are cooldown branches forked from the trunk's stable phase at updates 2,400, 4,800 and 9,600 with `--decay-from`. Every row is a float development score on the host over all 1,234 development documents. The 2,000-document option is a cap. None has an integer score or native parity.

| Updates | Tokens seen, seed 1 | Cosine, seed 1 | Cosine, seed 2 | WSD, seed 1 | WSD, seed 2 | Mean difference |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 3,000 | 184,546,922 | 1.19736 | 1.21048 | 1.19215 | 1.19064 | 0.01253 |
| 6,000 | 369,177,823 | 1.14261 | 1.14883 | 1.13124 | 1.12989 | 0.01516 |
| 12,000 | 738,298,233 | 1.10512 | 1.10477 | 1.09062 | 1.08908 | 0.01510 |
| 15,000 | 922,946,748 | 1.09518 | 1.09389 | 1.08041 | 1.07897 | 0.01485 |

Warmup-stable-decay is lower in all eight paired comparisons. At the full length the difference is 0.01477 on seed 1 and 0.01492 on seed 2, above the 0.01 threshold in E1. The smallest single difference is 0.00521 at 3,000 updates on seed 1, where the two cosine seeds are 0.013 apart.

`fit-curve --points` fitted `L(D) = c + a * D^(-b)` to the three branch points of each seed and predicted the 15,000 update score: 1.08067 against 1.08041 measured on seed 1, and 1.07904 against 1.07897 on seed 2. Both errors are under 0.0003, against a limit of 0.01. Three points determine three parameters exactly, so the bootstrap interval from that fit says nothing and is not quoted.

E1 passes at this scale: 0.92B tokens, not the 2B it specifies, on one corpus and one shape. Three cooldown branches cost 4,200 updates on top of the trunk, against 21,000 for the three separate cosine runs they replace. Final checkpoint SHA-256 digests at 15,000 updates: cosine `b6a3e62006af58cd5dd5f40eadd0634245debb964d4a3badc15669d5190735ae` and `e161c1d18ebe68fe1bf028c4a04fcaa3bbb3314ab943f86debeec98fff5587f4`; warmup-stable-decay `accc2c100b6f0298f8ecd1b395c5a8d6a6f558879e229a321b1af84348c82e3e` and `70bc1822d965dba34e486720db128b472716fefb6c37972cc583789e63a21ebf`. Each run directory holds a `run.json` receipt with the digest of every logged checkpoint.

### Stock-shape student on the pilot corpus (#39)

A stock-shape student (the `stories260K` shape with `tok512`) trained from scratch on the same corpus for 6,000 updates with the cosine schedule and seed 1. Its checkpoint SHA-256 is `6a084d16f936c4c540d3a2fef9ddf69e147c8b460a1eab0208c739e1d0da6df9`. The trainer logged 1.46455 float development bits per byte over all 1,234 development documents. `eval-int` then scored the first 256 development documents (1,892,964 targets) through the host int8 reference, with `stories260K` on the same documents as the baseline. Intervals are a provisional paired 95% document bootstrap.

| Checkpoint | Float bits per byte | Integer bits per byte | Integer minus float | Top-1 agreement |
| --- | ---: | ---: | ---: | ---: |
| Pilot student | 1.6765 [1.6300, 1.7207] | 1.6868 [1.6404, 1.7310] | 0.0103 [0.0099, 0.0107] | 0.9383 |
| `stories260K` | 4.8818 [4.6831, 5.0823] | 4.9439 [4.7438, 5.1454] | 0.0621 [0.0604, 0.0639] | 0.8913 |

The baseline was trained on children's stories, so its score on this corpus shows the domain gap and is not a quality comparison. The gap runs the other way on the 300-story set: `eval --candidate-float` scores the student at 2.9523 float bits per byte against 0.8149 for `stories260K` on the 296 excerpts that fit, a difference of 2.1374 with a paired 95% excerpt bootstrap of [2.1014, 2.1745]. No 24-bit row overflow was observed for either checkpoint. Parity tier T2, passed: `console-bench --suite inference --emu` converted the student, built SlowROM and FastROM, and matched the four generated IDs, all 1,360 cache bytes, the final 512 logits and the running CRC against the integer reference on Snes9x and Mesen-S. That replay covers one BOS prompt and four tokens. It is not a quality result, and the checkpoint is a host experiment that is not committed or released.

The recipe, with the corpus manifest and checkpoint digests above as its fixed points:

```text
tokens4snes-train train --backend cuda --corpus corpora/pre-clean-pilot --run runs/stock-s1 \
  --init scratch --seed 1 --steps 6000 --lr 0.002 --batch 256 --seq 256 --eval-every 1000
tokens4snes-cli eval-int --corpus corpora/pre-clean-pilot --model runs/stock-s1/step0006000.bin \
  --model-sha256 <digest from log.tsv> --seq 256 --eval-docs 256 --threads 8
tokens4snes-cli console-bench --suite inference --emu --model runs/stock-s1/step0006000.bin \
  --model-sha256 <digest from log.tsv>
```

The converter refuses a checkpoint whose bytes differ from the recorded digest and writes no output. A unit test covers one flipped bit, one added byte and one removed byte (`damaged_checkpoint_is_rejected_and_writes_nothing`).

### Integer calibration on the pilot checkpoints (#121)

The [fraction counts](../math.md#candidate-int8-study-v1) chosen on the earlier chat students were repeated on the two pilot-corpus checkpoints, which those settings were not tuned on. `eval-int` scored the first 64 development documents (609,445 targets) at sequence length 256. Every row is a host diagnostic with no native parity. Intervals are a provisional paired 95% document bootstrap.

| Checkpoint | Setting | Residual clamps | Float bits per byte | Integer bits per byte | Integer minus float | Top-1 agreement |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1.1M | 11,11,11 | 1,942,249 | 1.1516 | 1.2465 | 0.0949 [0.0865, 0.1033] | 0.8504 |
| 1.1M | 11,11,11 with the residual guard | 0 | 1.1516 | 1.1749 | 0.0233 [0.0214, 0.0253] | 0.9234 |
| 1.1M | 8,8,9 | 0 | 1.1516 | 1.1599 | 0.0083 [0.0077, 0.0089] | 0.9504 |
| 3.5M | 11,11,11 | 30,342,807 | 0.9700 | 1.6297 | 0.6597 [0.6215, 0.6986] | 0.6682 |
| 3.5M | 11,11,11 with the residual guard | 0 | 0.9700 | 1.0247 | 0.0547 [0.0519, 0.0581] | 0.9004 |
| 3.5M | 9,9,9 | 869,898 | 0.9700 | 1.0921 | 0.1222 [0.1067, 0.1391] | 0.8492 |
| 3.5M | 8,8,8 | 285,443 | 0.9700 | 1.0295 | 0.0595 [0.0558, 0.0631] | 0.8947 |
| 3.5M | 6,6,9 | 0 | 0.9700 | 0.9845 | 0.0145 [0.0140, 0.0151] | 0.9396 |

The settings carried over: 8,8,9 and 6,6,9 leave no i16 clamp of any kind and cost 0.008 and 0.015 bits per byte. The default 11,11,11 saturates both shapes, and the residual guard removes the residual clamps but not the others. No row overflowed a signed 24-bit partial sum (largest bound 3,464,941 for the 3.5M shape). The checkpoints are `b6a3e62006af58cd5dd5f40eadd0634245debb964d4a3badc15669d5190735ae` (1.1M) and `55a10842f3ccf768f95905011db8f11e29357902aac722dd45ed82189d18ce5d` (3.5M).

### Loader equality on the pilot corpus (#126)

Three CPU runs of a tiny shape (`8,16,1,2,1`, context 64, seed 7, 400 updates, batch 16) on the pilot corpus used the memory-mapped loader, the in-memory loader, and the memory-mapped loader paused at update 150 and resumed. All three wrote the same checkpoint SHA-256 at updates 100, 200, 300 and 400 (the last is `6e01f39a557731b83d8d9732b9683126efc19bd663b71fc02c486fe561357544`). The pause falls between two evaluations, so the resume restarts partway through an interval. Resident memory on the 3.5B-token mix was not measured.

### Loss readback and optimizer layout (#125)

`bench --adamw` ran 200 updates at batch 256 and sequence 256 on the local CUDA device for each combination of optimizer layout and loss readback cadence. The figures are host training rates on one machine. They are not console speeds and carry no parity tier.

| Shape | Layout | Readback every | Milliseconds per update | Scored tokens per second |
| --- | --- | ---: | ---: | ---: |
| 128, 344, 6, 8, 2 | flat | 1 | 417.1 | 156,497 |
| 128, 344, 6, 8, 2 | flat | 16 | 416.1 | 156,885 |
| 128, 344, 6, 8, 2 | families | 1 | 418.3 | 156,044 |
| 128, 344, 6, 8, 2 | families | 16 | 417.5 | 156,354 |
| 256, 688, 5, 8, 1 | flat | 1 | 462.9 | 141,027 |
| 256, 688, 5, 8, 1 | flat | 16 | 461.9 | 141,325 |
| 256, 688, 5, 8, 1 | families | 1 | 464.5 | 140,552 |
| 256, 688, 5, 8, 1 | families | 16 | 463.6 | 140,813 |

The spread within each shape is under 0.4%, so neither the synchronous loss read nor the optimizer layout limits the update rate here. A real 1,000 update segment of the 1.1M shape logged 428.4 seconds with readback every update and 423.2 seconds with readback every 16.

Repeating both CUDA segments reproduced the same final checkpoint bytes within each pair. Every update gave 1.35079 float dev BPB twice (SHA-256 `1c94a97a5e17d7e9a20dbc80aaecd559fa069e47e3fd9797735593add78f472f`). Every 16 updates gave 1.35176 twice (`44bcbfd799b91738a6eb3a6fcf7fdd57b1ca86ec0ea4a4e56c58d90f09596480`). Both scored 61,489,068 training targets. The setting changes more than synchronization. The trainer computes the clip factor on the host in f64 for every-update readback and on the device in tensor precision for deferred readback. Isolate clipping from synchronization before assigning the difference to either. On the tiny CPU control both cadences wrote identical bytes after 200 updates. Peak memory and per-update timing distributions remain open.

For a controlled comparison, use `train --clip-mode device --readback-every 1` and repeat with `--readback-every 16`. The tensor clip factor in both cases is `1 / max(sqrt(sum(g^2)), 1)`. The host control `--clip-mode host` requires a read every update and computes the square root and reciprocal in f64. Explicit configurations record both fields and reject a change on resume. Omitting the mode keeps the historical selection and configuration format. The CPU fixture compares final bytes with the device factor held fixed across two cadences on both optimizer layouts.

### Quantization-aware training rate (#122)

At update 510 the sequential and threaded seed 1 runs wrote the same checkpoint (SHA-256 `807f7c6821e66ac71aed5f22c6d9d1229ea9b6597d0c13493d0bd3561a483e71`). The first interval logged 1,548 and 16,178 tokens per second respectively, against 142,016 for the matched float control. These are host training rates for the original graph with no native parity. They exclude the new integer development pass.

### Why the first QAT runs diverged (#122, #123)

All six runs started from the 1.1M pilot parent above, batch 256, sequence 256, peak learning rate 0.0005. **Every score in this table is float dev BPB** over all 1,234 development documents. The QAT training loss used integer logits. For seed 1 its interval mean fell from 1.20595 to 1.19084 nats per target even as the float master deteriorated.

| Seed | Float control at 1,530 | QAT at 510 | QAT at 1,020 | QAT at 1,530 | QAT training clamps, residual / norm / other |
| ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 1.08910 | 1.57033 | 1.63242 | 1.64760 | 387,771,116 / 0 / 339,978,344 |
| 2 | 1.08888 | 1.58560 | 1.63253 | 1.65030 | 386,950,935 / 0 / 338,962,813 |
| 3 | 1.08881 | 1.58829 | 1.64636 | 1.64976 | 386,627,078 / 0 / 338,577,418 |

The original trainer forced 11,11,11 on a parent already known to saturate there. Its RMSNorm shifts, sigmoid table and index, and activation mantissa also differed from the independent CLI. Matching the training tensor to its own integer logits missed that defect. The new [cross-check](../math.md#bit-exact-int8-ternary-and-2-bit-qat-formats-122-123) failed on the old graph even at 11,11,11.

For a matched diagnostic, `eval-int` repacked the final seed 1 float master (`5a00ce81d2f659ff73d679992681bf5d9eac7d7d24cb53d9cf1639a9cc7e88ff`) on the same first 64 documents as the parent calibration. Single rounding, 609,445 targets, 949,992 bytes, **host only**. This tests the saved master separately from the original last-forward export. The largest row bound was 1,913,255 and no signed 24-bit overflow occurred.

| Setting | Float BPB | Host integer BPB | Residual / norm / other clamps |
| --- | ---: | ---: | --- |
| 11,11,11 | 1.60890 | 1.17447 | 2,166,432 / 0 / 2,086,507 |
| 11,11,11 with residual guard | 1.60890 | 1.27522 | 0 / 0 / 1,793,438 |
| 8,8,9 | 1.60890 | 1.58797 | 157,037 / 0 / 130,772 |

At 11,11,11 the six layers had 0, 0, 87, 17,627, 165,934 and 1,982,784 residual clamps. At 8,8,9 all remaining residual clamps came from the final FFN. The old model depends on clipping. Changing the scale after training does not recover the parent's 1.1599 integer BPB. Start again from that parent, score the exported codes directly and retain matched float controls. No QAT advantage or cartridge result follows from these runs.

The first ternary arm switched at update 4,800 with multiplier 1. Float dev BPB went from 1.18294 at 4,000 to 2.67970 at 5,000. The chain stopped with that checkpoint saved. The other four arms and the two #129 sweeps did not run. Repeat the precision study only after checking the corrected graph and clamps. Compare all-float and all-ternary controls with head, FFN and gate precision restored separately at matched data order and token count.

### Short rerun with calibrated fractions (#122)

The corrected trainer (`c52f466`) ran 60 CUDA updates from the original 1.1M parent. Each arm used seed 1, peak learning rate 0.0005, batch 256 and sequence 256. Each scored 3,685,272 training targets. The first 64 development documents have 609,445 targets and 949,992 bytes. All scores below are host results. The CUDA fixture matched the trainer integer logits in all seven modes. The independent CLI comparison covers dynamic int8.

| Training | Float master BPB | Host integer BPB | Dev i16 clamps, residual / norm / other |
| --- | ---: | ---: | --- |
| Float, converted at 8,8,9 | 1.15516 | 1.1632855 | 0 / 0 / 0 |
| Int8 QAT at 8,8,9 | 1.15677 | 1.1632520 | 0 / 0 / 0 |
| Int8 QAT at 11,11,11 | 1.28638 | 1.1829481 | 2,665,909 / 0 / 1,735,089 |

Changing just the fractions on the corrected graph reproduced the divergence. The 11,11,11 arm recorded 16,439,934 residual and 10,025,310 other training clamps. Both QAT runs had zero sampled straight-through logit mismatches and zero observed signed 24-bit overflows on development. This isolates the range problem even with the table and rounding defects removed.

The calibrated arm had zero training clamps as well. The float control uses `eval-int` on the updated master. The QAT rows use the actual last-forward export immediately before the final optimizer update. The 8,8,9 export SHA-256 is `26967341d58355de666e1a2150252ddb2f9baf1f2b41463b6dc362fbec415d9e`. The float control checkpoint is `c5e30c1d93ba2ee046403bb1a786536009bc9063cf3132f97f86302ab065ed15`.

To match update boundaries, `eval-int` also converted the calibrated QAT master after update 60 (`720a0c1012414659014d0034ab4ea89618a568a3f79a8ef44dfcacf681caa86a`). It scored **1.1629914 host integer BPB** with zero clamps. The difference from the converted float control was just 0.0002941 BPB. Top-1 agreement with each arm's float master was 94.94% for QAT and 95.01% for the control. Mean KL from float to integer was 0.00930 and 0.00902 nats respectively. Neither this short comparison nor the last-forward scores establish a QAT advantage. Longer paired runs and family intervals remain open.

### Three calibrated pairs at 250 updates (#122)

All six runs started from the same 1.1M pilot parent (`b6a3e62006af58cd5dd5f40eadd0634245debb964d4a3badc15669d5190735ae`). Use the 60-update setup above with `--steps 250 --eval-every 250 --eval-docs 64`, varying only seed and training mode. The int8 arm adds `--qat-mode int8 --qat-from 0 --qat-fraction-bits 8,8,9`. Both arms in each pair saw the same training targets. Independent `eval-int` runs with single rounding and fractions 8,8,9 converted both updated masters and scored the same 609,445 development targets across 949,992 bytes. The final column instead scores the exact QAT codes used just **before** update 250.

| Seed | Train targets | Control float | QAT float | Control converted | QAT converted | QAT minus control, converted | QAT last forward |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 15,379,134 | 1.1493841 | 1.1509822 | 1.1572646 | 1.1573984 | +0.0001338 | 1.1575442 |
| 2 | 15,391,311 | 1.1498025 | 1.1511958 | 1.1584227 | 1.1577323 | -0.0006904 | 1.1577378 |
| 3 | 15,387,152 | 1.1503299 | 1.1520376 | 1.1581882 | 1.1585013 | +0.0003131 | 1.1581929 |

All scores are host BPB. Only seed 2 favoured QAT after conversion. The mean paired difference was -0.0000812 BPB. QAT reduced the cost of conversion in each pair but the float masters scored worse in every pair. No training clamps or sampled logit mismatches occurred in the calibrated QAT runs. All six conversions and all three last-forward exports recorded zero i16 clamps and zero observed signed 24-bit overflows. This clears the short saturation check. It gives no reason to adopt QAT over conversion. The longer schedule, paired family intervals and native verification remain open.

| Seed | Updated control SHA-256 | Updated QAT SHA-256 |
| ---: | --- | --- |
| 1 | `22d7f1050280ce4c1d7d9af577987891edd65ced038124c2dabcaf7000437e6c` | `5fa12308111f83874255eb56b9438d99a04f8a80e03de708aa80199c0b15d0cf` |
| 2 | `7f4bd6f91779292520e73ab09e0cc70a487e524595f0ecfd2fe8a782b2ee7888` | `8869080bc52779f8b9b1b2cc2efb133b86b6020f6f948308fcea1229847f693d` |
| 3 | `2bd04a570f177f88ce63156c64ef2136f3eef12f740eaf422cccd89b19338eb2` | `e9404819203cbce925502ac2f8e7da658545d141baa8c51dc931ef90745b7c2d` |

### Ternary controls for the next study (#123)

The transformer ties its output head to its input embedding. Changing family 0 would change both. The feed-forward network also contains the gate. The frozen probe restores disjoint projections at their point of use. It leaves all model files untouched.

Run `tokens4snes-train score --backend cpu --corpus <prepared-directory> --seq 256 --eval-docs 8 --models <checkpoint> --model-sha256 <digest> --ternary-ablation` from the repo root. The probe requires one digest-checked checkpoint up to 128 MiB. It reports ordinary float BPB followed by four scores on the same development windows. The [restored projections](../math.md#restoring-one-ternary-projection-family) use the original master weights with the existing quantized activations and output ranges. Clamp counts cover residual, normalization and other i16 boundaries in that order. These mixed paths are host diagnostics with no cartridge timing or parity.

| Arm | Full-precision weights | Ternary weights |
| --- | --- | --- |
| Float reference | All, with float forward | None |
| Ternary control | None of the projection or embedding matrices | Embedding, head, attention and all three FFN projections |
| Output only | Read the original master for the final vocabulary projection | Keep the input lookup and all other projections ternary |
| FFN value path | W3 and W2 in every layer | Keep W1, attention, input and output ternary |
| Gate only | W1 in every layer | Keep W2, W3, attention, input and output ternary |

#### Frozen development scores

The CPU probe at `f56dcac` read the first eight pilot development documents (257 windows, 64,529 targets, 99,461 bytes) at 8,8,9. Compare columns **within** each row. All values are host BPB. No arm recorded an i16 clamp or an observed integer dot outside signed 24-bit range.

| Frozen 1.1M checkpoint | Float | Ternary | Restore output | Restore W3 and W2 | Restore W1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Float pilot at 15,000 | 1.04299 | 5.1403921 | 6.2958124 | 4.3212564 | 4.7992833 |
| Before switch at 4,000 | 1.13921 | 4.0094254 | 4.3614335 | 3.5204706 | 3.7528365 |
| Legacy run at 5,000 | 2.73779 | 1.7679825 | 2.1619063 | 2.5871159 | 2.0910660 |

Restoring W3 and W2 helped most on both purely float checkpoints, followed by W1. Restoring the output alone made all three rows worse. In the old run the switch was at 4,800, so the last row has already adapted for 200 updates on the earlier graph. There every restoration hurt. This reversal makes the starting checkpoint important. Rescoring the old master at a safer range cannot undo its training history.

The pilot parent digest is above. The two checkpoints bracketing the switch have SHA-256 `761d2101931930ca6260b6e9acf55e8e968ba023373306889b6f4b1c673a6754` and `7dd5bc11cb05267887ee9bfd6fef9bec76192c5deb657e55a8a1ee864e22c993`. This small frozen probe does not compare retrained arms.

Next test a cold start and a shared warm start separately, matching seed, data order, token counts and ranges and tuning the second-stage rate on development data. A 2-bit gate plus head also changes the input lookup. Keep that arm separate. After the range and parity checks pass, compare one mixed integer candidate with a wider ternary control at matched measured cost, including packed reads, scale loads, bank changes and requantization.

### Distillation pilot (#135)

Two 1.1M students trained for 6,000 updates on the pilot corpus with online forward-KL distillation from the 3.5M pilot checkpoint (`--teacher-ckpt`, `--kd-alpha 0.5`, `--kd-temp 1`). Each is paired with the cosine control of the same seed, schedule and token count. Development scores are float over all 1,234 development documents. Integer scores use the host reference at fraction counts 8,8,9 on the first 64 development documents, with no i16 clamp in any of the four checkpoints and no native parity.

| Seed | Control float | Distilled float | Gain | Control integer | Distilled integer | Gain |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1.14261 | 1.12951 | 0.01310 | 1.21101 | 1.19656 | 0.01445 |
| 2 | 1.14883 | 1.13729 | 0.01154 | 1.21441 | 1.20165 | 0.01276 |

Distillation helps on both seeds, by about 0.012 to 0.014 bits per byte. That is below the 0.02 line that the plan in [pretraining-and-distillation.md](pretraining-and-distillation.md) uses to falsify a teacher, so this 3.5M teacher does not justify itself at this budget. The comparison matches tokens, not compute: the teacher forward pass lowered the logged rate from about 144,000 to 104,000 tokens per second (host training rates, no parity tier). The issue's 10M and 30M teachers are not trained. Distilled checkpoint SHA-256 digests: `4641576033fdd703e847a4a37002ce0e52718e2b7e48b3258955fb85cd56f4f7` and `91540503be9fcc2ba43a82d23888a912c6da9a62dfaf0ad6366cf4a5e8c4c01d`.

#### One-hour budget on saved runs

For a retrospective check, take the last saved checkpoint inside one hour of local training for each seed. The 12,000-update supervised cosine runs reached step 8,000 inside that budget. Step 9,000 was already past it on both seeds. The distilled runs completed at 6,000. Each pair used the same CUDA trainer binary, GPU, corpus, batch and seed. Times sum the logged training and development intervals. The difference from full segment elapsed time was less than one second on each run. These are host training times with no cartridge parity tier.

| Seed | Supervised seconds | Distilled seconds | Supervised float BPB | Distilled float BPB | Float gain |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 3,416.2 | 3,510.1 | 1.13556 | 1.12951 | 0.00605 |
| 2 | 3,466.1 | 3,540.8 | 1.13411 | 1.13729 | -0.00318 |

The host integer comparison uses the same first 64 development documents, 609,445 targets, 8,8,9 fractions and single rounding as the equal-token test. Neither supervised checkpoint clamped or overflowed a signed 24-bit accumulator. Positive gain favours distillation.

| Seed | Supervised integer BPB | Distilled integer BPB | Integer gain |
| ---: | ---: | ---: | ---: |
| 1 | 1.20398 | 1.19656 | 0.00742 |
| 2 | 1.19919 | 1.20165 | -0.00246 |

The direction changes between seeds in both comparisons. The supervised learning rate was still decaying at the cutoff while distillation completed its cosine schedule. This screen cannot isolate the teacher's effect. Match the cooldown endpoints in a prospective timed comparison before considering a larger teacher.

The step 8,000 supervised checkpoint digests are `46abd801e9631ab585126b8585f99eaf9feafb1965d341964334caa81bb75542` and `74ad0b96d6b71291e6e5e8ed141e31c31e05733d623a93c3fe6956d958b48cce`.
