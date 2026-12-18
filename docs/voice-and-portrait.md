# A speaking portrait for a stock cartridge

Cape Orion already generates a line, prints it and plays a tuning cue concurrently with inference. The next experiment is to make the receiver operator speak the words and turn their mouth toward the microphone. Start with the actual decoded line "loud noise." It has a sustained vowel, a stop, a nasal, a diphthong and a final hiss. A hard-coded recording of this line is a useful listening control. Success on another sentence assembled from the same units is the first evidence of synthesis. The live receiver plays cues. Voice Workshop accepts controller-entered English words, and a Japanese listening cartridge compares two timing policies on the same original sound units. [Receiver verification](verification.md#native-stereo-controller-diagnostic) · [Speech issue](https://github.com/pueo-labs/tokens4snes/issues/8)

## What the model should predict

On the 65816, buffer decoded text through a word boundary. The project's subword tokens can divide a sound or span several sounds. Normalize abbreviations and numbers, consult a compact pronunciation dictionary, then apply a bounded spelling fallback to an unfamiliar word. Record which path produced each pronunciation. Keep the original caption and its token IDs for display, saves and replay. Japanese needs its own reading and duration rules, including long vowels and geminate consonants. The English pilot covers English only. Separating pronunciation, length and pitch is an established design in compact speech synthesis. [eSpeak NG](https://github.com/espeak-ng/espeak-ng)

Train a small integer decision tree offline in Rust to select duration, a few pitch targets and a recorded unit variant from the current sound, its neighbors, stress and phrase position. Compare it with a fixed-duration table and a hand-authored prosody rule on identical phonemes. Train from aligned examples of an original consenting performer or another specifically documented source. Split by utterance before fitting, and reserve words, transitions and a speaking style for evaluation. Forced alignments need spot checks at stops and fricatives. Archive the input hashes, split, tree size, duration errors and exact emitted commands. The SNES executes the small tree once per sound; its DSP plays the waveform. Classical diphone synthesis preserves transitions between adjacent sounds. A full neural waveform generator is a different compute budget: the original LPCNet paper reported a workload under 3 GFLOPS. Neither result measures a SNES implementation. [Festival diphone design](https://www.cstr.ed.ac.uk/projects/festival/manual/festival_21.html) · [ARCTIC data and forced alignment](https://www.isca-archive.org/interspeech_2005/black05_interspeech.pdf) · [LPCNet paper](https://arxiv.org/abs/1810.11846)

Start with independently authored or recorded BRR units for consonant releases and vowel attacks, plus loopable vowel bodies. Let pitch and envelope vary across a vowel. Spend extra ROM on joins that listeners actually confuse. Compare a one-voice hard join against a two-voice overlap at the same sample budget; overlapping stops can make them harder to hear. A formant voice synthesized on the host is a useful low-storage control. DSP pitch shifts every spectral feature in a sample together, so large shifts can distort vowels. Keep pitch excursions modest and compare alternate units. [BRR format](https://snes.nesdev.org/wiki/BRR_samples) · [DSP pitch and envelopes](https://snes.nesdev.org/wiki/S-DSP_registers)

### A learned timing model on the cartridge

> [!NOTE]
> **Dec 2026 JSUT retirement decision:** per [docs/models/japanese-support.md](models/japanese-support.md), JSUT (non-commercial license) is retired for all active and future shipped timing tables. The historical BASIC5000 measurements below are retained strictly as an archival record. Active Japanese mora/accent and JSUT-free 128-byte timing verification runs under `speech-ja-check` (`src/bench_speech_ja.s`, `tools/tokens4snes-cli/src/speech_ja.rs`), which rejects JSUT/JVS/JSSS/ReazonSpeech fail-closed and accepts only permitted sources (Kokoro Public Domain, Common Voice JA CC0, ITA Unlicense, or owned fixtures). Compact `<= 16 KiB` English lexicon/CART-LTS/duration synthesis and `<= 4 KiB` ARAM concurrent Option A formant-wave playback are verified by `speech-fe-check` and `signal-voice-check` (see [verification receipts](verification.md#compact-english-speech-front-end-77)).

The Japanese pilot learns the duration of a sound in 64 Hz SPC700 timer ticks. It reads the BASIC5000 HTS labels from JSUT, excludes silence and pause intervals from the score, and holds out every fifth numbered utterance before fitting. Starting from the supplied phone identities and the following pause or silence marker, it compares three predictors. Each training median is rounded to a playable integer tick between 1 and 255. A missing context backs off to the median for that phone, then to the overall median. The fitted table has 64 phone slots and two contexts per slot. The lookup takes 128 bytes. The host's spelling-to-phone front end would have to supply the same features in a complete synthesizer. [JSUT annotations, revision and attribution](https://github.com/sarulab-speech/jsut-label/tree/1978271ca6212e1ea742da8f149160f5679e8971) · [Corpus terms](https://github.com/sarulab-speech/jsut-label/blob/1978271ca6212e1ea742da8f149160f5679e8971/LICENCE.txt)

| Predictor | Mean absolute duration error on 59853 held-out phones |
| --- | ---: |
| One learned duration for all sounds | 23.850 ms |
| One duration for each phone | 19.987 ms |
| Phone plus a following pause or silence | 18.743 ms |

There were 237967 training sounds in 4000 utterances, 1000 held-out utterances and 36 observed phone classes. All held-out classes occurred in training. The best table reduced absolute error by 5.107 ms per sound versus the constant control on this corpus. It uses phrase-edge information from the annotation. This is duration prediction for known phones from one corpus; it has not established text pronunciation, transfer to another voice, English timing or perceived speech quality.

Supply the pinned repository's `labels/basic5000` directory to `voice-duration --labels <dir> --core <libretro.so>`. Mesen-S and Snes9x each executed the classifier on the first 256 held-out events and matched every predicted duration. Table SHA256 was `5bd5aa0bdf39ca9c5042b42e79c062c9f8d5450d629e89236b0cf5a2dba5e0b4`; diagnostic ROM SHA256 was `c90b4aad12dedf25e24d3aa41a9b75e6de975d048ed299630a303746cf79bb8d`. Only local labels are needed. This diagnostic returns durations in WRAM. The one-shot playback study below exercises the sound hardware separately.

## What fits

The current station driver uploads 281 bytes to audio RAM. The SPC700 and DSP share 65536 bytes for program, working memory, sample directory, BRR and any echo buffer. A BRR block stores sixteen samples in nine bytes. One second at 8000, 12000 or 16000 samples per second therefore costs 4500, 6750 or 9000 bytes before a terminator. As an **illustrative inventory**, 32 attacks of 60 ms each at 8 kHz use 8640 bytes of payload. A further 128 transitions of 40 ms each cost 23040 bytes. At four bytes per directory entry and one extra nine-byte block per entry, the combined estimate is 33760 bytes before the driver, loops, queue or echo. That already exceeds one 32 KiB LoROM window. Try the attacks first; price a selected transition individually before adding it. Report ROM and audio RAM separately. Code, echo and graphics do not all occupy the same memory. [APU architecture](https://k0b3n4irb.github.io/opensnes/hardware_apu.html) · [Current audio layout](verification.md#native-stereo-controller-diagnostic)

### Measurements on recorded speech

The offline Rust command `voice-study --pcm <mono.s16le> --rate <8000|12000|16000>` encodes native filter-zero BRR blocks. It chooses the scale with the least squared error for each block, zero pads the final block and appends a silent END block. It reports input and encoded SHA256, payload bytes and same-rate signal-to-quantization-noise ratio. This measures an independently decodable baseline before interpolation, envelopes and mixing. It does not measure intelligibility or losses from resampling.

Three FLAC previews from the LibriSpeech clean test split came from speaker 6930, chapter 75918. They were used for measurement only. The source is the OpenSLR LibriSpeech ASR corpus (CC BY 4.0), distributed on Hugging Face. All three are from one speaker and chapter. They cannot establish voice quality across speakers or languages. [Corpus and license](https://www.openslr.org/12) · [Dataset revision](https://huggingface.co/datasets/openslr/librispeech_asr/tree/71cacbfb7e2354c4226d01e70d77d5fca3d04ba1)

| Utterance suffix | Duration | 8 kHz bytes / dB | 12 kHz bytes / dB | 16 kHz bytes / dB |
| --- | ---: | ---: | ---: | ---: |
| 0000 | 3.505 s | 15786 / 20.12 | 23670 / 20.51 | 31554 / 20.66 |
| 0001 | 14.225 s | 64026 / 19.94 | 96030 / 20.29 | 128034 / 20.47 |
| 0002 | 5.025 s | 22626 / 19.77 | 33930 / 20.13 | 45234 / 20.30 |

The longest clip leaves only 1510 bytes of audio RAM at 8 kHz if loaded entire. Reusable units or streaming are worth testing even for short game dialogue. The higher-rate column compares each clip to its own higher-rate input. It cannot tell us whether listeners prefer 8 or 16 kHz. Include fricatives and word-final stops in that test.

For reproduction, get items 6930-75918-0000 through 0002. The three preview SHA256 values in order were `9ce35224156f071ab58eb7feb8a5ceae600f6f9f353da2a6cbf797b6b1ac8a23`, `3dfad7eb0793eddd5040d04f1f2f3046ceeee39e0ec461794856a350e1bd728e` and `74ecfd628f49dca71995972c075fcc9904df804d49a4eb5b11fb712b3584f789`. For this experiment FFmpeg n9.1 converted each preview using `ffmpeg -i clip.flac -ac 1 -ar 8000 -f s16le clip.pcm`, repeated for the other two rates. The CLI itself reads bounded local PCM and uses no external audio library.

### Preventing a full-scale interpolation pop

Three adjacent decoded samples at -32,768 can wrap to a positive output during S-DSP Gaussian interpolation. The Snes9x DSP implementation narrows the sum of its first three weighted samples to signed 16 bits before adding the fourth. BRR block boundaries do not reset the interpolation history. [SNESdev BRR samples](https://snes.nesdev.org/wiki/BRR_samples#Gaussian_Interpolation) · [Snes9x DSP implementation at the CI revision](https://github.com/snes9xgit/snes9x/blob/921f9f7b83660eb44ad263022a57a4a029057c37/apu/bapu/dsp/SPC_DSP.cpp)

After choosing the filter-zero block scales, the encoder checks the whole sample, including the return to the beginning for looped units. In each offending triple it moves the sample nearest -28,672 up one nibble. A tie goes to the latest sample. The SNR includes the quantization error of the adjusted PCM level. The three pinned recordings above, at all three rates, retained their exact BRR bytes. The signal-voice and Voice Workshop cartridges retained their original SHA256 values.

Run `console-bench --suite voice --core <libretro.so>` to measure this effect in the emulator's captured output. The automated comparison plays the original and repaired encodings of one second at 8 kHz. On a -24,576 plateau, samples 14 through 16 of every 64-sample period drop to -32,768. All 125 triples cross a BRR boundary. The original encodes these levels with zero error. The guarded encoding changes 125 samples, occupies the same 4,509 bytes including END and measures 33.78 dB against the original PCM.

| Native stereo capture, same interior window | Original maximum in each channel | Guarded maximum in each channel | Samples above +1,000 per channel, original / guarded |
| --- | ---: | ---: | ---: |
| Snes9x | +11,514 | -8,640 | 83 / 0 |
| Mesen-S | -8,235 | -8,235 | 0 / 0 |

The native gate requires both repaired channels to stay below -1,000 throughout that interior window. Snes9x reproduced the polarity reversal. The tested Mesen-S configuration did not exhibit it. The ordinary four-part amplitude control still has its original 22.91 dB SNR and 0.997 envelope correlation in both emulators. These are objective PCM measurements; intelligibility and a physical console audition remain separate.

### Recorded speech through the cartridge

Add `--core <libretro.so> --capture build/speech-control.wav` for an 8 kHz input up to five seconds. The 65816 uploads a complete SPC700 program, DSP directory and BRR sample to audio RAM. A scripted A press plays the one-shot on voice zero; the driver acknowledges it. The capture is the emulator's stereo output. The host checks silence before and after the clip and reports both peaks.

Utterance 0000 used 16064 uploaded bytes including program, directory and padding. Mesen-S and Snes9x ran identical ROM `7b2b94c3e3fe42d38ca619f98058fbf5c923b308d3d6fd7aab0c78a1ecf2d314`. Both emitted stereo speech-length signals; peak magnitude was 2993 in Mesen-S and 2418 in Snes9x. The left-channel RMS envelope followed the source with Pearson correlation 0.994 and 0.949 respectively. The CLI compares complete 50 ms windows (70 here) and searches approximately 1 ms steps near the recorded controller edge. CI uses an original four-part amplitude pattern and rejects correlation below 0.90. Its measured correlation was 0.997 on both cores. This measures broad timing and energy. It establishes the recorded-speech playback control. The next experiment measures composition and mouth timing, while pronunciation and perceptual quality need additional evidence.

### Two orders from three shared sound units

`build --target signal-voice` produces the stock 32 KiB LoROM at `build/signal-voice.sfc` using the assembler and Rust CLI. To verify the same cartridge and capture its stereo output, run `voice-compose --core <libretro.so> --capture build/voice-ma-moo.wav`. On a controller, A selects M-AH followed by M-OO, X reverses the two syllables, and B stops playback. The 65816 sends one command per button edge. The SPC700 reads the selected unit list and keys voice zero using its 64 Hz timer. Each nasal lasts 10 ticks and each vowel lasts 18. The current diagnostic displays an original field recorder operator. Add `--screenshot build/voice-portrait.png` to save the native 256 by 224 frame during the first AH-like unit.

The uploaded bank is 400 bytes including driver, directory, lists and padding. Its three original 8 kHz, 64-sample periodic waveforms occupy 108 BRR bytes in total. The nasal emphasizes the 125 Hz fundamental. The AH-like and OO-like units emphasize 750 and 375 Hz respectively. Both orders point to the same three samples. These are fixed synthetic units and fixed durations. The Japanese listening cartridge below fits durations to a separate Japanese phone inventory. [SPC700 instruction reference](https://snes.nesdev.org/wiki/SPC-700_instruction_set)

Mesen-S and Snes9x ran portrait ROM `6c2ad1917463e74b5ef6013910d3c4e7f8385dd383485e70958960b69164d045`. In each channel, each scheduled unit's target band had at least twice the amplitude of either competing band within the measured window. Both orders played to completion. A third play was interrupted during its first vowel and stayed silent for the remaining word positions. Negative controls reject a wrong expected vowel and a muted channel. The next listening test is blinded identification against an original recorded reference and a deliberately swapped word. Voice Workshop below adds word input and a plosive. Concurrent playback with the model remains open.

![Cape Orion field recorder operator speaking during the first vowel](previews/voice-portrait.png)

The SPC700 writes the unit ID to port 2 immediately after it keys voice zero. On natural completion or cancellation it publishes the idle value after key-off. At VBlank the 65816 reads that port and updates two adjacent tilemap cells when the pose changes. The 16 by 8 mouth has four shapes: pressed lips for M, wide AH, rounded OO and relaxed idle. Each update writes four bytes of tilemap data. The tile patterns stay resident.

Each emulator captured stereo PCM and video from the same run. The test checked the full mouth silhouette at 13 checkpoints across both word orders, natural completion and interrupted playback. On both cores the first nasal crossed the stereo silence threshold on frame 61 and appeared on screen on frame 62. On cancellation the first wholly silent stereo frame and first relaxed mouth were both frame 239. The threshold was a peak magnitude of 32 PCM counts in each channel. These are emulator frame boundaries. Listener identification and physical display or speaker latency remain unmeasured.

## Voice Workshop

![The field recorder speaking the typed phrase SOUP MOO](previews/voice-workshop.png)

Build `build --target voice-workshop` for the 32 KiB stock LoROM at `build/voice-workshop.sfc`. It starts with **SOUP**. Press X to hear it or Start to clear it. Left and Right step through A to Z and a space. Up and Down move five places. A adds the selected character, Y erases the last one, and B stops speech. The editor holds 20 characters and keeps the caption visible during playback. The plate under the portrait lists the letters it can sound. Row 24 shows PICK, the selected character and a status: READY, SPEAKING, UNKNOWN LETTER or TEXT FULL once the editor holds 20 characters. The typed text is on row 26, with a blank row between.

The 65816 scans the actual input. At whole-word boundaries, **SOUP** selects S, OO, P and **SOME** selects S, AH, M. Other spellings use a small original rule set. `OO` consumes two letters for one vowel. M, A, U, P and S each select one sound. A space adds a brief rest. An unsupported letter also adds a rest and the screen reports **UNKNOWN LETTER**. For example, MOO and PAP both work without dictionary entries. SOUPA uses the ordinary spelling rules because the letters SOUP are embedded inside the longer word. The queue holds at most 20 events because every rule consumes at least one input character per event it emits. A dictionary with a spelling fallback is a well-established design for compact pronunciation. [eSpeak NG translation files](https://github.com/espeak-ng/espeak-ng/blob/master/docs/dictionary.md#translation-files)

The workshop reuses the portrait cartridge's three voiced BRR units. Its S-like sound loops a 256-sample high-pass noise waveform. Its P-like sound uses 160 silent samples, a 192-sample decaying burst and 16 silent samples before END. At the 8 kHz source rate that gives a 20 ms closure and a 24 ms release. The five samples occupy 459 BRR bytes. The complete SPC program, directory, timer durations, samples and padding occupy 752 audio RAM bytes. The SPC700 starts one sound per mailbox event and releases it on its own timer. The 65816 waits for acknowledgment and idle before sending the next event. The three-row editor HUD, rows 24 to 26, needs one 192-byte VBlank DMA transfer when it changes. The portrait separately tracks the DSP driver's sound-state port.

Run `voice-pronounce --core <libretro.so> --capture build/workshop.wav --screenshot build/workshop.png` to reproduce the typed **SOUP MOO** capture. Snes9x and Mesen-S ran ROM SHA256 `f7675787956e9c4f0865eaba1655ec38c3f4e07ea5ff17c2e1146c29917f2de7`. The controller replay also types and edits SOME PAP Z, tests the dictionary boundary in SOUPA, submits an isolated P, fills the editor past its limit and cancels the opening word during its hiss. It reads the printed caption, the PICK row with its status, including TEXT FULL at the limit, and the blank row between them, compares queued sounds with the expected pronunciation and checks stereo PCM for vowel bands, sustained frication, a bounded release and silence. On the isolated P, the first stereo sample above 100 PCM counts occurred 20.4 ms after the sampled pad frame on Snes9x and 20.3 ms on Mesen-S. The Snes9x screenshot above has SHA256 `2f2af7a32125eca77cf1d326ab3742cbc6ca9e86afce9d43b608e5df08a9e6fa`.

These five sounds are a synthetic English pilot. The vowels approximate broad categories and the workshop has no stress, coarticulation or learned prosody. The checks establish that a typed spelling produced the scheduled sounds in both channels. Blinded human transcription, free-running receiver text and general Japanese text pronunciation remain open.

### Listen without the captions

The English workshop can produce six numbered, three-second stereo WAVs. A controller types four short phrases into the cartridge. Two use the same words in opposite orders. Two differ in the first word. Two clips reappear verbatim to check whether a listener gives the same transcription twice. The five sound units and their timing are the ones used in ordinary play. Each file starts just before the speak command and ends in silence, with menu time and captions removed.

```sh
"$cli" voice-pronounce --core "$core" --auditions build/voice-listening
```

Rotate `--audition-order 1` through `4` across listeners in successive groups of four. The default is the original order 1. Use a fresh directory for each order. Give the listener only the six clips and a copy of `responses.tsv`. Keep the reveal file private until all six responses are recorded. Preserve the header, filenames and row order. Enter a question mark for an unclear word.

```sh
"$cli" voice-score --kit build/voice-listening --responses listener.tsv
```

The scorer checks the reveal against the WAV digests and repeat placement, folds ASCII case and splits on whitespace. It reports exact phrase and first and second word hits on the four first hearings. Missing words and question marks count against those denominators. Repeat agreement is separate and excludes responses containing a question mark. Each report describes one ballot. Both emulators produced order 3 kits. The scorer tests use synthetic answers. Human transcription and a natural voice comparison remain open. [Hear the Snes9x recording](audio/workshop-moo-pap.wav)

## Japanese timing listening cartridge

![Choosing the phrase-edge timing for the Japanese reading sama](previews/kana-timing.png)

Use Left and Right to choose あさ (asa, morning), さま (sama, an honorific), or まま (mama, as is). A plays the selected reading with one learned duration per phone. X plays the same reading with a separately learned duration for a phrase-final vowel. B stops. The kana, transliteration and gloss stay on screen while the recorder speaks. The status row reads PLAYING PHONE ONLY or PLAYING PHRASE EDGE while the reading sounds and returns to READY when the SPC700 publishes idle after the last phone or a stop. The comparison changes timing alone. Both buttons use the same original synthetic BRR samples, pitch, volume, phoneme order and portrait.

The host fits durations only from Japanese contexts the three readings use. It includes /m/ or /s/ before /a/, and /a/ before /m/, /s/, a pause or the end of the utterance. With the pinned BASIC5000 labels, 11,058 training phones and 2,723 held-out phones meet those criteria. The 4,000/1,000 utterance split is the same as the broader duration study above. In order of /m/ before /a/, internal /a/, /s/ before /a/, and final /a/, the training counts were 1,964, 2,969, 1,900 and 4,225. Held-out counts were 502, 721, 495 and 1,005. Each estimate is a training median rounded to a legal 64 Hz timer tick.

| Policy | Held-out mean absolute duration error |
| --- | ---: |
| One fitted duration for every sound | 29.194 ms |
| One fitted duration for each phone (A button) | 28.088 ms |
| Per-phone baseline with a fixed 1.5x phrase-final vowel, rounded up | 21.676 ms |
| Fitted internal and phrase-final vowel durations (X button) | 18.913 ms |

The phone-only table is `5, 4, 6, 4` ticks. The phrase-edge table is `5, 3, 6, 7` ticks. The SPC700 reads these eight bytes as it starts each phone and advances on its own timer. Its step acknowledgment carries the sample ID and duration back to the 65816. The complete upload uses 544 audio RAM bytes, including 216 bytes for the three BRR units. The held-out errors measure duration against automatic alignments. The corpus supplies manual phonetic/prosodic information and Julius-estimated timestamps, as described by the annotators. Listener transcription, pitch accent, long vowels, gemination and reading arbitrary Japanese text remain open. [JSUT label design and contributor credits](https://github.com/sarulab-speech/jsut-label/tree/1978271ca6212e1ea742da8f149160f5679e8971) · [Underlying sources and license terms](https://github.com/sarulab-speech/jsut-label/blob/1978271ca6212e1ea742da8f149160f5679e8971/LICENCE.txt)

Build the playable ROM from local labels or verify both timing policies in an emulator. The optional WAV plays SAMA first with per-phone timing and then with phrase-edge timing. CI supplies a separate synthetic duration table through `--fixture`.

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" voice-duration --listen --labels "$labels" --out build/kana-timing.sfc
"$cli" voice-duration --listen --labels "$labels" --core "$core" --capture build/kana-comparison.wav
"$cli" voice-duration --listen --fixture --core "$core" --screenshot build/kana-timing.png
```

Mesen-S and Snes9x both ran the fitted 32 KiB LoROM `88a4083f84898b8bbc9c783c6ae3a74fcae62e5da8e0b41066b30c118b103be0` and fixture ROM `4b4ea857a6d03b5f12c812b9065dae29b9248a8b206c994982a71df8bf6b497b`. The replay checked all six reading/policy combinations, including kana pixels, the PLAYING status six fields after the press, the return to READY after the last phone, native sound IDs, timer values, voiced and noise bands in both channels, and return to silence after cancellation. In both cores the measured active stereo spans were 212.7/243.9 ms for ASA, 290.6/321.9 ms for SAMA and 275.2/306.4 ms for MAMA, with phone-only/phrase-edge timing respectively. An active span runs from the first to the last sample exceeding 32 PCM counts in the measured channel. It excludes key-on and release time below that threshold. The Snes9x screenshot above has SHA256 `4b65686c7d6713595ae6d24e8ddcfddea5c1d89a7d3baa1b375a51ddb3a78005`. After each reading ends, both the fitted and fixture cartridges show its kana, caption and READY status.

For comparison of independently fitted runs, the CLI hashes each retained event as its one-byte context ID followed by its four-byte little-endian duration in 100 ns units. The training event stream has SHA256 `712198cf25ff60ef92051b7da94755d127b083b5985c972bc3d019363b6bf525`. The held-out stream has SHA256 `3b367357a91026a2d1f1aba05c11036de0577e6f6fa92ba5442e16d3ff36442f`.

## Make the graphics part of the performance

Give each sound event a unit, duration, pitch target and mouth pose. An initial four-byte event format gives a 16-entry queue a 64-byte payload, plus queue state. Upload ahead using the existing APU handshake. Have the SPC700 report the event it has started. The 65816 can publish the corresponding mouth tiles at VBlank even if the next model token takes seconds. A missed display update should jump to the current pose. Define explicit stop, flush and silence on cancellation; avoid leaving a held vowel sounding. On underflow close the mouth, release the DSP voice, retain the caption and accept the pad. Record high-water, stalls, missed display events and the longest interval without a transfer while inference runs.

A possible expansion to six original mouth poses at 16 by 16 pixels would cost 768 pattern bytes in 4bpp. Keep them resident alongside a drawn portrait. Changing the mouth in a background tilemap requires four 16-bit entries, eight payload bytes before DMA setup. Use closed lips before a lip closure, make stressed vowels readable, and avoid flapping between visually indistinguishable consonants. Blinks, gaze and posture can follow slower scene cues. Rhubarb is a precedent for readable animation from a small set of mouth shapes. Here the console already owns the event times, so it can animate without recognizing playback audio. [Rhubarb Lip Sync](https://github.com/DanielSWolf/rhubarb-lip-sync) · [SNES tilemaps](https://snes.nesdev.org/wiki/Tilemaps)

For **free-text pictures**, train a separate visual decoder to choose shape, flip and palette per tile. A 24 by 24 subject needs nine native tiles. Teach composition with paired prompts that move one object, change a local color or change the light while keeping the shape. Hold out entire subjects and compare with nearest-picture retrieval, a fixed palette and solid tiles at equal storage. The existing two-ink tile experiment reconstructs an unseen room using its target colors; the prompt model has yet to predict that room. For a speaking portrait, begin with a stable original face so a bad picture cannot hide a sync error. Later, a generated portrait can reserve a mouth anchor and compatible palette entries. [Measured cartridge experiments](model-lab.md#learning-the-picture-format) · [Discrete visual vocabularies](https://compvis.github.io/taming-transformers/)

A first caption-to-tile student can be small enough to inspect. Pool a caption once into 16 integer features. At each of nine positions, add learned position and left/top-neighbor embeddings. Score 64 shapes, four orientations and eight palette choices as three separate linear outputs. That costs 76 scores x 16 features x nine positions, or 10944 byte products for the output heads. A shared 1216-byte int8 head, 2048 pattern bytes, an 18-byte map and a 768-byte optional mouth atlas are four separate budget lines. These are proposed dimensions; biases, embeddings, feature extraction, code and scratch add to the total. A full 32 by 28 screen would require 1089536 such products. First learn a coarse composition, reuse background shapes and refine high-detail regions while the player can still move the cursor. Test whether prompts such as "bird left of lamp" and "lamp left of bird" reverse only the intended layout. Compare against a retrieval collage given the same tile budget.

The image and sound experiments can ship on separate cartridges. One precedent for an image-specific representation is predicting discrete image codes from text. SoundStream instead trains discrete codes for reconstructing audio. For this project the two fair first comparisons are recognizable subjects per tile budget and intelligible syllables per BRR byte. Freeze the native drawing or playback rules, then compare a trained predictor with a same-budget lookup using the same held-out inputs. Neither experiment needs the reference implementations as runtime dependencies. [Text-conditioned discrete image tokens](https://proceedings.mlr.press/v139/ramesh21a.html) and [SoundStream](https://arxiv.org/abs/2107.03312).

## Cartridge acceptance waves

1. **Audible control.** Render two independently entered words that share units in a stock diagnostic, and join them in both orders. Record actual stereo output and mouth poses in both cores. Check silence, plosive release, loop exit and immediate cancel. Keep a complete recorded line as the upper listening control.
2. **Learned prosody.** Fit the integer selector and compare on disjoint utterances against the fixed and authored controls. Report duration error, phoneme errors for unknown words, memory, and blinded transcription of confusable word pairs with the screen hidden. Test mouth timing separately with sound muted. Continue emulator work while subjective evaluation is pending.
3. **Live radio.** Feed consecutive decoded words during a real eight-token Cape Orion replay. Verify identical captions and T1/T2 with voice off and on. Measure first audible word, maximum queue starvation, cancellation, display skew and retained music voices. Use audio-correlated video frames for sync. A timer tick or mailbox acknowledgment alone does not prove a sound was heard.
