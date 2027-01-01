# Prior art

Checked Dec 8, 2026 (PT) through GitHub, web search and each project's own pages. Star counts and dates change and are recorded for context only. "Reported" means the project's own statement; nothing here was reproduced.

## Language models and neural nets on the SNES

| Project | What it is | What it says about hardware |
| --- | --- | --- |
| [Scottcjn/elya-snes](https://github.com/Scottcjn/elya-snes) (Apache-2.0, 4 stars, created Aug 10 2026, pushed Oct 23 2026) | A transformer on a stock SNES, no enhancement chip, inside a platformer. Custom-trained with quantization-aware training: 102,400 ternary weights (54,830 non-zero), 4-bit activations, 64-symbol vocabulary, 3 layers, 2 heads, 20 positions of context. 256 KiB LoROM with battery SRAM. | Reports 6.88 tokens/s on SlowROM and 7.85 on FastROM in its README (its [project page](https://elyanlabs.ai/snes-llm.html) says 7.03 and 8.02), token-exact against a host reference over 1,280 tokens under the `ares` emulator. Says plainly: "No real hardware." |
| [vabruzzo/snes-gpt](https://github.com/vabruzzo/snes-gpt) (85 stars, Feb 2026, no license detected by GitHub) | A one-layer, 16-dimensional, 4-head name generator in 65816 assembly, 4,064 parameters, Q8.8 fixed point, 8 KB of weights. | Tested in Snes9x. Its README calls the multiplier at `$4202/$4203` the "PPU hardware multiplier", but those are the 5A22's registers; the PPU multiplier is `$211B/$211C` ([SNESdev](https://snes.nesdev.org/wiki/Multiplication)). |

We found no SNES handwritten-digit or other image-classification network on a 65816 in this search. The search was not exhaustive.

## Neighbours

`Tokens4NES`'s own [prior-art table](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/prior-art.md) covers the NES, Game Boy Color, Commodore 64 and Apple II (elya-nes, Seance, bigram-nes, llama2.c64, BitNet6502 and others). This repo does not repeat it. NES neural-net demos that run an MNIST-style classifier on a 6502 are [ErikPelli/nes-ai](https://github.com/ErikPelli/nes-ai) and [sadovsky/mNESt](https://github.com/sadovsky/mNESt) (the latter reports 98.62% on the MNIST test set, in emulation).

## What is new here

1. **The same unmodified checkpoint and rule as the NES version.** elya-snes trains a model for the console. This project asks the opposite question and gets directly comparable numbers with `Tokens4NES`.
2. **Parity first.** A host integer reference with published fidelity gates, then bit-exact tokens, before any speed claim.
3. **Two emulator lineages and a console-side timer** from the start, and an explicit "not run on hardware" label until it has.

### Where the agent runner comes from

The direct predecessor is [Tokens4NES](https://github.com/pueo-labs/Tokens4NES).
Its [Rust runner](https://github.com/pueo-labs/Tokens4NES/blob/main/tools/tokens4nes-cli/src/agent.rs)
already caches a prefix, scores a bounded set of tool phrases and executes
deterministic tools under an 84-token budget. Tokens4SNES carries that design
and the published stories260K checkpoint forward. The SNES host checks a
256-token budget, a first-token shortcut against full-phrase scoring and
repeatable station choices. The [65816 tool loop](../src/bench_agent.s)
has its own scripted tests. Separately the [first-position ROM](../src/first_position.inc)
runs the five-layer checkpoint to its first greedy token. Its specialized
five-row classifier also ranks the legal actions on the 65816. The stock
Station Action Desk now takes a controller-typed draft, scores five legal
actions on the 65816 and shows the proposal. Pressing A accepts a bounded
change in WRAM. On a nonfinal action, X can feed its authored observation
back into a second turn using the resident prompt cache. Both the proposed
action and the retained cache bytes are compared with a cold Rust replay.
The game defines the actions and the player decides which proposals take
effect. [Action Desk controller replay](verification.md#station-action-desk).

## Findings worth testing (from elya-snes, [reported])

- **int8 does not beat ternary on the SNES even with a free multiplier**, because the cost is moving operands. This project's baseline is int8 anyway (D1, D4), so Wave 1 should measure operand movement, not just the multiply.
- **Weights as instruction operands.** elya-snes encodes ternary weights into the operand bytes of `adc` and `sbc` instructions and reports about 33 clocks per MAC on SlowROM, 3.3x cheaper than its own data-driven ternary gather (109.2 clocks). For int8 the equivalent would be `LDA #w` then `STA $211C`: about 5 bytes per weight, so roughly 1.3 MB of code for 259,328 weights ([estimate]), which fits LoROM. It conflicts with "hand-written assembly plus data tables" (PRINCIPLES), because the code would be generated. It is an M1 experiment, not a plan, and would need a principles decision first.
- **Measuring time on the console** by latching the PPU H/V counters (`$2137`, then `$213C/$213D`) and measuring the frame length instead of assuming it (D7).
- **Narrow index registers and a wide accumulator** on the 65816 (8-bit index, 16-bit accumulate) because a 16-bit index costs an extra cycle on `abs,Y` ([reported]; consistent with the datasheet's addressing-mode note "add 1 cycle for indexing across page boundaries, or write, or X=0").
- **The Mode 7 multiplier works with the screen on**, reported as costing nothing against forced blank. SNESdev only says it cannot be used while Mode 7 is rendering; D3 keeps the stricter latch rules.

## Experiments for the first packed token

The NES sibling compares layer activations as well as token IDs. For the SNES port, retain the first differing layer, position and element in the receipt. A matching greedy token alone can hide a changed logit. Use the published checkpoint and the local Rust reference for that comparison. [Tokens4NES verification](https://github.com/pueo-labs/Tokens4NES)

The elya-snes authors identify operand traffic as a significant cost on their ternary model. Test that hypothesis on our int8 rows by holding the operands, row results and interrupt policy fixed while moving code and data between the slow and fast mappings. Record fetch addresses, useful bytes and complete row time. Our different checkpoint, precision and vocabulary require a separate throughput measurement. [elya-snes experiments](https://github.com/Scottcjn/elya-snes)

## BX Foundry's Super FX 2 chat cartridge

BX Foundry reports running a roughly 2.2 million parameter model on the cartridge's Super FX 2. Its public demo lets a visitor try the chat interface in an emulator. This is a useful comparison for how long a player waits to see the first fragment and how the program accepts text. The compute target, training corpus and token unit differ from the stock 5A22 project, so a direct throughput comparison would mix three variables. Tokens4SNES replays actual pad transitions and checks the displayed text against the same pinned model in Rust. Those checks can be repeated on either stock mapping. [BX Foundry project description and demo](https://www.bxfoundry.com/chatgpt_snes/)

A third-party teardown of the version 0.7 ROM (dated 2 November 2026) reports these details [reported, not checked here]: 7 layers at width 128, 4 query heads sharing one key head and one value head, a ReLU feed-forward path of 448 whose zero activations are skipped, int8 matrices, and 8,157 whole words plus special tokens. The output head picks one of 128 clusters and then one of 64 words in it, and the training dialogues were written by a larger open model. A second build adds a fact book on an MSU-1 data file, which is outside this project's period-hardware rule. Two ideas transfer to a stock 5A22 without the coprocessor: a whole-word output vocabulary with a two-level head, which #136 already lists as an arm, and counting exact zeros before building a skip path. [Anton Retro teardown](https://www.antonretro.com/news/chatgpt-for-snes-how-it-works/)
