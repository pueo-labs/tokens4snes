# Tokenizer study: a 512-piece vocabulary for the assistant

> **Status.** Host-only study, December 2026. No cartridge change: the ROM, the parity ladder and every pin still use `models/tok512.bin`. The tokenizers measured here were trained and scored on a host CPU and have never been loaded by the cartridge, an emulator or the CLI. Bytes per token is a text measurement, not a speed figure. It turns into text per second only at an equal cost per token, which holds for any 512-piece vocabulary on the same model shape, but no cartridge build has used these vocabularies, so there is no parity tier behind any rate. Where this page disagrees with the [start-here page](README.md), the start-here page wins.

Question: how much more English text per token would a 512-piece tokenizer trained on our assistant data give, compared with the pinned `tok512.bin`? Each cartridge token costs the same time for a given model shape, so bytes per token is the text a player sees per token step.

## Answer

On held-out documents a tokenizer trained on our own text gives **13 to 23 percent more bytes per token** than tok512, with the same 512-ID layout. The recommended variant, `chatmix512-c0.99` (half console chat, half pretraining mix, character coverage 0.99), gives:

| Text (held-out test bucket) | tok512 | chatmix512-c0.99 | Gain |
| --- | ---: | ---: | ---: |
| Console chat documents (`sft2.txt`) | 1.577 | 1.897 | +20.3% |
| Bot replies only, the text the console generates (`sft2.txt`) | 1.605 | 1.822 | +13.5% |
| Console chat from a file it never saw (`wave2-chat.txt`) | 1.568 | 1.885 | +20.2% |
| Wikipedia-style prose (`wiki.txt`) | 1.502 | 1.743 | +16.0% |
| The pretraining mix (`mix1.txt`, all documents) | 1.505 | 1.747 | +16.1% |

A swap is not cheap, though: the model's embedding and classifier rows belong to tok512 pieces, so it needs a retrained model and touches about 25 places in the ROM, the CLI, the tests and the docs (see [Cartridge impact](#cartridge-impact)).

## Results

Bytes per token on the held-out test bucket of each file. Columns: `wiki` is Wikipedia-style prose from `wiki.txt`; `mix prose` and `mix chat` split the held-out `mix1.txt` documents; `sft2 chat` and `wave2 chat` are console conversation files; `replies` is every `Bot:` turn of the held-out `sft2.txt` documents, encoded alone. The `c` suffix is the character coverage (default 0.9999).

| Tokenizer | Trained on | wiki | mix prose | mix chat | sft2 chat | wave2 chat | replies | mix all |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| tok512 (pinned) | TinyStories | 1.502 | 1.499 | 1.570 | 1.577 | 1.568 | 1.605 | 1.505 |
| mix512 | 200 MB mix1 + all sft2 | 1.710 | 1.704 | 1.801 | 1.810 | 1.800 | 1.756 | 1.712 |
| mix512-c0.99 | same | 1.761 | 1.753 | 1.852 | 1.862 | 1.851 | 1.808 | 1.761 |
| chat512 | all sft2 | 1.633 | 1.637 | 1.851 | 1.862 | 1.848 | 1.765 | 1.654 |
| chat512-c0.99 | same | 1.692 | 1.694 | 1.922 | 1.935 | 1.919 | 1.828 | 1.712 |
| **chatmix512-c0.99** | 40 MB sft2 + 40 MB mix1 | 1.743 | 1.735 | 1.887 | 1.897 | 1.885 | 1.822 | 1.747 |
| mix512-c0.97 | 200 MB mix1 + all sft2 | 1.763 | 1.759 | 1.890 | 1.900 | 1.887 | 1.832 | 1.770 |

Held-out sizes: `wiki.txt` 3,502 documents (9.75 MB), `mix1.txt` 3,413 prose and 3,106 chat documents (8.61 MB and 0.83 MB), `sft2.txt` 2,647 documents (0.71 MB, 3,230 replies), `wave2-chat.txt` 2,800 documents (0.74 MB). Every held-out text decoded back to itself byte for byte with every tokenizer.

Coverage sweep for the mix-trained tokenizer, same data:

