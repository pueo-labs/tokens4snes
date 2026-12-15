# Model lab and console bench

Start with a question the game can answer. Does changing a fact change the reply? Can the cartridge reproduce the same decision after reboot? Does a volunteer react to a different cue? The bench uses the existing converter, assembly and emulator replays. The local Rust CLI installs no model service.

## Run the bench

Build the release CLI and install the stock model and tokenizer as described in the [README](../README.md). From the repository root:

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
core=/usr/lib/libretro/snes9x_libretro.so
"$cli" console-bench --suite dialogue
"$cli" console-bench --suite inference --mapping fast --count 6 --emu
"$cli" console-bench --suite actions --core "$core"
"$cli" console-bench --suite controller --core "$core"
"$cli" console-bench --suite saves --core "$core"
"$cli" console-bench --suite audio --core "$core"
```

| Suite | Evidence |
| --- | --- |
| Dialogue | Host integer reference. Four public paired fact swaps, per-side mean log-likelihood margin, actual greedy reply and token IDs. Correct on a pair requires strictly preferring the matching answer in both directions. |
| Inference | Native ROM compared with the integer reference on layer CRCs, KV and final logits. Add `--emu` to run the installed independent cores. |
| Stage policies | Replay three identical opening tricks with the learned volunteer and two authored controls. Check gaze, catches and reveals on the chosen core. |
| Actions | Action Desk on the chosen core. Exercise the fast first-token choice, phrase fallback, player confirmation and next observation. Add `--station-policy indexed`, `full` or `authored` for the [two-order Station Shift comparison](verification.md#playable-station-shift). |
| Controller | Eight lifecycle cases at two direct-page addresses on the chosen core. |
| Saves | Standalone Cape Orion controller, rendered scene, filing, reboot and interrupted writes. |
| Voice | `console-bench --suite voice --core <core>` checks a known four-part volume contour through the native sampler. [Speech clip experiment](voice-and-portrait.md#recorded-speech-through-the-cartridge) |
| MAC interrupt | `console-bench --suite mac-nmi --core <core>` interrupts the real terminal and radio handlers between multiplier operand writes. Register, stack and wrong-latch controls run on the chosen core. |
| Audio | Controller events, SPC700 acknowledgement and stereo pitch and silence windows. |
| Measure | Replay a studio take and outdoor performance. Check nine pitches, rests, note spacing, stereo placement, sleep and return using the rendered stereo samples. |

Dialogue uses a pinned 512-piece tokenizer, a cold cache per prompt, 24 tokens including BOS for the prompt and 12 including EOS for the reply. The receipt identifies the checkpoint, tokenizer and fixture by SHA-256. These are public development probes. The stock checkpoint preferred both matching replies on **0/4** pairs. Its continuations often introduced a character instead of answering. The [longer fact test](math.md#held-out-effect-of-probability-rounding) repeats these probes near 128 and 240 prompt positions under three attention arithmetic modes. The complete native Action Desk is a separate way to use the model when a game needs a decision.

## Refine a stock-shaped candidate

```sh
"$cli" student-refine --out build/student-fit-1.bin
candidate=$(sha256sum build/student-fit-1.bin | cut -d' ' -f1)
"$cli" console-bench --suite dialogue --model build/student-fit-1.bin --model-sha256 "$candidate"
"$cli" console-bench --suite inference --model build/student-fit-1.bin --model-sha256 "$candidate" --mapping fast --emu --prompt Red --count 6
"$cli" student-refine --model build/student-fit-1.bin --model-sha256 "$candidate" --out build/student-fit-2.bin
```

Each iteration varies one scalar across the 64 existing final norm gains, converts each candidate and measures completion-token plus EOS loss on the integer path. It picks the training winner, compares that winner with its parent on separate development examples, and writes a new file only for a strict development improvement. Architecture, on-cart operations, cache and packed table sizes are identical. The files under [test/dialogue](../test/dialogue) contain the original public prompts. Four training and three development prompts make this a wiring experiment.

Starting from stock, nine successive candidates reduced development loss from 6.883347 to 4.652398 nats per target. The tenth search retained its parent. All nine still scored **0/4** fact pairs. Flattening an overconfident distribution can improve loss without teaching a single new fact. Leave the stock model in the game. Candidate one's native six-position FastROM test matched three generated IDs and 2040 KV bytes in both Mesen-S and Snes9x, CRC 24C2. The next training experiment needs distinct scenario families, supervised completion targets and a sealed blind set.

### Fit 64 independent gains on paired scenes

`student-refine --per-channel --out build/gain-fit.bin` fits the existing 64 final normalization gains with 24 full-batch gradient updates of size 0.15. Its four original training families each have two versions with opposite answers. The two development families stay together and never enter the gradient. Only reply tokens and EOS contribute to training loss. A central-difference test checks the analytic gradient. The cartridge format, classifier, KV budget and assembly path stay the same. [Paired scenes and split](../test/dialogue/gain-families.tsv)

Starting from stock, the 40 training targets improved from 7.224989 to 5.376320 nats per target. Integer development loss improved from 7.138789 to 5.311924, yet the candidate preferred both correct answers on **zero of two** development pairs. Stock got one pair right. The trainer therefore retains the parent. The separate public dialogue bench also scored the trial at 0/4. These tiny public sets measure a failure mode, with no blind quality score.

For diagnostic reproduction, add `--keep-trial` and a fresh output path. The rejected checkpoint SHA-256 was `6c361e9b8059b3b716b7d664bcf0b44483e7d850e390726270bfcfc11d0622a4`. On the six-position FastROM replay for “Red”, Snes9x and Mesen-S matched the integer reference on the three generated IDs (286, 261, 376), all 2040 KV bytes and CRC 24C2.

Repeat with `--fact-contrast` to test a second objective on the same frozen families, 64 gains, 24 updates and learning rate. At the first token where the two possible answers differ, the model sees the same reply prefix for both choices. Its extra loss rewards giving the correct next token the higher logit. Across the eight training choices that binary loss fell from 0.761944 to 0.754568. Integer development loss reached 5.326509 and the trial again scored 0/2 development pairs and 0/4 public dialogue pairs. This small adjustment to the output gains did not teach reliable fact selection. Before adding more data or promoting a checkpoint, compare a trainable representation of the scene facts against a simple authored decision rule.

A long-running experiment can stop at any completed update from 1 through 23.
Supply a fresh output path for the optimizer state. Resume with the same parent
and objective. The state records the parent digest, corpus digest, objective
version, completed update count and all 64 gains as exact float64 bits. The
reader checks the file digest before applying another update. A resumed run
applies the same integer development and paired-fact promotion checks. For both objectives, stopping after update seven and resuming through update 24 reproduced the uninterrupted candidate byte for byte.

```sh
"$cli" student-refine --fact-contrast --pause-after 7 --out build/contrast-7.state
"$cli" student-refine --fact-contrast --resume build/contrast-7.state --keep-trial --out build/contrast-trial.bin
```

### Check what fine-tuning costs on ordinary stories

Use the same pinned 300-excerpt validation fixture as the baseline. With
`--stock-context`, the evaluator scores each complete excerpt that fits in
256 forward passes, including the BOS input. It omits four longer excerpts.
Both models see the same 139,756 source bytes and 65,241 next-token targets.
The receipt identifies the checkpoint, tokenizer and fixture, and reports
float and integer bits per byte, top-one and top-five agreement, KL divergence
and residual saturation. Lower bits per byte means the model assigned more
probability to the observed text.

```sh
"$cli" eval --stock-context --corpus "$fixture"
"$cli" eval --stock-context --corpus "$fixture" --model build/gain-fit.bin --model-sha256 "$candidate_sha256"
```

On this corpus the baseline scored 0.814906 float and 0.821187 integer
bits per byte. The rejected 64-gain trial above scored 0.848078 and 0.854293
respectively. Both recorded four residual saturations. The trial regressed
in each of the four position buckets. Its improved dialogue development loss
came at a measurable cost to general story prediction.

### Fit the two answer rows

Can the frozen stock hidden state distinguish a positive answer from a negative one if the classifier learns how to read it? This trial fits both 64-element vocabulary rows at the first token where `Yes.` and `No.` differ (IDs 452 and 458). It uses the same eight training prompts from the bell, gate, lamp and boat families, with one target per prompt. Neither row occurs in the training prefixes, so the parent supplies the exact hidden features for every update even though the input and output weights are tied. The loss includes all 512 vocabulary choices. The optimizer takes 24 full-batch steps of size 0.01.

The fixed run used no development or holdout rows for fitting or step selection. Flag and seat are the earlier development families. Lift, locker, oven and ticket are four new paired game situations. Each asks the same question twice with one scene fact changed. A family counts only if the integer model prefers the correct complete reply, including EOS, in both directions. [Training and development rows](../test/dialogue/gain-families.tsv) · [Reserved prompts](../test/dialogue/answer-row-holdout.tsv)

| Measure | Parent | Two fitted rows |
| --- | ---: | ---: |
| Float training loss, first differing token, nats | 3.624797 | 0.779970 |
| Integer development reply loss, nats/target | 7.138789 | 6.717977 |
| Development families with both replies correct | 1/2 | 0/2 |
| Integer reserved reply loss, nats/target | 7.127690 | 6.720991 |
| Reserved families with both replies correct | 0/4 | 0/4 |
| Ordinary-story float bits/byte | 0.814906 | 0.819539 |
| Ordinary-story integer bits/byte | 0.821187 | 0.825789 |

Scoring just the first differing token also gave both models 0/2 development and 0/4 reserved families. The trial assigned more probability to answer tokens but did not learn to select an answer when the fact changed. It also regressed in all four ordinary-story position buckets on the 65,241 targets described above. The parent stays in use.

Two independent invocations produced the identical 1,056,540-byte checkpoint, with 425 changed bytes confined to the two tied rows. Packing uses the existing table sizes, KV layout and 65816 inference. The six-position FastROM replay for `Yes` consumed row 452 in the prompt and row 458 during generation. Mesen-S and Snes9x matched IDs 410, 458 and 411, all 2,040 KV bytes, all 512 final logits and CRC D4E8. This establishes execution parity for that trace. The behavioral scores above come from the integer reference.

```sh
"$cli" student-refine --answer-rows --keep-trial --out build/answer-rows.bin
trial=34a57537fcdf8790bb6c7e8227a58eea4ee5abc33904cba403dc1b2ee163a5d0
"$cli" eval --stock-context --corpus "$fixture" --model build/answer-rows.bin --model-sha256 "$trial"
"$cli" console-bench --suite inference --mapping fast --emu --prompt Yes --count 6 --model build/answer-rows.bin --model-sha256 "$trial"
```

## Prepare TinyStories warmup data

Use a permitted local UTF-8 shard of complete records from the training split, ending at a literal `<|endoftext|>`. The command accepts up to 1 MiB per shard and 16384 bytes per story. Supply the upstream dataset commit and the SHA-256 of the exact shard. Only the stock tokenizer is supported.

```sh
"$cli" student-warmup --input "$shard" --revision "$dataset_commit" --sha256 "$shard_hash" --out build/warmup.tsv
```

The first output row identifies the format, training split, source, revision, shard hash and tokenizer. Each subsequent row contains the zero-based story and window indices followed by token IDs. A window holds at most 64 IDs. Neighbors overlap by one input token so every causal transition, including EOS, is scored once. Stories never share context. Training examples from this source cannot establish a stock model's independent dialogue quality.

A bounded read of bytes 0 through 65535 of the pinned V2 GPT-4 training file gave 64729 bytes through the final complete delimiter. Shard SHA-256 `000954fd1e27a10833dd7d3d1266852843018df698e63b298be290cb121e2cde` produced 81 stories, 535 sequences and 31121 training targets. Output SHA-256 was `f8e70ac00f71fb7e8022933b6feef745255b297b7993ce66f8264a21063cf054`. The source card names CDLA-Sharing-1.0. [TinyStories card and data revision](https://huggingface.co/datasets/roneneldan/TinyStories/blob/f54c09fd23315a6f9c86f9dc80f725de7d8f9c64/README.md)

The same bounded inspection of NVIDIA's response-length-control JSONL yielded nine complete conversation records and 30 assistant turns. Visible answers and reasoning occupy separate fields. A future brevity experiment must extract only permitted visible answers, retokenize to the actual display budget and count rejects. The calibration above used original fixtures. Review the pinned card and upstream terms before adopting this data. [NVIDIA dataset card](https://huggingface.co/datasets/nvidia/Nemotron-SFT-Instruction-Following-Chat-v4/blob/53cb67a8ecb33dc445f9f3a2d23460d02ec7c3c6/README.md)

<a id="picture-letters"></a>

## Postcard Harbor

Give the cartridge a short prompt. Rust fits a small image model from 16 original captions and four original prints, then stores the prompt and model in a 32 KiB LoROM. At boot the 65816 encodes the prompt, runs the learned decoder and writes the picture to the PPU. The build accepts up to 64 UTF-8 bytes. The build supplies a first print. Press Start on its picture to edit the prompt. Left and Right choose a letter or space, A writes, B erases, Select clears and Start prints again. The controller alphabet is A through Z and space. From a finished print, X saves a postcard and Y opens the gallery. X on a print that matches the newest card files nothing and shows ALREADY SAVED. Start or B on an empty caption shows THE CAPTION IS EMPTY. L browses newer cards, R browses older cards and B returns to the working print. All lettering stays inside tile columns 2 to 29 and rows 1 to 26. Status lines sit above the print and the controls below it. The gallery retains the three most recent saves. Richer color, finer detail and a substantially larger training set remain open. [Postcard Harbor production plan](https://github.com/pueo-labs/tokens4snes/issues/7)

```sh
"$cli" build --target picture --prompt "a little sailboat" --out build/picture.sfc
"$cli" console-bench --suite picture --prompt "a little sailboat" --core "$core" --capture build/first-print.png
```

The model predicts two palette-index bits at each of 16 by 12 positions. A signed perceptron learns each bit from byte-pair features. The 384 classifier rows reduce exactly to 16 distinct rows. The cartridge stores 1024 weight bytes and 384 one-byte indices. A prompt needs just 16 dot products for all 192 cells. The renderer enlarges each cell to 16 by 16 screen pixels. Mesen-S and Snes9x matched the host's 192 cells and their placement across 57344 pixels for the sailboat, a French prompt, an unfamiliar scene and a maximum-length input. This verifies inference and rendering. Recognizing novel subjects is an open quality test. [Original drawings and captions](../test/painter/prints.txt)

Each saved card contains the exact prompt bytes (up to 64), palette selector and all 192 predicted ink indices. Opening an older card displays those stored indices. A fourth save asks before replacing the oldest card. Release X and press it again alone to confirm, or press B to keep all three cards. A plain LoROM with 2 KiB of battery SRAM holds two 1 KiB pages. The cartridge writes a new generation to the inactive page, computes a CRC16-CCITT over the version, generation, count and three card records, then writes its single-byte commit marker last. Each 258-byte record has fixed offsets. On load the cartridge checks length, palette and every ink before using a card. Supported ASCII letters appear in the editor on up to three rows of 28. The gallery shows the caption above the card and stops a longer caption at its last word break within 28 letters. Other bytes remain in the record and appear as blank glyphs.

See the [capture table](verification.md#playable-scene-captures) for the current dusk sailboat ROM digest and the [save guide](save-format.md) for exporting, sharing and restoring prints. The benchmark saves four consecutive cards, cold-boots the gallery, checks the three retained cards against the host model and compares the native pixels, including each caption, status line and browsing controls. A repeated X on the same print must leave the battery unchanged. It verifies that browsing preserves both the working print and the battery. A cold boot from an emulator capture taken during an actual save recovered the preceding gallery. Separate cases cover a partial page, a corrupted ink byte and a CRC-valid record with an invalid length. The [published opening frame](screens/postcard-harbor.png) comes from Snes9x.

Run `picture-study` to compare the integer image model with its cheapest competitor: retrieving an original drawing using cosine similarity of the same caption features. Each case scores recall separately for each of the four inks, then averages the four values. A blank sheet earns 0.250. This measures agreement with one target drawing; other aesthetically valid interpretations can score poorly.

| Withheld prompt | Learned picture | Retrieved drawing |
| --- | ---: | ---: |
| the sail on my boat | 1.000 | 1.000 |
| a fir in the snow | 0.824 | 1.000 |
| the whale in the water | 0.842 | 1.000 |
| a roof on a cottage | 0.827 | 1.000 |
| a moth with open wings | 0.344 | 0.353 |
| a brass bell | 0.403 | 0.543 |

The final two subjects have no training drawing. The learned model beat the blank sheet but never beat retrieval on these six prompts. The next data collection should systematically vary shape, color, part placement and composition across independently drawn families. Keep these exposed prompts as regressions and create fresh held-out families for future selection. [Unseen drawings](../test/painter/unseen.txt)

Postcard Harbor also learns a lighting choice directly from text. A separate 64-byte classifier selects one of two original four-color CGRAM palettes. It trains on 24 captions pairing four subjects with six lighting phrases. Change only the light in `a bell at dawn` and `a bell at dusk` to try it. The host test holds out the subjects bell, sailboat and moth and checks both members of six such pairs. This tests reuse of familiar lighting phrases with new subjects. Recognizing the subject itself and placing local colors within a scene are separate challenges.

The same study measures how much the shape changes when only the caption's light changes. It compares six paired prompts, 1152 cell pairs in total. The original full-caption decoder preserved 1001 ink indices. Its foreground intersection covered 402 of the 478 cells marked in either version. Training with the same drawings under four additional lighting phrases preserved 1051 indices and increased foreground overlap to 328/374. That candidate also lost detail on two familiar subjects: per-ink recall fell from 0.824 to 0.388 for the fir and from 0.842 to 0.402 for the whale. The cartridge keeps the original shape weights and supplies the subject prefix to them when a caption ends in “at dawn”, “at dusk”, “in sunlight”, “in moonlight”, “in amber light” or “in blue light”. The learned palette selector still reads every byte. This preserved all 1152 paired ink indices and all 390 foreground cells in the six comparisons. For example, changing “a bell at dawn” to “a bell at dusk” changes the inks and keeps the bell in place. This suffix convention is authored. Other phrasing still passes through the full shape decoder. Reproduce all three comparisons with `picture-study`.

### Train a picture cartridge from your own prints

Draw two or more subjects you want the player to be able to ask for. The example file contains a harbor lantern and a signal pennant. Each record starts with a line of captions separated by `|`, followed by twelve rows of sixteen cells. Choose from `.o+#` in order from paper to the darkest ink. Leave a blank line between records. The fitter reads up to 64 KiB and 256 caption samples. Each caption can use up to 64 UTF-8 bytes. [Editable training set](../test/painter/wharf.txt)

