# Add a bounded story job to a SNES game

The stock kit separates a game's decisions from the work that produces text. A game supplies a prompt descriptor and a backend. The 65816 controller admits one job, limits its output and makes each fragment available once. The Village Notice Board ships with an authored backend and can also build a stock model cartridge. Cape Orion uses the same calls with the stock transformer backend and a DMA text row. [Runtime include](../src/story_runtime.inc) · [Notice Board source](../examples/notice_board/notice.s) · [Live radio replay](verification.md#streaming-the-radio-line-during-play)

## Place the controller

Define `RT_FRAGMENT_CAP` in bytes before including `story_runtime.inc` in your code bank. Supply a same-bank routine named `rt_advance`. Call the public routines with JSR in native mode with 16-bit A, X and Y. Select an aligned direct page in low WRAM and reserve its first 28 bytes. The Notice Board sets D to $1200, reserves 28 bytes at $1100 for the fragment and places its game variables at D+$40 and above. Use absolute addressing for hardware registers when D is relocated.

If the game and kit occupy different program banks, define `RT_LONG_CALLS = 1` before the include. Call `rt_init_long`, `rt_begin_job_long`, `rt_step_long`, `rt_get_fragment_long` and `rt_cancel_long` with JSL. Put the controller and its `rt_advance` backend in the same LoROM bank. The five optional entries use 20 bytes in total. They preserve the same arguments, carry and return values, and leave the caller's data bank in place.

The 64 KiB lifecycle cartridge runs the caller in bank $00, the kit in bank $01, and the same eight cases with D=$1200. The backend records its live program bank alongside the case results. Snes9x and Mesen-S reproduced the cases and read $01 on ROM `bfcccc839c9a1763ed6f21920cea098c3399d8051b31cbd23b4ecc23da2fb9f6`. The two single-bank versions remain available for the Rust 65816 core. [Linker map](../cfg/lifecycle64.cfg) · [Test caller and backend](../src/bench_lifecycle.s)

| Call | Game action | Result |
| --- | --- | --- |
| `rt_init` | Pass 1 in A after the backend is ready. | State becomes READY. Another value puts it in ERROR. |
| `rt_begin_job` | Set the word fields `RT_PROMPT_ADDR`, `RT_PROMPT_BANK`, `RT_PROMPT_LEN` and `RT_OUTPUT_LIMIT`. | Carry clear admits the job and snapshots the descriptor. Save `RT_EPOCH`. Carry set returns the refusal code in A and `RT_LAST_ERROR`. |
| `rt_step` | Call from the main loop when the backend may advance. | Returns the state. An unread fragment prevents further work. |
| `rt_get_fragment` | Pass the epoch of the job you want to read. | Returns its byte count once. A stale epoch, cancellation or already-consumed fragment returns zero. |
| `rt_cancel` | Call when the player leaves a job or the scene changes. | A busy, fragment-ready or completed job becomes CANCELLED and releases its queued fragment. |

Prompt length and output limit must both be positive and their sum must fit 256 positions. A bank must fit eight bits. Refusals are 1 for unavailable, 2 for busy or unread output, 3 for an invalid descriptor and 4 for a full context. The epoch runs from 1 through 255 and wraps to 1. Discard saved request handles when leaving a scene or reinitializing the kit. The runtime copies the descriptor. Keep the referenced prompt bytes stable for the life of the job.

## Supply one step

`rt_advance` can read the admitted 24-bit pointer using `[RT_ACTIVE_ADDR],Y`. Write at most `RT_FRAGMENT_CAP` bytes to a buffer owned by the consumer. Return the byte count in A and set carry on the final step. An accepted step counts toward the output limit even if it produces zero display bytes. The controller rejects a reported oversize result. The writer itself must bound stores before they reach the buffer.

For a multi-layer backend, let NMI request cancellation through `RT_CANCEL_REQ` and poll it between bounded computation steps. Keep the regular controller calls in the main loop. When the backend returns, the controller checks cancellation before accepting its byte count or final flag. Consume or copy a fragment before issuing the next step. A deferred DMA needs a stable source until its VBlank transfer completes.

