# T4S Chat v1

Type a short message on a controller. The SNES tokenizes it, runs five transformer layers on the 5A22 and writes a reply one piece at a time. A plain 512 KiB LoROM holds the code, weights and vocabulary. No server, coprocessor or saved response is involved. This is a single-turn experiment. It often loses the question, invents an answer or runs out of room.

![The controller keyboard and Rune](../previews/rune-keys.png)
![The recorded HELLO reply above a moonlit fjord](../previews/rune-chat.png)

The new screen replays a greeting recorded from candidate D. It shows how the reply fits on screen. The weights are needed to generate a fresh answer. On the same cartridge, asking how plants get their energy produced "Bot: Alice's brother has 3 sisters." See the [controller replays](#controller-replays) before judging answer quality.

Rune changes pose as the console reads each piece of your prompt. Short replies get extra space between lines. Longer replies use the whole window, up to 16 lines before scrolling. Press B to return to your draft.

For a conversation with [Rune or Mara](chat-cast.md), try the optional `--cast` build. The characters can calculate with your last result, consult a card or continue a short tale. The general writer remains available on the same cartridge.

## Build and play

The local build requires stable Rust, ca65, ld65 and two files outside Git. Supply [checkpoint D](#controller-replays) as `models/chat-v1.bin` and [the 512-piece tokenizer](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K) as `models/tok512.bin` (SHA-256 `037cb335abb25d1fa9e8ecae30ed2a3a8ace9302862ebcdc05d51a6bbb10c312`). This shared vocabulary is the only learned artifact carried over from the story pipeline. Chat has no story weight file, story parent or fallback. Weights have no public download yet. A fresh clone can run the synthetic verification without them.

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target chat
```

Open `build/chat-v1.sfc`. Press Y, then Start to try HEY. L and R browse HEY, WHY and SUN. For your own message, move with the D-pad, use A for a letter, Select for space and B to erase. Start submits the draft. During inference B interrupts and restores it. After a reply Y opens the layer cache display. B closes that page or returns from the reply to the editor.

The default cartridge has no conversation history or tool execution. Each request starts a new cache. It lowercases the draft except for the first byte, then encodes `User: `, the draft and LF together. The network writes the role marker too. Greedy decoding stops at BOS, EOS, the first LF (even inside a piece) or the position limit. A limit stop can cut a word short.

The transcript keeps the case of the text. A reply draws the letters the model wrote, and the request line shows the sentence case the model reads. The keyboard, headings and tool results stay in capitals. Lowercase letters are five by seven pixels with a five-row x-height, at tiles 97 to 122. Only g, j, p, q and y use the eighth row, so the eight-pixel line pitch is unchanged. Token IDs, the tokenizer and every parity receipt are unaffected, because only the tile drawn for each character changed. The 208 glyph bytes came out of the generated-piece reservation in bank zero, which is now 4,864 bytes. The pinned vocabulary uses 2,615 of them.

FastROM and 64 total positions are the defaults. Use `--slowrom` for the slower bus or `--count 18` through `--count 256` to change the budget. The prompt consumes part of it. The editor accepts at most 30 letters and spaces, or ten fewer than the budget if that is smaller. See [the WRAM bounds](../math.md).

## Quick mode

Build `"$cli" build --target chat --quick` with the same two local files. Open `build/chat-quick.sfc`. This version needs 40 to 256 positions. The 512 KiB cartridge gives you two ways to answer the same draft.

| From reset | What happens |
| --- | --- |
| Y, Start | The transformer answers HEY. Start runs the network on any draft. |
| R, Y, X | The calculator evaluates SIX TIMES NINE and prints 54. |
| L, Y, X | The search finds MARS and displays reference card 03. |

![The controller draft SEVEN DIVIDED BY TWO and the native result 3 R 1](../previews/chat-quick.png)

Use both shoulders together to clear the line. An edit clears the result. X reads the letters directly, leaves the draft intact and never invokes the network. It accepts number words ZERO through NINETY NINE with PLUS, MINUS, TIMES or DIVIDED BY. Try DOUBLE FOUR or HALF OF SEVEN. R means remainder. A zero divisor produces a notice. For other requests, X intersects keywords in a [64-card deck](../../test/assist/quick-cards.tsv). It shows a card only if exactly one matches and every non-filler word is known. A unique keyword match can still miss your intent.

### What the controller tests measure

Set `$core` to each libretro library in turn. Use a fresh file path for a capture.

```sh
"$cli" quick-check --core "$core"
"$cli" quick-check --core "$core" --card-probes test/assist/quick-questions.tsv
"$cli" quick-check --core "$core" --request "SEVEN DIVIDED BY TWO" --capture division.png
"$cli" chat-check --quick --core "$core" --request HEY
"$cli" chat-check --quick --prefix-miss --core "$core" --request HEY
```

X and Start have separate scores. The X regression set uses [40 arithmetic examples](../../test/assist/quick-math.tsv), [82 search examples](../../test/assist/quick-search.tsv) and the [20 controller prompts](../../test/assist/chat-pad.tsv). The Rust tests separately check all 40,000 ordered pairs and operators, including requests too long for the controller.

**T0 matched on Snes9x and Mesen-S for all 142 X replays per core.** The draft, result, operand receipt, candidate bits and displayed answer agreed with the Rust reference. The harness checked that B cleared stale results. Every response was visible two emulated fields after pressing X, about 33 ms at 60 Hz excluding typing. The arithmetic set returned 24 numeric answers, two zero-divisor notices and 14 refusals. Search returned 64 expected cards and 18 refusals. On the 20 controller prompts, X answered the five arithmetic questions correctly and declined 15. The model alone hit one keyword on that same panel. These are public regression cases, with no blind estimate of general accuracy.

The separate [card adaptation study](chat-grounding.md) compares six fine-tunes with X on more natural questions. X found 6 of 32 supported answers and declined all 32 unsupported requests on both emulators. The two strongest fine-tunes reproduced 10 of 32 supported answers each in host scoring, but both frequently responded with the wrong fact. They remain experiments.

Start saves work by [restoring six shared positions](../math.md#reuse-the-fixed-chat-prefix) after the live tokenizer checks the IDs. The paired control flips one bit of the last stored ID and repairs the ROM checksum in memory. The model, inputs, editor and bus speed stay fixed. The cold reference checks the entire used cache, all generated IDs, final logits, live layer checksums and transcript pixels. No answer is cached.

**T1/T2 matched on Snes9x and Mesen-S.** These are FastROM candidate D results on the new display with 64 positions. Counts are emulated fields from reset, including controller entry. Where counts differ the table gives Snes9x first, then Mesen-S. Plants is HOW DO PLANTS GET THEIR ENERGY.

| Request | CRC on both paths | First decision on miss | First decision on hit | Full turn on hit |
| --- | --- | ---: | ---: | ---: |
| HEY | 8FB9 | 4,825 | 1,841 | 35,937 / 35,939 |
| HELLO | 6BDF | 5,672 / 5,673 | 2,688 | 19,172 |
| Plants | 24B2 | 16,212 | 13,227 | 37,589 |

At 60 Hz the HEY first decision falls from 80.4 to 30.7 seconds. The next 36 visible IDs average 15.24 seconds each, excluding EOS. Three decisions spell `Bot:`. Both cores reach the first letters of the answer (` He`) at field 3,892 for HEY and 4,791 for HELLO, about 65 and 80 seconds respectively. These are decision fields just before drawing each piece. The same wrong answer to Plants arrives sooner. No physical hardware timing is available.

| Candidate D capture before single rounding | FastROM SHA-256 at 64 positions |
| --- | --- |
| Quick | `2c36bdc0467cbaafeebdaf8670ae311456486c4dd607bf295028e48d0d44e3ad` |
| Quick with deliberate miss | `c361b3b57e20a768cfb3f95a11eca4d3bdf32592f4a4c1a8b5e125d52a51fe71` |
| Default with the new display | `d7e756a5e9063840dfdc982a276e31229e0a6dadba89c061f7d245182485a41d` |

For the rebuilt Quick and default display cartridges see the [current local replays](../verification.md#local-checkpoint-receipt-provenance). The deliberate prefix miss on the updated build uses `ebee4f2c14ed691e3093caad5c0a19f0d240a29897886e2160561f8c9c03bfe0`.

## Training and selection

One RTX 4090 ran one CUDA training job at a time. Each student starts from random weights with tied embeddings, width 64, feed-forward width 172, five layers, eight query heads and four KV heads. The 260,032 parameters use the existing int8 cartridge format. Context 512 describes the checkpoint template. The training sequences and native cache each cap at 256.

The [corrected conversation export](assistant.md#prompt-weight-experiment) has 72,630 training documents and 12,679,467 training IDs. Repeated passes count input tokens again. The corpus manifest SHA-256 is `c471296885cb8cdf721e1630ddb3d8d2ea33fafb2bb1caec47641a7d436ba3cb`. Its five local NVIDIA dataset inputs list OpenMDW-1.1 and CC BY 4.0. These runs used no local teacher inference, distillation or pre-mix1 pretraining. Release review is still open.

With the CUDA trainer in `$trainer`, set `$corpus` to the corrected corpus, `$run` to a fresh directory per trial, `$seed` to 1 or 2 and `$weight` to 0.3 or 0.1.

```sh
"$trainer" train --backend cuda --corpus "$corpus" --tokenizer models/tok512.bin \
  --run "$run" --init scratch --shape 64,172,5,8,4 --context 512 --seed "$seed" \
  --steps 2270 --batch 256 --seq 256 --lr 0.002 --wd 0.01 --eval-every 454 \
  --eval-docs 639 --loss-on replies --prompt-weight "$weight"
```

The selection rule was fixed before training. Use only the final step. Minimize mean integer reply bits per byte (BPB) across both seeds for each prompt weight, then take the lower BPB seed in the winning pair. Require both emulator replays. The 639 development documents include 55,644 reply targets over 86,679 bytes. The lexical checks and sample replies do not select the model. These are development results, with no sealed score.

| Candidate | Prompt weight | Seed | Training IDs | Host float reply BPB | Integer reply BPB | Lexical passes / 26 | Complete / 20 | Keyword hits / 20 | Capped / 20 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.3 | 1 | 100,872,081 | 1.64094 | 1.65664 | 1 | 11 | 1 | 9 |
| B | 0.3 | 2 | 100,863,548 | 1.61177 | 1.62425 | 3 | 10 | 1 | 10 |
| C | 0.1 | 1 | 100,872,081 | 1.63174 | 1.65062 | 1 | 11 | 1 | 9 |
| D | 0.1 | 2 | 100,863,548 | 1.60821 | 1.62179 | 2 | 8 | 1 | 12 |

Using unrounded scores, the 0.1 pair averaged 1.63620 BPB and the 0.3 pair averaged 1.64044. D had the lower BPB in the 0.1 pair. This is a small difference across two seeds. D also ran out of positions most often. Each model hit only HELLO on the short panel. On the larger screen D passed two chat prompts and missed every answer and tool prompt. These results support a playable prototype. They do not establish general question answering or a reliable advantage over the other trials.

The [older 260K fine-tunes](assistant.md#prompt-weight-experiment) reached 1.77988 at best on this integer metric. The recipes and training budgets differ. Better average next-token prediction alone says little about following instructions. The 26-case screen uses 256 positions and up to 120 generated IDs. The separate [controller panel](../../test/assist/chat-pad.tsv) uses 64 positions for the entire turn. It has five questions each on facts, words, arithmetic and social exchanges. A complete response starts with `Bot: `, has printable nonblank content and reaches LF or EOS. A hit also needs one listed whole word in the body. A wrong answer can still contain that word.

## Controller replays

The original model measurements and ROM hashes below refer to the v0.10.0 display. Changing the artwork changes the ROM hash. To check the current screen without weights, run `"$cli" ci chat-display --core "$core" --out-dir build/chat-display`. This diagnostic types HELLO, plays the recorded reply through the cartridge renderer and then forces a long transcript to scroll. Only the diagnostic contains that text.

| Candidate | Checkpoint SHA-256 | FastROM SHA-256 at 64 positions |
| --- | --- | --- |
| A | `08b258323fdadbf72b13541a520121ff2fd6c785b5b42d1d60c6237bec6a2b5d` | `96538ddf58cc5c2e81cc9ab339a7322a7fa8ebc9aeff5a5a1965e46571ae365b` |
| B | `1d304ace27c31a5d134dbde1baefa26cbb502c7b9197072fe0444a0c3ede41ae` | `46a4e6f02d2cd4d80532d863383fbc239e5c68d48ca6602c7fce9cf5779c787f` |
| C | `c0466529e8d37fe09770116aa816cc68726df8537861782a82497ccfdb998d38` | `f58bee1715b5273000f0c7f8cd75222b536774d43707d2ae9e12ca29ad6441d6` |
| D (default) | `aabd6ed55f61c8e86df15efd77bda24f337663f58f2dac65cfe3cde1b5ee7d66` | `fcaabc0390a3409349d02638d243d5ebd166b6fd83eb1965256afdd46fdfa6cc` |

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
| D | HEY | 46 | EOS | 8FB9 | 38,896 | 38,896 |
| D | Plants | 47 | LF | 24B2 | 40,557 | 40,558 |
| D | HELLO | 30 | EOS | 6BDF | 22,140 | 22,140 |

The [original capture](../screens/chat-v1.png) is the HELLO turn on D. To test a fresh turn on the current display with the default files installed, run `"$cli" chat-check --core "$core" --request HELLO --capture build/hello.png` with Snes9x. The separate HEY replay uses the starter shortcut.

### Where the wait goes

**Default cartridge, T1/T2 matched on both cores.** The HEY shortcut took 4,825 fields to the first decision (about 80 seconds at 60 Hz). The next 36 visible IDs took 32,885 fields, averaging 15.22 seconds per ID. The whole turn took about 10 minutes 48 seconds from reset. Typing HELLO produced a shorter reply. The first decision took 5,672 fields including typing. The following 19 visible IDs took 15,501 fields, averaging 13.60 seconds per ID. The whole HELLO turn took 6 minutes 9 seconds. These are emulator results for two specific turns.

The default checkpoint also matched T1/T2 on both cores with `--slowrom`. The HEY turn kept the same decision IDs and CRC `8FB9`. Both cores took 46,923 fields from reset, with the first decision at 5,783 fields. That ROM has SHA-256 `b4d14a00ba30e503b65c7545d4e3383766a9940b95c795154df3b60776c7d502`.

For the shortest HEY replay, A generated "Bot: Hey there! How can I help you today?" With T1/T2 parity on both cores, its nine prompt IDs produced 21 decisions including EOS. The harness samples the completed position counter at $7e1f46 after each emulated field. The 65816 increments it after storing the ID and CRC, before drawing the piece. The last prompt position produces the first decision. Subtracting successive decision fields measures the next decode step, including the display work between them.

| A, HEY, FastROM, T1/T2 matched on both cores | Emulated fields | Approximate time at 60 Hz |
| --- | ---: | ---: |
| Reset through first decision, including controller entry | 4,830 | 80.5 s |
| Next 19 visible IDs, excluding EOS | 20,058 minus 4,830 | 13.36 s per ID on average |
| Shortest and longest of those gaps | 670 to 938 | 11.17 to 15.63 s |
| Whole turn through the final screen | 21,033 | 5 min 51 s |

One intermediate decision differed by a field across the cores. Their first and last visible decision fields agreed. The average is specific to this prompt and length. Candidate B had lower development loss and a worse greeting, ending with "Anything I'm an AI, so I can't help you with?"

For a bus comparison, B's HEY turn matched T1/T2 on both cores in both modes, with identical decisions and CRC `886A`. FastROM took 53,442 fields on each core. Adding `--slowrom` produced ROM `ed3376a09fd8cf399a2efc508c0f7d8945ec0ee1683077d90c464b9ecf3df390` and took 64,528 fields on Snes9x and 64,530 on Mesen-S. The first decisions were at 4,820 and 5,779 fields respectively for FastROM and SlowROM. The 48 subsequent visible IDs averaged about 16.4 and 19.8 seconds per ID at 60 Hz. These are emulated decode intervals for that one reply.

### Does a longer turn help?

With `chat-eval --count 128` on the host integer reference, A completed 20 of 20 replies, up from 11 at 64 positions. Its only keyword hit at either budget was the greeting. For example, WHAT PLANET DO WE LIVE ON ran to the limit at 64. The 128-position cartridge reached LF at position 66, after adding punctuation to an unrelated question about temperature.

That extended turn matched T1/T2 on Snes9x and Mesen-S with CRC `2B85`. The FastROM image SHA-256 was `c4bb977726f53cd4a50583fb296800c5c970199b3bfb79df22b89d5248bf535d`. Reproduce it with candidate A and `chat-check --count 128 --request "WHAT PLANET DO WE LIVE ON"` plus the checkpoint and core arguments above. Longer output alone did not solve the task.
