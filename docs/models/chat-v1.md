# T4S Chat v1

Type a short message on a controller. The SNES tokenizes it, runs five transformer layers on the 5A22 and writes a reply one piece at a time. A plain 512 KiB LoROM holds the code, weights and vocabulary. No server, coprocessor or saved response is involved. This is a single-turn experiment. It often loses the question, invents an answer or runs out of room.

![The chat cartridge replies to Hey](../previews/chat-v1.png)

The screenshot shows a successful greeting from candidate A. On the same cartridge, asking how plants get their energy produced "Bot: It looks like your message more." See [both controller replays](#controller-replays) before judging answer quality.

## Build and play

The local build requires stable Rust, ca65, ld65 and two files outside Git. Supply a listed checkpoint as `models/chat-v1.bin` and [the 512-piece tokenizer](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K) as `models/tok512.bin` (SHA-256 `037cb335abb25d1fa9e8ecae30ed2a3a8ace9302862ebcdc05d51a6bbb10c312`). This shared vocabulary is the only learned artifact carried over from the story pipeline. Chat has no story weight file, story parent or fallback. Weights have no public download yet. A fresh clone can run the synthetic verification without them.

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target chat
```

Open `build/chat-v1.sfc`. Press Y, then Start to try HEY. L and R browse HEY, WHY and SUN. For your own message, move with the D-pad, use A for a letter, Select for space and B to erase. Start submits the draft. During inference B interrupts and restores it. After a reply Y opens the layer cache display. B closes that page or returns from the reply to the editor.

The cartridge has no conversation history or tool execution. Each request starts a new cache. It lowercases the draft except for the first byte, then encodes `User: `, the draft and LF together. The network writes the role marker too. Greedy decoding stops at BOS, EOS, the first LF (even inside a piece) or the position limit. A limit stop can cut a word short.

FastROM and 64 total positions are the defaults. Use `--slowrom` for the slower bus or `--count 18` through `--count 256` to change the budget. The prompt consumes part of it. The editor accepts at most 30 letters and spaces, or ten fewer than the budget if that is smaller. See [the WRAM bounds](../math.md).

## Training and selection

One RTX 4090 ran one CUDA training job at a time. Each student starts from random weights with tied embeddings, width 64, feed-forward width 172, five layers, eight query heads and four KV heads. The 260,032 parameters use the existing int8 cartridge format. Context 512 describes the checkpoint template. The training sequences and native cache each cap at 256.

The [corrected conversation export](assistant.md#prompt-weight-experiment) has 72,630 training documents and 12,679,467 training IDs. Repeated passes count input tokens again. The corpus manifest SHA-256 is `c471296885cb8cdf721e1630ddb3d8d2ea33fafb2bb1caec47641a7d436ba3cb`. Its five local NVIDIA dataset inputs list OpenMDW-1.1 and CC BY 4.0. There is no teacher and no pre-mix1 pretraining. Release review is still open.

With the CUDA trainer in `$trainer`, set `$corpus` to the corrected corpus, `$run` to a fresh directory per trial, `$seed` to 1 or 2 and `$weight` to 0.3 or 0.1.

```sh
"$trainer" train --backend cuda --corpus "$corpus" --tokenizer models/tok512.bin \
  --run "$run" --init scratch --shape 64,172,5,8,4 --context 512 --seed "$seed" \
  --steps 2270 --batch 256 --seq 256 --lr 0.002 --wd 0.01 --eval-every 454 \
  --eval-docs 639 --loss-on replies --prompt-weight "$weight"
```

The selection rule was fixed before training. Use only the final step. Minimize mean integer reply bits per byte (BPB) across both seeds for each prompt weight, then take the lower BPB seed in the winning pair. Require both emulator replays. The 639 development documents include 55,644 reply targets over 86,679 bytes. The lexical checks and sample replies do not select the model. These are development results, with no sealed score.

| Candidate | Prompt weight | Seed | Training IDs | Float reply BPB | Integer reply BPB | Lexical passes / 26 | Complete / 20 | Keyword hits / 20 | Capped / 20 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.3 | 1 | 100,872,081 | 1.64094 | 1.65664 | 1 | 11 | 1 | 9 |
| B | 0.3 | 2 | 100,863,548 | 1.61176 | 1.62425 | 3 | 10 | 1 | 10 |
| C | 0.1 | 1 | 100,872,081 | 1.63174 | 1.65062 | 1 | 11 | 1 | 9 |

The [older 260K fine-tunes](assistant.md#prompt-weight-experiment) reached 1.77988 at best on this integer metric. The recipes and training budgets differ. Better average next-token prediction alone says little about following instructions. The 26-case screen uses 256 positions and up to 120 generated IDs. The separate [controller panel](../../test/assist/chat-pad.tsv) uses 64 positions for the entire turn. It has five questions each on facts, words, arithmetic and social exchanges. A complete response starts with `Bot: `, has printable nonblank content and reaches LF or EOS. A hit also needs one listed whole word in the body. A wrong answer can still contain that word.

## Controller replays

| Candidate | Checkpoint SHA-256 | FastROM SHA-256 at 64 positions |
| --- | --- | --- |
| A | `08b258323fdadbf72b13541a520121ff2fd6c785b5b42d1d60c6237bec6a2b5d` | `96538ddf58cc5c2e81cc9ab339a7322a7fa8ebc9aeff5a5a1965e46571ae365b` |
| B | `1d304ace27c31a5d134dbde1baefa26cbb502c7b9197072fe0444a0c3ede41ae` | `46a4e6f02d2cd4d80532d863383fbc239e5c68d48ca6602c7fce9cf5779c787f` |
| C | `c0466529e8d37fe09770116aa816cc68726df8537861782a82497ccfdb998d38` | `f58bee1715b5273000f0c7f8cd75222b536774d43707d2ae9e12ca29ad6441d6` |

For a specific replay set `$model` to its local `step0002270.bin` and `$sha` to the matching checkpoint digest. The three chat commands accept only listed digests and verify the bytes. Set `$core` to the Snes9x libretro library and repeat with Mesen-S. Use a fresh path for each optional capture.

```sh
"$cli" eval-int --model "$model" --model-sha256 "$sha" --rounding legacy \
  --fraction-bits 11,11,11 --corpus "$corpus" --seq 256 --offset-docs 0 \
  --eval-docs 639 --threads 6 --loss-on replies
"$cli" probe-int --model "$model" --model-sha256 "$sha" --rounding legacy \
  --fraction-bits 11,11,11 --positions 256 --tokens 120 --show
"$cli" chat-check --model "$model" --model-sha256 "$sha" --core "$core" --request HEY
"$cli" chat-check --model "$model" --model-sha256 "$sha" --core "$core" \
  --request "HOW DO PLANTS GET THEIR ENERGY"
"$cli" chat-eval --model "$model" --model-sha256 "$sha" --show --core "$core"
```

Without `--core`, `chat-eval` scores the host integer reference only. With a core, each prompt is entered by controller from reset. The verifier checks the draft, framed IDs, every generated ID, five layer checksums per position, all used KV bytes, final 512 logits, stop reason and displayed transcript. It aborts on any mismatch. CI uses synthetic weights and exercises a mid-piece LF, overlong draft, interruption, restoration and resubmission. Trained checkpoint replays run locally.

T1/T2 parity passed on Snes9x and Mesen-S for these FastROM turns. Counts are emulated frames from reset including input, prompt processing and display. There is no physical console measurement. The second request uses all 30 input slots.

| Candidate | Request | Positions | Stop | CRC | Snes9x frames | Mesen-S frames |
| --- | --- | ---: | --- | --- | ---: | ---: |
| A | HEY | 29 | EOS | 768E | 21,033 | 21,033 |
| A | Plants | 46 | LF | F0AB | 39,013 | 39,013 |
| B | HEY | 58 | EOS | 886A | 53,442 | 53,442 |
| B | Plants | 64 | Limit | 7FC2 | 60,834 | 60,837 |
| C | HEY | 46 | EOS | 8E1C | 38,181 | 38,182 |
| C | Plants | 64 | Limit | 2C10 | 60,075 | 60,078 |

### Where the wait goes

The [README capture](../screens/chat-v1.png) uses A, Snes9x and `--request HEY`. With T1/T2 parity on both cores, its nine prompt IDs produced 21 decisions including EOS. The harness samples the completed position counter at $7e1f46 after each emulated field. The 65816 increments it after storing the ID and CRC, before drawing the piece. The last prompt position produces the first decision. Subtracting successive decision fields measures the next decode step, including the display work between them.

| A, HEY, FastROM, T1/T2 matched on both cores | Emulated fields | Approximate time at 60 Hz |
| --- | ---: | ---: |
| Reset through first decision, including controller entry | 4,830 | 80.5 s |
| Next 19 visible IDs, excluding EOS | 20,058 minus 4,830 | 13.36 s per ID on average |
| Shortest and longest of those gaps | 670 to 938 | 11.17 to 15.63 s |
| Whole turn through the final screen | 21,033 | 5 min 51 s |

One intermediate decision differed by a field across the cores. Their first and last visible decision fields agreed. The average is specific to this prompt and length. Candidate B had lower development loss and a worse greeting, ending with "Anything I'm an AI, so I can't help you with?"

### Does a longer turn help?

With `chat-eval --count 128` on the host integer reference, A completed 20 of 20 replies, up from 11 at 64 positions. Its only keyword hit at either budget was the greeting. For example, WHAT PLANET DO WE LIVE ON ran to the limit at 64. The 128-position cartridge reached LF at position 66, after adding punctuation to an unrelated question about temperature.

That extended turn matched T1/T2 on Snes9x and Mesen-S with CRC `2B85`. The FastROM image SHA-256 was `c4bb977726f53cd4a50583fb296800c5c970199b3bfb79df22b89d5248bf535d`. Reproduce it with candidate A and `chat-check --count 128 --request "WHAT PLANET DO WE LIVE ON"` plus the checkpoint and core arguments above. Longer output alone did not solve the task.