```sh
"$cli" build --target picture --prints test/painter/wharf.txt \
  --prompt "lamp at the wharf" --out build/wharf-letters.sfc
"$cli" console-bench --suite picture --prints test/painter/wharf.txt \
  --prompt "lamp at the wharf" --core "$core"
```

The build fits the signed cell classifiers on your computer and packs the distinct rows into the cartridge. The row index has one byte, allowing up to 256 distinct rows. The 65816 uses those weights for both the opening caption and the player's edits. The corpus digest covers the exact input bytes. Changing from LF to CRLF preserves the learned weights but changes the corpus digest.

![The wharf training cartridge renders a copper lantern on cream paper](previews/wharf-lantern.png)

The wharf model reproduced every cell for all six training captions. The Snes9x screenshot shows `lamp at the wharf` on ROM `04baad3e6521d5941558cbac84d0e87989207a5f0511ae3ab2d08b540283a859`. Compare a new subject or paraphrase with the intended drawing before drawing conclusions about recognition. The earlier held-out study still uses only the original four training prints.

Run the same scoring rule against your own evaluation file:

```sh
"$cli" picture-study --prints test/painter/wharf.txt --held-out test/painter/wharf-eval.txt
```

The command verifies that the learned rows fit the cartridge index and compares the cartridge prediction, the nearest training drawing and blank paper on each caption. Repeated captions across splits are rejected, including ASCII case changes. An exact match to a training *drawing* is labeled so a new caption for a familiar subject can be distinguished from a new target image. On the two wharf paraphrases, the learned model and retrieval both scored 1.000 per-ink recall. On the new bell buoy drawing, both returned the pennant and scored 0.323 against blank paper at 0.250. The wharf weights give the maker control over familiar pictures. This test found no advantage over retrieval on an unfamiliar subject. [Evaluation captions and target drawings](../test/painter/wharf-eval.txt)