In the Notice Board, reading a posting returns a bounded caption. The game checks an authored evidence ID before setting a clue bit. Returning the kettle requires both clues. To change a fact and replay both the ordinary route and an unknown posting, follow the [editable cartridge recipe](game-maker.md).

## Play a live Notice Board rumor

Build the 512 KiB FastROM cartridge with `build --target notice-board --model-on` using the pinned stock checkpoint and vocabulary. The default build and fresh game-maker scaffold give the complete authored story in 32 KiB. The optional cartridge also lets a player return the kettle immediately by reading each posting with A.

Read the return posting to meet Mira, read either the lost kettle or evening lamp posting, and press X on that clue. The room stays visible while the model runs. B folds the rumor during generation, including after the first word. A reopens the selected authored posting. Both sources are necessary to ask. X on the return posting itself asks the player to pick the kettle or lamp posting. The footer reads LEFT RIGHT, X RUMOR and B FOLD. Only reading verified postings changes evidence or permits the kettle's return.

The two source pairs select editable summaries. The default prompts are `Mira and the kettle` and `Mira and the lamp`. The five-layer model picks a speaker (I or WE) from the classifier logits, feeds that token back, then picks a verb (SAW or HAD). The board supplies the evidence-specific ending of the sentence. The backend publishes one four-byte ABI fragment containing the two token IDs. During inference the B edge is latched at VBlank and observed at a matrix row boundary. A cancelled job discards both IDs and the fragment before the board resumes. [Native backend](../examples/notice_board/rumor.inc) · [Editable prompt and token budget](game-maker.md#edit-the-model-context-of-a-posting)

Run `notice-check --model-on --core <libretro.so>` to replay both source pairs, compare all five layers' KV records and final 512 logits with the independent Rust integer reference, and check that the visible words match the predictions. The same check exercises a planted bogus lamp ID, an authored-only return, early cancellation and cancellation after the first prediction. `--fixture-model` runs these checks using generated weights on a host without a checkpoint.

On the pinned stock ROM `f7df0e38c37ba6d03b62e25ec86fd3d12c5cb3ccab1573a64f1994bf2956ac72`, Mesen-S and Snes9x both yielded WE HAD (IDs 382, 381) for both sources. The measured source-to-source comparison started each X request on input frame 92 and observed completed fragments at emulator frames 6425 and 5788, with token, KV and logit parity on both cores. Swapping the kettle for the lamp changed the speaker candidate scores from 1176/5159 to 616/4987 and the verb scores from 1965/2972 to 1612/2619. The synthetic control yielded WE SAW for the kettle and WE HAD for the lamp. The screenshot shows the pinned cartridge on Snes9x.

![Notice Board showing the live kettle rumor](previews/notice-rumor.png)

## Follow a live radio token

Cape Orion reserves 28 bytes at D=$0300 for the controller. On X it admits the cartridge prompt and its output limit, then saves the job epoch. The prompt is an immutable sequence of 16-bit tokenizer IDs paired at build time with the resident KV prefix. The first backend call reads the last prompt ID through the admitted bank and address, restores the prefix and runs the five layers. Subsequent calls resume the model at its next position. Each returns a single two-byte ID. The voice-stamp route uses greedy decoding and the service pulses sample from the strongest two logits. An all-space token still counts against the output limit.

The same controller route can compare a cold prefill against restoring the ROM prefix. With T1/T2 parity on both independent emulators, the fixed scene cut the wait from the accepted request to the first visible fragment from 3,016 to 592 fields. [Cold and restored prefix replay](verification.md#what-a-scene-prefix-saves-during-actual-play)

The game consumes each ID with the saved epoch. It decodes the token into a 23-tile text buffer, then transfers the 56-byte labeled row on DMA channel one during VBlank. NMI can latch a B or filing edge during a matrix. The kernel checks at row boundaries. Cancellation discards unread output and clears the displayed text. The scene owns the clue, ending and SRAM throughout. [Live backend](../src/midnight_live.inc) · [Controller replay](verification.md#live-model-through-the-game-kit)

## Verify your integration

Run these from the repository root after building the Rust CLI. Substitute an installed core path if needed.

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
core=/usr/lib/libretro/snes9x_libretro.so
"$cli" lifecycle
"$cli" lifecycle --core "$core"
"$cli" notice-check --core "$core"
```

The first two commands read the same eight ABI cases at D=$0600 and D=$1200. Additional native assertions check cancellation inside the backend, an oversize return, arithmetic overflow and the word immediately beyond the state block. The Notice Board replay also places two different evidence bytes at the same 16-bit address in different WRAM banks. Reading the requested bank must reproduce the ordinary verified screen. [Shared cases](../test/abi/lifecycle-v1.txt) · [65816 diagnostic](../src/bench_lifecycle.s)

## Protect a fragment queued for the next scene

The Fragment Card example isolates the period after a consumer has called `rt_get_fragment` but before its VBlank DMA. Once a game copies a fragment into its own queue, the game owns that copy. A kit cancellation cannot retract it. The example holds a two-byte tilemap entry for twelve service ticks to make that interval easy to replay with a controller. It uses a 64 KiB stock board without SRAM, a caller in bank $00 and a kit/backend in bank $01. Its FastROM variant calls through banks $80 and $81 and records both live program banks. [Runnable consumer](../examples/fragment_card/card.s)

1. A asks the backend for the scene's tile. The backend reads the admitted prompt and writes one word. The caller takes the fragment once, then copies it into its own stable two-byte staging buffer together with the scene identifier and job epoch.
2. B cancels the first job and enters scene two. This diagnostic deliberately cycles through 255 admissions, leaving an active job whose epoch has wrapped back to 1. The earlier ticket is still pending.
3. Immediately before the channel-one VRAM transfer, the consumer compares both the saved scene and saved epoch with the current values. The expired ticket increments the discard count and leaves the tile blank. A asks for the current scene's tile, which uploads once and appears in gold.

In this two-scene example the scene identifier changes only once. Games that reuse scene identifiers should flush the display queue on teardown or keep a generation that cannot repeat while a ticket survives. The before/after control in the source is `OMIT_SCENE_CHECK`. Both variants use the same kit and game input. Removing the scene comparison lets the stale red tile reach the screen even though the epoch comparison succeeds.

```sh
"$cli" build --target fragment-card --out build/fragment-card.sfc
"$cli" build --target fragment-card --fastrom --out build/fragment-card-fast.sfc
"$cli" lifecycle --core "$core" --capture build/fragment-card.png
```

In a controller replay on Snes9x and Mesen-S, the FastROM checked cartridge was `7a84021e0cb491a0705f054b73d724524afabbd1e8aebecbb07a9bb77f697fb0` and its SlowROM counterpart was `19047627698c86ef448eb3d66c58ab74eb95da833739ea946f1699754f9de1e1`. The verifier examines every rendered field from 8 through 58. At field 21, the old and current epochs both read 1 and the scene IDs differ. At field 36 the checked cart has issued zero transfers and rejected one ticket. The planted control has issued one transfer and its tile is red. At field 58 the checked cart has issued exactly one transfer and all 64 gold pixels belong to the new tile. The screenshot is the final Mesen-S field. This replay exercises controller input on either side of a deferred transfer. Input cannot be serviced during the hardware DMA itself.

![Verified gold fragment tile on the SNES backdrop](previews/fragment-card.png)

A second way to test a consumer is to give a host-side player only its visible passages and a controller. The maker's Notice Board adapter uses that boundary on a real generated game, including the stock rumor and its cancel path. It reports the quoted source passage and the observed outcome for each goal. [Build, run and adapt the public-screen player](game-maker.md#play-a-generated-cartridge-from-its-screen)
