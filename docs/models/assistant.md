# Console assistant: a general, agentic language model

> **Status.** Work in progress from December 2026. The first stock-shape students are trained and verified on both emulators. Larger shapes are trained on the host only. **Speed figures:** a stock-shape student runs on the stock kernels, so its speed is the stock speed with the stock parity tier. Every figure for a larger shape is a cost-model estimate with no parity tier.

## What this model is

A general assistant for the console, not a game character. A player or a program types a request; the model answers in plain text or asks a tool to do the work. It is trained on general chat and tool-use data. Nothing is filtered by topic or age; data is filtered only by form (plain ASCII, no code blocks, tables or links) and length (one exchange fits the cartridge's 256-position cache).

It is the first custom language model target, ahead of any game-specific model. Game models can start from it later.

## What it can be on a SNES

A 65816 at 3.58 MHz does roughly 100,000 multiply-accumulates a second, so the model's size is a choice of speed, not a hard limit. Slow is a valid use: an assistant that answers in a minute is fine for background or overnight work.

| Use | Parameters | Time per token | Status |
| --- | --- | --- | --- |
| Interactive, stock shape | 260K | 7.21 s at position 1, 27.73 s at position 255 | T1/T2 parity, FastROM bus model, measured on the stock kernels |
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
- `Call: name(key=value, ...)` is a tool request. The runtime stops the model at the end of a `Call:` line, runs the tool and appends a `Result:` line with its output, then lets the model continue.
- `System:` is an optional short instruction (160 characters at most).

Reasoning traces in the source data are dropped: there is no room for them in 256 positions.

## Data

`tokens4snes-train assist-export` converts OpenAI-style `messages` JSONL into this format. It keeps the longest opening of each conversation that fits the token budget and ends on an answer, folds common typography to ASCII, strips Markdown, and refuses code, tables, links and other scripts. The report lists every reason a conversation was refused.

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

Weights, corpora and downloads stay outside the repository. Name a model by the SHA-256 of its checkpoint.

## Tests

1. **Dev bits per byte** on the corpus dev split, with `score`.
2. **Behaviour probes.** `tokens4snes-train probe --models a.bin b.bin [--show]` decodes greedily on the held-out prompts in `test/assist/probes.tsv` and stops where the runtime would. A reply has good form when it opens with `Bot:` or `Call:` and stops at EOS or after a call. It passes when it also contains an expected answer. Kinds: `chat` (answer directly), `tool` (should call a tool), `answer` (should answer from a given result). Never train on the probe file.
3. **Console parity.** `tokens4snes-cli console-bench --suite inference --emu --model <ckpt> --model-sha256 <sha>` on Snes9x and Mesen-S, SlowROM and FastROM.

## Results

As of December 12, 2026. Bits per byte is the float dev score from `score`; lower is better. Integer scores for shapes other than the stock one wait on a shape-generic integer reference.

**Stock shape (260K), first chat corpus** (93,284 conversations, 15.9M training tokens, 6,000 steps at batch 64):

| Run | Start | Learning rate | Dev bits per byte |
| --- | --- | --- | ---: |
| parent | `stories260K` | 0.0005 | 1.42250 |
| scratch | random | 0.001 | 1.42140 |

The two runs end level, so at this size the model is limited by capacity, and the `stories260K` start gives no lasting advantage.

**Behaviour probes** (26 held-out prompts; form means a well-formed reply or call, pass means it also contains an expected answer):

| Model | Form | Pass |
| --- | ---: | ---: |
| `stories260K` | 0 | 0 |
| parent run | 5 | 0 |
| scratch run | 11 | 1 |

A 260K model learns the turn format on some prompts and almost never the content. That is the baseline larger models have to beat.

**Console parity.** A checkpoint of the parent run (step 500) matched the Rust integer reference on Snes9x and Mesen-S in both mappings: generated token IDs, all 1,360 KV-cache bytes, the final logits and every layer checksum (T1/T2 parity; 2,467 SlowROM frames and 2,058 FastROM frames for the receipt prompt).

**Larger shapes, host only.** Pretraining on about 3.5B tokens of general text (Wikipedia, STEM and question-answer text, chat), 256-token windows, batch 256. These dev scores are on the general mix, so they do not compare with the chat scores above.

| Shape (dim, hidden, layers, heads, KV heads) | Parameters | Tokens seen | Dev bits per byte |
| --- | ---: | ---: | ---: |
| 128, 344, 6, 8, 2 | about 1.1M | 0.91B | 1.68162 |
| 256, 688, 5, 8, 1 | about 3.5M | 0.91B of a 1.4B run | 1.48607 |

Fine-tuning these on chat, and the same probes and held-out benchmark for every size, come next.