For the next visual corpus, vary the named shape, the object receiving a color and the relative position independently. Preserve paired captions that change only one attribute. This follows the distinction between attribute binding and object relationships in T2I-CompBench. The four-ink fixture measures target-cell agreement locally and uses original drawings. [T2I-CompBench paper](https://proceedings.nips.cc/paper_files/paper/2023/hash/f8ad010cdd9143dbb0e9308c093aff24-Abstract-Datasets_and_Benchmarks.html)

### An unseen roof and door on one print

![Postcard Harbor rendering a dome above a barred doorway on the stock cartridge](previews/gatehouse.png)

The gatehouse study gives the same picture decoder six original drawings. Each has one of three roofs and one of three doors. Three pairings are held back completely, with two descriptions for every pairing. The roof and doorway occupy fixed regions by design. The prompts contain no panel conjunction or lighting suffix. All 192 cells come from the learned decoder. It uses 13 distinct signed rows (832 weight bytes) plus 384 row indices. [Training prints](../test/painter/gatehouses.txt) · [Held-out prints](../test/painter/gatehouses-eval.txt)

```sh
"$cli" picture-study --prints test/painter/gatehouses.txt --held-out test/painter/gatehouses-eval.txt
"$cli" build --target picture --prints test/painter/gatehouses.txt --prompt "domed roof over barred door"
```

| Held-out pairing | Learned, roof named first / door first | Closest caption, roof first / door first | Best entire training drawing |
| --- | --- | --- | --- |
| Pointed roof, arched door | 0.929 / 0.910 | 0.930 / 0.900 | 0.930 |
| Crenellated roof, double door | 0.962 / 0.971 | 0.887 / 0.895 | 0.921 |
| Domed roof, barred door | 0.981 / 0.981 | 0.906 / 0.921 | 0.942 |

The last column gives retrieval access to the **correct target image** to select the best possible whole training drawing. All six predictions differed from every training drawing. Four beat even that whole-drawing upper bound. The pointed arch was harder, and changing the word order affected both of its outputs. A hand-written builder could also combine these particular pieces. The experiment demonstrates learned reuse on three held-out combinations in a controlled drawing family. Unfamiliar objects, layouts and open-ended image quality still need independent evaluation.

Snes9x and Mesen-S checked all six prompt builds, including all predicted cells, 57,344 displayed pixels per frame and gallery recovery. The screenshot is from Snes9x on stock LoROM `19404f34d73ab6a0e086059220921f296540ef90c1beb01424c82da5da2f8173`. Reproduce it with `console-bench --suite picture` using the same prints and prompt, plus `--core` and `--capture`.

### A postcard on the turntable

Press A on a finished print or an open gallery card to lay it on the studio
table. Left and Right turn it through five angles. B puts it back where you
found it. Start places that card's caption in the editor, including when
you picked an older card from the gallery. A second Start submits your edit.
Turning or editing a filed card leaves its saved image intact until you
choose to save another print.

![The learned blue sailboat print, turned on its paper mount above a dark studio table](previews/picture-turntable.png)

```sh
"$cli" build --target picture --turntable --out build/picture-turntable.sfc
"$cli" console-bench --suite picture --turntable --core "$core" \
  --turn-capture build/picture-turntable.png
```

The optional 32 KiB LoROM draws the current 192 predicted cells in their
actual four inks. The CPU writes one tile ID per cell to Mode 7's low VRAM
bytes. The high bytes hold eight 8 by 8 patterns for the table, paper, shadow
and print. Sprites keep the title and controls upright while the PPU rotates
the mounted card. Entering the view prepares VRAM during forced blank.
Each turn changes only eight matrix register bytes during VBlank. The
gallery uses the same two 1 KiB pages in the stock 2 KiB battery.
[Mode 7 transform](https://snes.nesdev.org/wiki/Mode_7_transform) |
[Native view and data](../src/picture_turn.inc)

The regular editor and learned print use Mode 0. Start first restores that
display, including its palette, glyphs and tilemap. The byte encoder then
uses shifts and addition when the player submits. A separate diagnostic
uses the PPU multiplier to perform the encoder's actual multiplication of
the preceding byte by three. A deliberate request under Mode 7 is rejected
before its first operand write. Submitted captions exercise that same
operation after the Mode 0 restore, and their native cells and pixels
match the ordinary cartridge.

The sailboat turntable ROM has SHA-256
`4706943a3c19b44de2a526845e68386158a5bda3589c8d2f488976ac9c19ec9b`.
The replay checks nine complete displayed frames against an independent
fixed-point transform, including reversals, held input and both angular
limits. Both emulator lineages reproduce the exact 15-bit SNES
colors, including the wood grain and stationary lettering. A second sequence cold-boots a separately filed caption, inspects
it without writing SRAM, opens its editor and repaints. The original gallery
power-cut and corruption checks run on the turntable build as well.
[Framebuffer and controller replay](../tools/tokens4snes-cli/src/picture_turn.rs)

### Two subjects on one postcard

Enter `a sailboat and a pine tree at dusk`. The first interior “ and ” divides the subject text into two prompts. The 65816 runs the same 16 learned shape rows on each, takes the central eight columns from each 16 by 12 print, and places them side by side. The lighting head still sees the whole caption. Changing the subject order reverses the panels. The panel arrangement is an authored composition rule. Both subject drawings come from model inference. The extra picture workspace is 192 WRAM bytes. Cartridge size, weights and battery format stay the same.

![A sailboat on the left and a pine on the right in the dusk palette](previews/picture-pair.png)

`picture-study` tests all 12 ordered pairs of the four training subjects, each in its original caption. The training set contains no paired prints. Given each full sentence, the single-subject decoder matched 939 of 2304 target ink indices. Applying the same decoder separately to the two prompts matched all 2304. This tests the specified layout on familiar vocabulary. The unseen bell and moth results above still apply. The paired test borrows the idea of reversing the same words from [Winoground](https://openaccess.thecvf.com/content/CVPR2022/html/Thrush_Winoground_Probing_Vision_and_Language_Models_for_Visio-Linguistic_Compositionality_CVPR_2022_paper.html).

Both Snes9x and Mesen-S checked every display pixel, gallery recall and interrupted saves for the sailboat and pine in both orders. Reproduce the pictured print with `console-bench --suite picture --prompt "a sailboat and a pine tree at dusk" --core <core> --capture build/picture-pair.png`.

### Teaching the cartridge which flag flies higher

"The diamond flag over the bars flag" and "the bars flag over the diamond flag" have the same counts of adjacent byte pairs. Any linear row using those counts gives both prompts the same score, even with more training. The optional `--ordered-features` encoder tags the second half of each subject by flipping bit 5 of its six-bit feature index. Lighting uses its original features. Paired panels each begin with a fresh intercept and midpoint. The console still uses 64 signed bytes per distinct classifier row.

The training sheet shows eight ordered combinations on a two-flag mast. Four combinations are reserved, each with two captions. All four reversed-caption pairs collapsed to identical cells with the original encoder. All four changed with the ordered encoder. Mean four-ink recall across the eight captions rose from 0.827 to 0.906. All eight improved, three exceeded the best entire training drawing, and one reproduced a training drawing. The fit used 28 distinct rows (1792 weight bytes), compared with 19 (1216 bytes) for the original encoder on the same data. The experiment covers vertical order in this illustrated family. The mast and flag positions come from the training sheets.

![Two pennants on a mast, with a diamond design above two bars](previews/signal-flags.png)

```sh
"$cli" picture-study --prints test/painter/signal-flags.txt --held-out test/painter/signal-flags-eval.txt --ordered-features
"$cli" build --target picture --prints test/painter/signal-flags.txt --ordered-features --prompt "the diamond flag over the bars flag" --out build/signal-flags.sfc
```

For each of the eight prompts, Snes9x and Mesen-S checked all 192 predicted cells, 57,344 displayed pixels and gallery recovery. Both also replayed a two-panel dusk prompt with the same model. The pictured cartridge has SHA-256 `174544075d5a3c11f78aa201651e7f3233287d8a780643eaefc9ef4a34a924ff`. [Training sheet](../test/painter/signal-flags.txt) · [Held-out sheet](../test/painter/signal-flags-eval.txt)

## The Vanishing Act

```sh
"$cli" build --target vanishing-act
"$cli" console-bench --suite stage --core "$core"
```

The opening line states the rule: cue one side, swap the other. Choose a wing with Left or Right. A raises a silk on that side (silent, playable with audio muted). Y rings a brief decaying handbell with a matching visual bell marker. Watch the volunteer's head, brow and pupils turn clearly toward the cued side, then press B at the named prop's table while they look elsewhere. On a caught swap, an OAM sightline arrow holds from the volunteer's eyes to the caught table so you can see what happened; press L to undo only that caught move (once per catch) or cue again. On a successful swap, a visible transformation burst appears over the table alongside a short rising 500 Hz to 750 Hz musical reveal answer and a skippable applause beat. Complete the wooden bird, the borrowed glove and the empty chair to reach curtain call. Select starts another rehearsal and silences any active tone immediately. The curtain card shows whether this show was clean or needed recovery, and below it the same for the best saved show. The cartridge keeps the lowest exact catch count in its 8 KiB battery SRAM, separately for each volunteer. Select starts a new show with that record intact.

The SNES policy consumes five visible state bits: selected wing, previous gaze, silk or bell, whether the performer repeated a side, and whether the final volunteer is watching. The host fits a nearest-example classifier from 14 manually labeled rehearsal states in coordinates relative to the cued side. Each possible input becomes a single gaze byte in a 32-byte ROM table. The model receives the cue before a swap can be attempted. Only the authored state machine advances an act. A repeated silk draws a different response on the same wing, and the experienced Act 2 volunteer rejects repeated cues that worked earlier, forcing a different choice.

The native replay checks a silent first reveal (zero PCM before the swap, rising musical reveal answer afterwards), caught-swap sightline holding and single-move L undo (confirming a second L is ignored), experienced Act 2 cue switching, a brief decaying handbell with zero stuck playback after holding Y or pressing Select mid-bell (`src/audio/stage.spcasm`), all OAM overlay sprites and BG1 portrait pixels, active DMA bounds (`0B` same wing, `10B` hand, `64B` message, `1,344B` gaze, `1,728B` act change), cold SRAM recovery at all eight byte boundaries and worse-show preservation. [Production issue and additional concepts](https://github.com/pueo-labs/tokens4snes/issues/55)

### A fourth volunteer for rehearsal

Try a different question in The Vanishing Act. Can you make the shortest sequence that works on **every** volunteer harder to memorize, while a player watching the eyes can still learn the trick? The [trainer](../tools/tokens4snes-train/src/decide/stage.rs) searches the gaze decisions under a playability constraint. The [cartridge check](../tools/tokens4snes-cli/src/stage_trial.rs) independently finds routes, then presses the buttons on unmodified game code. The 32-byte policy controls only where the volunteer looks.

```sh
cargo run --locked --release --manifest-path tools/tokens4snes-train/Cargo.toml -- decide stage > volunteers.md
policy=$(awk '$1 == "playable_policy" {print $2}' volunteers.md)
"$cli" stage-trial --core "$core" --policy "$policy" --out challenger.sfc
"$cli" rom-check challenger.sfc --stage-trial
```

The command accepts the pinned search result. It releases the cartridge only after the selected core matches the expected hand, gaze, cue history, act, message and catches after each press. The challenger has its own score slots starting at SRAM bytes 48 and 56. The three existing editions and their blind playset stay unchanged.

| What to try | T0 result on Snes9x and Mesen-S |
| --- | --- |
| Previous shortest shared sequence `RYLBYRBYLB` | Clears each original cartridge. The challenger catches it. |
| New shortest shared sequence `RYLARALBRYLYRBYLARALB` | Clears all four in 21 presses with no catches. |
| Challenger alone `AYBRYBLYB` | Clears it in nine presses, the same length as the learned volunteer's own best route. |
| Silk lesson `RALBLARBRALB` | Clears the three challenger acts. Using the bell for the first trick gets caught. |

L and R here mean D-pad left and right. Each letter is a separate press and release. The [search bounds](math.md#searching-for-a-stage-volunteer) exclude simultaneous buttons. The ordinary game still accepts them. The cartridge SHA-256 is `4482fa63e285a13e5a60377c6fe7ab05e3604b609a4bba0283e9999d350ae8a8`.

The CLI repeats its search allowing movement and an action together. With these combined inputs, the shortest shared route grows from six to eleven controller edges, and the challenger alone needs six. The emulator check sends the combined buttons together and verifies state after every edge. This comparison uses the candidate selected on the separate-button task.

Longer shared scripts do not establish a better game. In the host model a uniformly random player finishes cleanly 12.8 percent of the time against this volunteer, compared with 5.95 percent against the learned one. The challenger averages 3.759 catches per random show. It remains a trial pending blind playtesting of the cue, recovery and desire to replay.

### Comparing the volunteers

Run `console-bench --suite stage-policies --core <core>`. To play an authored comparison cartridge, build with `build --target vanishing-act --volunteer attentive --out build/attentive.sfc` or select `distracted` and another output path. The default is `learned`. Each cartridge uses the same input loop, timing, artwork, sound and rules. The 32-byte gaze table supplies the behavioral difference. The attentive volunteer follows either cue. The distracted volunteer follows a bell and holds their gaze through a silk cue.

| Opening trick, followed by a swap at the left table | Learned | Attentive | Distracted |
| --- | --- | --- | --- |
| Raise the left silk once | Caught | Caught | Caught |
| Raise the left silk twice | Reveal | Caught | Caught |
| Raise the right silk | Reveal | Reveal | Caught |
| Ring the right bell | Reveal | Reveal | Reveal |

Each trace begins from reset. The final checkpoint compares the act, gaze, message and miss count. Mesen-S and Snes9x reproduced all twelve outcomes. The one-silk and two-silk histories finish with the same left-hand cue. Only the learned volunteer changes their gaze and the result of the swap. The bell gives every volunteer a common successful route. These directed tests establish behavioral differences. Player preference and the difficulty of a full show still need separate evaluation.

For a blind rehearsal, run the following command with the path to either installed core. Give the player the three lettered cartridges, `play.txt` and `responses.tsv`. The sheet assigns all six play orders across six players. The facilitator keeps `reveal-after-play.tsv`, which records the policy and ROM digest for each letter. All three cartridges have the same on-screen title and controls. Start each show with a fresh save. The sheet asks what the player saw before swapping, whether they could explain and recover from a catch, and whether they would play another show. No player ratings have been collected.

```sh
"$cli" console-bench --suite stage-policies --core "$core" --playset build/rehearsal
```

## Learning the picture format

A dictionary of reusable patches lets a model predict a small visual code. For a stock SNES, the native code can be an 8 by 8 tile with four bitplanes. Each pattern occupies 32 bytes. A tilemap entry can flip a pattern horizontally and vertically. The PPU draws it directly. [Discrete representation learning](https://proceedings.neurips.cc/paper/2017/hash/7a98af17e63a0ac09ce2e96d03992fbc-Abstract.html) · [Learned visual vocabularies](https://compvis.github.io/taming-transformers/) · [SNES tilemap format](https://snes.nesdev.org/wiki/Tilemaps)

```sh
"$cli" picture-codebook --core "$core" --out build/notice-codebook.sfc --capture build/notice-codebook.png
```

The host fits native patterns to the eight stage views and holds out the entire Village Notice Board room. It starts with 16 solid inks. Each additional pattern is the training patch with the largest frequency-weighted remaining pixel error, after accounting for all four orientations. The study compares ink indices in the target palette. It preserves the Notice Board's caption font and game logic. This is an image reconstruction experiment. Training a caption model to produce these codes is a later step.

| Atlas | Correct held-out pixels of 32768 | Exact tiles of 512 |
| --- | ---: | ---: |
| 16 patterns, 512 bytes | 22057 | 66 |
| 32 patterns, 1024 bytes | 22168 | 66 |
| 64 patterns, 2048 bytes | 22643 | 66 |

The 64-pattern dictionary gained 602 correct pixels over solid inks and recovered no additional complete tile. Both independent emulators reproduced every pixel of the resulting approximation. The two scenes assign colors to different palette indices. This motivated a second experiment with palette banks.

Add `--shape-palettes` to keep 16 solid patterns and fit 48 two-ink shapes from the stage. The encoder selects seven ordered color pairs from the target room; this gives it access to the intended colors, which a future text model would need to predict. The PPU applies tile flips and palette-bank selection. It uses the same 2048 pattern bytes and 1024 map bytes as the 64-pattern comparison, with 224 additional bytes of palette storage and startup transfer.

On the same room, the shape-and-palette version reproduced **26230/32768** source pixels and **96/512** complete tiles. Both emulators matched the reconstructed 256 by 128 scene at every pixel. The measured improvement is 3571 pixels and 30 tiles on this room. It supports testing a caption decoder with separate shape and palette outputs. It is still a one-room reconstruction result.

## Check gradients on the stock training shape

With the pinned stock checkpoint in `models/`, run `student-gradient` before changing the trainer. It checks the real five-layer float path and all six next-token losses for the seven IDs `1 410 447 343 269 410 447`. The first three IDs form the prompt. Only the last four targets contribute to the completion objective. The mean loss is 0.88755338 nats. Changing the sixth ID preserves all four earlier target losses exactly.

The independent reference used CPU float64 PyTorch autograd, full-sequence causal attention, grouped key/value heads and the checkpoint's adjacent-pair rotary encoding. It detached a copy of the tied embedding for the output head, differentiated the mean completion loss, then summed both contributions to recover the shared-weight derivative. The Rust check perturbs the shipping float reference by 0.001 on each side of each selected scalar and divides by the actual representable spacing.

| Scalar in the stock checkpoint | Centered difference | Independent derivative |
| --- | ---: | ---: |
| Token 410, channel 15, input only | -0.061307 | -0.061762 |
| Same scalar, output only | 0.660442 | 0.660431 |
| Same scalar, tied | 0.599137 | 0.598670 |
| First layer attention norm, channel 34 | 0.088846 | 0.088887 |
| First layer query, row 47 column 18 | 0.185746 | 0.185136 |
| First layer FFN down projection, row 36 column 66 | 0.849552 | 0.849055 |

The test allows 0.002 absolute gradient error and 0.00003 nats per token. The fixture deliberately uses token 410 twice as input and once as a scored target. Its input and output derivatives have opposite signs, so losing either path is observable. These selected coordinates have measurable gradients on this fixture. Passing the check qualifies this loss and these derivative controls; a full optimizer and training-quality evaluation remain separate. [Rust gradient checks](../tools/tokens4snes-cli/src/student_gradient.rs)

## Train all five stock layers on a local CPU

The Rust trainer differentiates all 260,032 trainable scalars in the stock checkpoint. The input embedding and output classifier share one parameter array. All five layers receive gradients through causal grouped-query attention, RoPE, residuals, RMSNorm and SwiGLU. On the gradient fixture above, the squared gradient norm and one deterministic signed sum for each of the eleven tensor families agree with a separate float64 full-sequence PyTorch backward pass to 0.00000001 absolute. The cartridge format and native integer forward pass stay the same.

Use `student-gradient` first. Then use either eight deliberately small wiring examples or the prepared TinyStories training split. No runtime downloads or host ML libraries are needed.

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" student-train --eight-rows --updates 100 --out build/wiring.bin
prepared=$(sha256sum build/warmup.tsv | cut -d' ' -f1)
"$cli" student-train --warmup build/warmup.tsv --sha256 "$prepared" --updates 100 --pause-after 37 --out build/step37.t4state
"$cli" student-train --warmup build/warmup.tsv --sha256 "$prepared" --updates 100 --resume build/step37.t4state --out build/local-student.bin
trial=$(sha256sum build/local-student.bin | cut -d' ' -f1)
"$cli" console-bench --suite dialogue --model build/local-student.bin --model-sha256 "$trial"
"$cli" console-bench --suite inference --mapping fast --emu --prompt Yes --count 6 --model build/local-student.bin --model-sha256 "$trial"
```

Each update takes one window in file order, averages the shifted target losses, clips the full gradient to L2 norm one, applies SGD at 0.01 and stores float32 parameters. Window boundaries preserve the previous token and never cross between stories. The eight-row fixture scores only the last token. A pause file binds the parent, tokenizer, corpus, schedule, next update and complete parameters. It is published atomically. Cyclic order and a fixed step size require no random-generator state, momentum or scheduler accumulator. Fresh filenames prevent accidentally overwriting a previous experiment.

On the eight wiring examples, mean completion loss fell from 6.934832 to 0.226282 nats in 100 updates. Resuming at update 37 reproduced the uninterrupted 1,056,540-byte checkpoint exactly (`8b4790ee04a35bd5e97f9da0347dd5a6aaa93d2cd025e2af90bed1c20e11e129`). Exact next-token accuracy rose from 2/8 to 8/8. A separate CPU PyTorch implementation produced all 260,032 final float32 weights byte for byte. This is a memorization test.

Using the [prepared 81-story training shard](#prepare-tinystories-warmup-data) with digest `f8e70ac00f71fb7e8022933b6feef745255b297b7993ce66f8264a21063cf054`, the first 100 updates scored 5,821 targets. After a one-update warmup in a separate process, the single-threaded Rust command on an AMD Ryzen 7 7840U took 12.26 seconds (475 scored targets/s) and used 23,092 KiB peak resident memory. The output digest was `358f6ed2e92cae08e969a5f77dba0acf82d67b1456cd7e2035cec88ea1d0daa2`. These are host training measurements with the gradient controls above.

The new weights ran through the normal converter and the stock 512 KiB FastROM. On the prompt `Yes`, both Mesen-S and Snes9x reproduced IDs 432, 383 and 286, all 2,040 retained KV bytes, the layer receipts and all 512 final logits (T1/T2, CRC CE1B). This trial preferred the changed fact in both directions on zero of four dialogue pairs. Keep the shipped parent for gameplay.

Across the 296 complete validation excerpts used by the stock evaluator (139,756 source bytes), the 100-update TinyStories trial scored 0.827736 integer bits/byte against the parent's 0.821187. Its float score was 0.821596; conversion also produced four residual saturations. This trial regressed on ordinary stories and missed the dialogue gate. No trained checkpoint is included in the source release.

### Fine-tune a scene and test changed facts

Use `student-train --scenes <train.tsv> --sha256 <digest> --updates 100 --out <trial.bin>` to experiment with your own original writing. Each row contains a prompt and its completion separated by one tab. The stock tokenizer admits at most 24 prompt IDs including BOS and 12 answer IDs including EOS. The prompt conditions the model; only shifted completion targets contribute to its training loss.

The dialogue bench accepts `--cases <pairs.tsv>`. Each row has five tab-separated fields: a unique case name, two versions of the prompt differing in an important fact, and their two corresponding answers. It reports the fixture digest, integer answer margins, and free greedy continuations. A pair passes only when each prompt favors its own answer. Keep scorecards separate from training examples.

For a controlled run, extract the eight training rows from `test/dialogue/gain-families.tsv` and compare the parent and trial on eight harbor pairs. With 100 full-network updates and 500 completion targets, the trial digest was `c2699a7a7812b857765a4c341a12366cf8439157da7ddc4235accf3a4c357030`. Both models preferred both correct answers on 0/8 pairs. The checkpoint learned the short answer format while often keeping the same answer across a fact change. [Held-out prompts and answers](../test/dialogue/harbor-facts.tsv)

```sh
awk -F '	' '$1 == "train" {print $3 "\t" $4}' test/dialogue/gain-families.tsv > build/scene-train.tsv
digest=$(sha256sum build/scene-train.tsv | cut -d' ' -f1)
"$cli" student-train --scenes build/scene-train.tsv --sha256 "$digest" --updates 100 --out build/scene-trial.bin
"$cli" console-bench --suite dialogue --cases test/dialogue/harbor-facts.tsv
trial=$(sha256sum build/scene-trial.bin | cut -d' ' -f1)
"$cli" console-bench --suite dialogue --cases test/dialogue/harbor-facts.tsv --model build/scene-trial.bin --model-sha256 "$trial"
```