| Coverage | Characters | Merges | wiki | sft2 chat | replies | Byte-fallback share of wiki tokens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.9999 | 92 | 161 | 1.710 | 1.810 | 1.756 | 0.03% |
| 0.9995 | 88 | 165 | 1.719 | 1.819 | n/m | 0.06% |
| 0.999 | 85 | 168 | 1.729 | 1.825 | n/m | 0.10% |
| 0.998 | 81 | 172 | 1.740 | 1.833 | n/m | 0.22% |
| 0.995 | 74 | 179 | 1.753 | 1.849 | n/m | 0.58% |
| 0.99 | 68 | 185 | 1.761 | 1.862 | 1.808 | 1.2% |
| 0.97 | 52 | 201 | 1.763 | 1.900 | 1.832 | 5.1% |
| 0.95 | 41 | 212 | 1.755 | 1.891 | n/m | 9.1% |
| 0.90 | 27 | 226 | 1.679 | 1.843 | n/m | 18.0% |

(n/m: not measured.) A rare ASCII character costs one token whether it has its own piece or falls back to its byte, so dropping it from the character set costs nothing directly and frees a slot for a merge. Its only loss is that a fallback byte never merges. The peak is near coverage 0.97; 0.99 keeps almost all of the gain with a quarter of the fallback tokens.

For comparison, `docs/models/language-models.md` quotes 2.14 bytes per token for tok512 on its TinyStories validation fixture. tok512 is fitted to TinyStories, and on our text it falls to about 1.5.

## Slots

All tokenizers here keep the tok512 layout: ID 0 `<unk>`, 1 BOS, 2 EOS and IDs 3 to 258 for the 256 byte-fallback pieces `<0x00>` to `<0xFF>`. That is **259 of the 512 slots (50.6%) fixed** before any text is learned. The other 253 slots:

| Tokenizer | Single characters | of which non-ASCII | Multi-character pieces | Newline piece |
| --- | ---: | ---: | ---: | --- |
| tok512 | 102 | 14 | 151 | no |
| mix512 | 92 | 0 | 161 | yes |
| chat512-c0.99 | 61 | 0 | 192 | yes |
| chatmix512-c0.99 | 66 | 0 | 187 | yes |
| mix512-c0.97 | 52 | 0 | 201 | yes |

Where tok512 loses on our text:

- **No newline piece.** Every newline is a byte-fallback token that cannot merge. Chat has one or more per turn, and our prose has paragraph breaks and lists. The new tokenizers learn `\nBot:` and ` User:` as single pieces.
- **14 non-ASCII characters** that our ASCII-filtered data never uses: curly quotes, dashes, an ellipsis, `é`, `ñ`, `™`, a no-break space, a hair space, and `â` and `€` from mis-decoded text.
- **TinyStories words** such as ` Once`, ` upon`, ` Timmy`, ` little` and ` happy`, while common words in our text (` that`, ` with`, ` from`, `ation`) are split.

The largest remaining lever is the byte-fallback block itself: half of the vocabulary serves bytes that are rare in ASCII text. A layout that kept fallback pieces only for bytes that occur would free up to about 250 slots for merges. The `+3` byte rule is built into the encoder on the host and on the cartridge (`src/bench_tok512.s` line 102, `tools/tokens4snes-cli/src/tokenizer_cart.rs` line 42, `ref_model::bpe_encode`), so that change was not measured here.

## Reversible fallback study

