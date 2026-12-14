# Chat with Rune and Mara

[![Mara answers HALF OF SEVEN with the calculator on an SNES](../previews/chat-cast.png)](../screens/chat-cast.png)

Ask Rune to work something out. Leave a second question half typed, switch to Mara and come back. The keyboard position, draft, answer and calculator memory belong to the contact. You can still ask the [single-turn neural writer](chat-v1.md) for a free response. The three editors share one 512 KiB cartridge.

## Play the example

Build with the [same two local inputs as T4S Chat](chat-v1.md#build-and-play). No story checkpoint is used. The two contacts share a small model trained locally in Rust when the cartridge is built.

```sh
"$cli" build --target chat --cast
"$cli" cast-check --core "$core" --capture mara.png
```

Open `build/chat-cast.sfc`. On this build, Start sends, X cycles Rune, Mara and the general writer, and L or R browses suggestions. Y copies a suggestion into the draft. Use the D-pad and A to type, Select for space, B to erase and both shoulders together to clear the draft. The limit is 30 letters and spaces. LAST marks a previous answer while you edit.

1. With Rune, press R, Y, Start. SIX TIMES NINE returns 54. Clear the draft and type DOUBLE THAT. Leave it unsent.
2. Press X. Mara cannot use Rune's number. Try DOUBLE THAT with her, then R, Y, Start. HALF OF SEVEN returns 3 R 1, meaning three with one left over.
3. Press X twice to return to Rune. His 54 and the unsent follow-up are still there. Send it for 108. A result is reusable only when it is a whole number from 0 through 99. A failed calculation, remainder or out-of-range result retires the old operand.
4. Try TELL ME ABOUT MARS or TELL ME A STORY under either name. Send YES or GO ON after a story. Each contact remembers their own place. In the general editor, Start runs the transformer, B interrupts and Y with Start selects the direct tools.

The scribe can also keep one pier number. Type PIER TWO and use **R with Start** to commit. Correct to PIER FOUR the same way. WHICH PIER reads the local copy. SHARE NOTE with R and Start gives Mara a snapshot for SIGN OFF. A correction stays private. CLEAR NOTE with R and Start erases only the current copy. Reset clears the session. These are limited example commands. There is no general notebook, saved chat history, live radio or network access.

## What made the answer

- **CALCULATOR and REFERENCE** use the [native number parser and card index](chat-v1.md#quick-mode). The tool receives the visible expression or keywords. A follow-up resolves the stored operand and calls the same 5A22 arithmetic routine again. The speaker adds a written line. A separate [learned tool router](tool-intent.md) remains experimental.
- **NOTE** uses exact command matching. An ambiguous pier cannot overwrite a note. A normal Start can ask for confirmation. A topic prediction cannot authorize a write.
- **TALK** uses a 20,480-byte integer topic classifier for short conversation. Each speaker has original [written replies](../../test/assist/chat-cast.tsv) and a separate follow-up slot. The model chooses the topic. It does not compose the sentences.
- **General writer** runs the 260,032-parameter scratch transformer on the current draft. It has no access to the other editors' notes or numbers. The screen replaces the leading role label with T4S. Token receipts retain the original text. Free generation can be wrong.

## What the tests show

The contact model can now answer WHAT IS YOUR IDEAL BREAKFAST under either name and decline WHAT DOES THIS BADGE MEAN. The earlier classifier declined the first and mistook the second for a request for help. Both use the same word and letter features, signed bytes, native score thresholds and ROM space.

The Rust builder uses the original 196 examples and [259 more](../../test/assist/chat-cast-extra.tsv). Of the new prompts, 145 broaden the 19 topics and 114 teach the model to decline, including negations and requests about the wrong object. The host trains one linear classifier per topic. The cartridge adds up scores and uses a fixed zero rival for an unknown topic. All 196 original prompts now pass the gate. The earlier averaged perceptron declined 16.

| Host topic selection | Right | Wrong topic | Declined a supported request | Declined an unsupported request | False accepts |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Development](../../test/assist/chat-cast-eval.tsv), original perceptron | 13 | 2 | 23 | 31 | 7 |
| Same 196 examples, new fit | 14 | 2 | 22 | 33 | 5 |
| New fit with all 341 positives | 26 | 1 | 11 | 26 | 12 |
| New fit with positives and negatives | 24 | 1 | 13 | 35 | 3 |
| [Second panel](../../test/assist/chat-cast-compare.tsv), original perceptron | 26 | 4 | 25 | 41 | 16 |
| Second panel, new fit with positives and negatives | 34 | 4 | 17 | 48 | 9 |

The development panel helped choose the fit. We tested positive targets of 320, 416, 512 and 608 and negative ceilings of 0, 96 and 160 on each of the three training sets. We required the key scripted prompts to pass, no wrong topics and at least 180 correct on the original training set, and at most two wrong topics and seven false accepts on development. Among eligible fits we maximized correct answers minus twice the sum of wrong topics and false accepts, breaking ties by correct answers on development then original training. We froze the 416 and zero fit before scoring the second panel. Fixed-point training reproduces the selected 20,480 bytes with SHA-256 `4b5a9560d8cc88833223fcfb41ad7ea7823642b96d4a9690ba45988b239e0fbd`.

The second panel contains 55 supported and 57 unsupported requests after removing two exact overlaps. The checks reject literal repeats across the training data and both panels. Close templates remain, such as naming a shade of blue versus green. Both panels are public development evidence. They measure the host topic choice alone. They cannot establish conversational quality, novel reasoning or generalization to new families. Keep a blind player review and a separate family holdout before changing defaults.

The dual-core test uses gamepad input only. It compares 40 exchanges with expected outcomes, including all 20 scores on classified turns, tool operands and results, private corrections, cross-contact follow-ups and the displayed pixels. Six turns replay the breakfast, bad day and badge requests from the second panel with both speakers. A separate sequence tests three draft slots, direct tools and interrupting a real neural submission. CI runs a synthetic writer with the same contact data. The local test also checks a full HEY turn against the integer writer.

Both Snes9x and Mesen-S matched at T0 on the 40 turns. The first verified complete replies appeared two to three fields after Start, excluding typing. For HEY on the separate writer, T1/T2 matched all 38 decisions including EOS, 15,640 KV bytes, 200 live layer checksums, 512 final logits and the transcript pixels. It took 35,985 fields from reset on Snes9x and 35,987 on Mesen-S. These are emulator results with checkpoint D on the default 64-position FastROM build. Neither test measures a physical console.

See the [ROM layout and bounds](../math.md#chat-contacts) and [capture recipe](../verification.md#playable-scene-captures). The next tests in [#205](https://github.com/pueo-labs/tokens4snes/issues/205) include multiple chats with the same speaker, useful recall beyond one typed field and measured model-proposed tool calls.
