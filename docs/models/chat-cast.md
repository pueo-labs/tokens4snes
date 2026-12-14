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

On the 196 authored training prompts the classifier's highest score picked the intended topic every time. The acceptance gate declined 16. For a separate [76-question development screen](../../test/assist/chat-cast-eval.tsv), two new phrasings per topic yielded **13 correct, 2 wrong and 23 declined**. On 38 unrelated or negated requests it declined 31 and accepted 7. This is a host measurement of topic selection alone. It is weak on unfamiliar language. These public examples cannot establish generalization after tuning. Reserve a fresh comparison and a blind voice review before any default change.

The dual-core test uses gamepad input only. It compares 34 exchanges with expected outcomes, including all 20 scores on classified turns, tool operands and results, private corrections, cross-contact follow-ups and the displayed pixels. A separate sequence tests three draft slots, direct tools and interrupting a real neural submission. CI runs a synthetic writer with the same contact data. The local test also checks a full HEY turn against the integer writer.

Both Snes9x and Mesen-S matched at T0 on the 34 turns. The first verified complete replies appeared two fields after Start, excluding typing. For HEY on the separate writer, T1/T2 matched all 38 decisions including EOS, 15,640 KV bytes, 200 live layer checksums, 512 final logits and the transcript pixels. It took 35,985 fields from reset on Snes9x and 35,987 on Mesen-S. These are emulator results with checkpoint D on the default 64-position FastROM build. Neither test measures a physical console.

See the [ROM layout and bounds](../math.md#chat-contacts) and [capture recipe](../verification.md#playable-scene-captures). The next tests in [#205](https://github.com/pueo-labs/tokens4snes/issues/205) include multiple chats with the same speaker, useful recall beyond one typed field and measured model-proposed tool calls.