How many of the 63 proposed wire controls can fit without removing existing merge slots? `tok-fallback` checks [two escape layouts](../math.md#text-only-escape-study) using the original token segmentation. Both free 63 IDs. Corpus mode verifies the manifest, tokenizer identity and training split before counting. It never opens dev or test. Text mode uses pinned tok512. Each report includes all 256 fallback counts, extra IDs and newly oversized documents. The decoder must reproduce every original text ID including BOS and EOS.

```sh
tokens4snes-train tok-fallback --corpus corpora/assist
tokens4snes-train tok-fallback --text "うみのむこうにあかりがみえる。"
```

| Input | Original IDs | Direct | Swap |
| --- | ---: | ---: | ---: |
| Corrected assistant train, 72,630 documents | 12,679,467 | 12,679,467 | 12,679,467 |
| `うみのむこうにあかりがみえる。` | 48 | 63 | 48 |
| `Привет` | 15 | 21 | 21 |
| `café` | 6 | 6 | 6 |

The assistant manifest is `c471296885cb8cdf721e1630ddb3d8d2ea33fafb2bb1caec47641a7d436ba3cb`. Eight distinct bytes account for all 246,133 fallback occurrences. Newline alone accounts for 221,321. Neither layout expanded any document. [Counts by ID](https://github.com/pueo-labs/tokens4snes/issues/136)

The text rows are diagnostic examples. Swap preserves raw three-byte UTF-8 sequences with an ordinary lead byte, at the expense of rarely used low controls. Both charge an extra ID for raw two-byte lead bytes, which can be frequent in some scripts. Measure each language, escape frequency, truncation, display coverage, decoder cost and actual model quality before choosing. The experiment does not insert controls. Give the new mapping its own version before changing a codec or training. Generation must constrain pending payloads. Streaming, masks, saves and undo must respect pair boundaries.

## Recommendation

Use **`chatmix512-c0.99`**: train on equal byte samples of console chat and the pretraining mix, at character coverage 0.99.

- Bot replies are what the cartridge generates. There it gives 1.822 bytes per token, 13.5% more than tok512 and within 0.3% of the chat-only tokenizer (1.828).
- It keeps prose close to the best prose tokenizer (1.743 against 1.761), where the chat-only variant drops to 1.692. Answers that carry facts read like the prose, and the model pretrains on the mix, so a chat-only vocabulary would also cost about 3% more training tokens there.
- It generalizes: on the conversation file it never trained on (`wave2-chat.txt`) it scores within 1% of the held-out part of its own chat file.
- On the mix-trained tokenizer, coverage 0.97 gains another 0.1% (prose) to 2% (chat) over 0.99, but it sends 5% of prose tokens through byte fallback, against 1.2% at 0.99. Every fallback byte is a token the model must learn to spell with, so 0.99 is the safer default.

The gain only pays once a model is trained on the new vocabulary. It belongs with the next custom assistant model, not the stock `stories260K` path.

## Method

**Training (`tokens4snes-train tok-train`).** This is byte-level BPE in the llama2.c file format that `Tokenizer::from_bytes` and the score-ordered encoder in `tools/tokens4snes-train/src/tok.rs` already read.

1. Read each input whole, or as 64 evenly spaced windows when it is larger than `--max-bytes`. Each window is cut to whole documents. `mix1.txt` is grouped by source, so reading only its first 200 MB would give no chat at all.
2. Split documents on `<|endoftext|>` and trim them. Drop dev and test documents by the corpus rule: sha256(document text)[0..2] as a big-endian u16, mod 100; 0 is dev, 1 is test. Generated `<|family:K|>` documents use the family bucket, as `corpus.rs` does. The test bucket is never trained on.
3. Give every document the leading space that the encoder adds, and start a new word at every space or newline. A piece therefore holds a space or newline only as its first byte (` the`, `\nBot:`).
4. Keep the most frequent characters until they cover `--coverage` of all characters. Every other character goes through byte fallback, which never merges.
5. Merge the most frequent adjacent pair until 512 slots are filled; ties go to the smallest pair of piece numbers. A merge whose text would equal a special or `<0xNN>` piece is skipped.
6. Write specials, byte pieces, merges in rank order with score minus rank, then characters below every merge. The existing encoder applies the highest-scoring available merge first, so it replays the training order.

Training is deterministic. Two runs on the same 263 MB gave the same SHA-256, and each run took about 12 seconds on one CPU thread.

**Measurement (`tokens4snes-train tok-eval`).** For each tokenizer and input file, it takes only test-bucket documents. A document is console chat if any line starts with `User:` or `Bot:`, and prose otherwise. Bytes are the document's UTF-8 bytes; tokens exclude BOS and EOS but include the leading space piece. Every text must decode back to itself, or the run fails. The `reply` class encodes each `Bot:` turn alone, after its label. Evaluation read 1 GB windows of `wiki.txt` and `mix1.txt` and the whole of the two chat files.

```
tokens4snes-train tok-train --input E:/ML/assist/sft2.txt E:/ML/pretrain/mix1.txt \
    --vocab 512 --max-bytes 40000000 --coverage 0.99 --out chatmix512-c0.99.bin
tokens4snes-train tok-eval --tokenizer models/tok512.bin chatmix512-c0.99.bin \
    --input E:/ML/pretrain/wiki.txt E:/ML/pretrain/mix1.txt E:/ML/assist/sft2.txt \
    E:/ML/assist/wave2-chat.txt --max-bytes 1000000000
```

Tokenizer digests (SHA-256; the files stay outside the repository like all model files):

| File | SHA-256 |
| --- | --- |
| mix512.bin | `1739671e19fb130044af1f477844cedf81083f70c2f99eed420f021d70deaeb9` |
| mix512-c0.99.bin | `2dad5eea2f134d57a61789965e5bceb9c67509754b7c65b3706fb60871349509` |
| chat512.bin | `9e0b290ef787c7514651f7894437504658452a6f2b596c61002e569fa388158a` |
| chat512-c0.99.bin | `520a1030b7a4e1f7dbaa17465997029b2b47c5c2af2f1b584a7fbb79895d7c57` |
| chatmix512-c0.99.bin | `4d79776bffe87f1db3ec11303de7d306545c6c73f79adc64cb4349db79190d87` |
| mix512-c0.97.bin | `c36edd519a133c0412cc80a58eff5e94d2ae60e74474196d1c28bee0c074cb32` |

Limits: the corpora are the ASCII-filtered files on the training machine. Bytes per token says nothing about model quality at a fixed size, and compression alone does not predict downstream quality (see the tokenizer paragraph in [language-models.md](language-models.md)). The study has no cartridge or emulator measurement.

## Cartridge impact

Read only; nothing below was changed. These are the places a tokenizer swap would touch. Line numbers are from revision `f896a00`.

**The model.** `stories260K` ties its classifier to its (512, 64) embedding, and every row belongs to a tok512 piece. A new vocabulary needs a newly trained model, a new model pin (`tools/tokens4snes-cli/src/sfc.rs` lines 23 and 24) and new values for every token ID and CRC quoted in the docs.

**ROM assembly (`src/`)**

- `bench_tok512.s`, the console BPE encoder:
  - BOS and EOS are the flag values 1 and 2 (lines 215 to 218 and 252 to 255).
  - Byte fallback is `adc #3` (lines 100 to 102), and the space prefix ID must be below 512 (lines 222 to 225).
  - Character records hold 4 UTF-8 bytes, 512 records in all (line 298), and the pair table is 16,384 bytes (line 300).
  - The keyboard draft allows 5 IDs (line 263).
  - The layout stays valid for a same-layout tokenizer, but the tables must be rebuilt.
- `terminal_output.inc`:
  - Lines 108 to 115 drop the space after BOS (ID 1).
  - Line 193 draws `?` for characters outside the small alphabet.
  - Lines 332 to 334 hold 1,024 bytes of offsets and 8,192 bytes of piece text.
  - New pieces that start with a newline (`\nBot:`) need a decision on how the terminal shows them.
- `midnight.s` lines 570 to 572 and `midnight_live.inc` lines 174 to 224 hold the Midnight Signal display directory and its 23-tile relay line.
- `night_broadcast.inc`:
  - `AIR_FORMAT = 1` (lines 5 and 6) means stories260K with tok512 in the battery log, so a new vocabulary needs a new format value.
  - Lines 12 and 198 store and range-check the 8 relay token IDs.
- `saved_replay.inc` line 73 range-checks saved IDs.
- `station_head.inc` and `station_play_head.inc` line 2 put EOS (ID 2) in the first closed row.
- `phrase_choice.inc` line 45 assumes every station phrase starts with the same space piece.
- `embedding.inc`, `first_position.inc` and `radio_sampler.inc` assume IDs 0 to 511 and 512 classifier rows. These hold for any 512-piece vocabulary.
- The examples (`notice_board`, `museum`, `turtle`, `comet_dispatch`, `ferry_post`) compare against host-filled `live_vocab` slots, so their sources do not change, but their tables do.

**Generated tables and generators (`tools/tokens4snes-cli/src/`)**

- `tokenizer_cart.rs`:
  - Lines 13 to 87 build the encoder tables: space ID, ASCII fallback, multi-byte characters and ranked merge pairs.
  - Lines 184 to 186 refuse any tokenizer but the pinned digest.
- `padbench.rs` lines 409 to 475 (`install_piece_tiles`) build the piece text and tiles, blank IDs 1 and 2, and fail past 8,192 bytes. `projection.rs` line 875 and `midnight.rs` lines 317 to 319 call it.
- `convert.rs` lines 501 to 594 check the digest and copy tok512 into the packed `tokenizer.bin`, and `layout.rs` lines 120 to 124 place it in a ROM bank.
- The game words depend on tok512 piece boundaries:
  - `tools.rs` lines 1 to 17 and 40 to 63 hold the five station phrases, chosen because tok512 gives each a distinct first token.
  - `scene_words.rs` lines 17 to 42 require every game word to be one token and every prompt to be at most 15 tokens.
  - The word lists in `club_live.rs`, `comet_live.rs`, `museum_live.rs`, `notice_live.rs` and `turtle_live.rs` would need checking again.
- EOS-first or EOS-reject rules: `station_head.rs` line 34, `tools.rs` lines 467 to 475 and `tools/station.rs` lines 139 to 146.
- `radio.rs` lines 59 to 85 and `terminal_decode.rs` lines 153 and 200 encode authored prompts.

**Host CLI, reference model and trainer**

- `sfc.rs` lines 25 and 26 hold the tokenizer pin. The pin is also checked in:
  - the CLI: `convert.rs` line 519, `corpus_eval.rs` line 247, `stress.rs` lines 157 and 158, `student.rs` lines 44 to 51, `student_gradient/train.rs`, `tools/station.rs` line 232 and `main.rs` line 226;
  - the trainer: `tools/tokens4snes-train/src/tok.rs` lines 15 and 16, `corpus.rs` and `decide/mod.rs`.
- About 40 CLI sites default to `models/tok512.bin`.
- `ref_model.rs`:
  - Lines 339 to 416 (`bpe_encode`) use BOS 1, EOS 2, byte fallback at +3 and the space prefix.
  - Lines 459 to 487 strip the space after BOS, decode `<0xNN>` and skip IDs 1 and 2.
- Save receipts carry the tokenizer digest: `context.rs`, `saved_replay.rs` and `ferry_post.rs`.
- `student.rs` lines 185 and 364 cap prompts at 24 IDs and answers at 12. More text per token makes those caps hold more text.
- In the trainer, `ckpt.rs` lines 17 to 40 require vocabulary 512, and `decide/station.rs` keeps one weight per tok512 ID.

**Tests and fixtures with tok512-dependent values**

- Token ID sequences and counts:
  - `tools.rs` lines 772 to 775
  - `notice_context.rs` lines 36 to 90
  - `student_gradient.rs` lines 13 to 15 and `student_gradient/backward.rs` line 107
  - `tokens4snes-train/src/main.rs` lines 126 and 186 to 187
  - `corpus_eval.rs` lines 83 to 86 and 398 to 405
  - `fixup.rs` lines 233 to 250
  - `prefill.rs` lines 260 to 280
  - `ref_model.rs` lines 2322 to 2340
  - `stress.rs` lines 515 to 540
  - `tokbench.rs` lines 272 to 290
  - `attention_mass.rs` lines 508 to 530
  - `midnight.rs` lines 864 to 930
- Synthetic fixtures with tok512-like IDs: `comet_live.rs`, `museum_live.rs`, `turtle_live.rs`, `club_live.rs`, `club_long.rs` and `projection.rs`.
- `docs/screenshot-sha256.txt` pins model-driven screenshots, enforced by `hygiene.rs`. They would all need capturing again.
- CI runs only fixture-model jobs and never loads tok512, so the workflows themselves would not change.

**Docs that quote tok512 facts**

- `docs/math.md`:
  - Line 7: vocabulary 512.
  - Lines 28 and 48: the 6,227-byte file.
  - Lines 250 to 272: 165 merge edges and the worked encoding.
  - Line 362, lines 434 to 462 and line 835: specific IDs, gaps and the byte-fallback count.
- `docs/verification.md` lines 29, 32, 107, 122, 560, 652, 700, 707 and 737.
- `docs/model-lab.md` lines 55, 128 to 130 and 385.
- `docs/midnight-signal.md` line 28.
- `docs/feature-parity.md` lines 41 and 129.
- `docs/models/language-models.md` lines 66, 110, 136, 296 and 305.
- `docs/models/make-your-own.md` lines 26 and 97.
- `docs/decisions.md`, `README.md` line 38 and `AGENTS.md` line 47.

The `max_token_length` header (7 in tok512, 6 to 8 here) is not a limit anywhere: both loaders skip it. The real limits are the 4-byte character record, the 8,192-byte piece-text area and the 23-tile and 30-tile line widths. All the recommended pieces are ASCII and fit those limits.
