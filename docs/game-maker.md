# Make a Notice Board cartridge

Stage the release build of `tokens4snes-cli`, ca65 and ld65 on PATH, and a locally installed SNES libretro core. A shell variable named CLI below points to the executable. The starter includes all assembly, the linker map, two editable model context summaries and five independently editable screen expectations. The CLI supplies the dusk room artwork. The cartridge fits one 32 KiB LoROM bank. The shared controller occupies 28 bytes at direct page $1200. The room uses 4bpp tiles, one tilemap and 16 colors. This scene uses the authored archive and needs no model files, credentials or connection.

```sh
CLI="$PWD/tools/tokens4snes-cli/target/release/tokens4snes-cli"
CORE=/usr/lib/libretro/snes9x_libretro.so
"$CLI" game-maker scaffold --project my-village
"$CLI" game-maker verify --project my-village --core "$CORE" --out first-replay
```

Change the line labeled `lamp` in `my-village/examples/notice_board/notice.s` to `THE HANDLE IS UNDER THE LAMP`, retaining its assembly directive and quotes. Change the third line of `my-village/test/notice/captions.txt` to that same text. Use up to 28 uppercase letters, spaces or periods per line.

```sh
"$CLI" game-maker verify --project my-village --core "$CORE" --out edited-replay
"$CLI" game-maker verify --project my-village --core "$CORE" --out repeat-replay
cmp edited-replay/notice.sfc repeat-replay/notice.sfc
cmp edited-replay/receipt.txt repeat-replay/receipt.txt
```

Before it assembles anything, `verify` admits the project. Its `cfg/lorom32.cfg` must match the starter's copy byte for byte, because a linker config can name any output file. Every `.include` and `.incbin` must name a relative path inside the project, and the tree may not contain a symlink. A project shared by someone else is data and cannot write or read outside its own folder.

Each run rebuilds from the named assembly, plays the route with a controller and checks the rendered captions, room pixels and clue state. A deliberately invalid posting must leave the ending locked. The verifier also drives 31 mixed-controller checkpoints with seed 5A22, including all twelve buttons, held presses and conflicting actions. One continuous replay visits completed fields 16, 24 and every eighth field through 256. At each checkpoint it compares the three HUD rows and the authored clue and ending state. Snes9x and Mesen-S each matched their previous cold-boot replay at all 31 checkpoints, including the entire visible framebuffer and both game-state bytes. The mixed-controller route took 256 emulated fields in one boot, down from 4,216 fields across 31 boots. These counts measure verifier work on the same cartridge.

Twelve more controller routes exercise reading each of the three postings with zero clues, either clue alone and both clues. They check the resulting evidence bits, ending and three visible rows. The scaffold regression check plants reversed A+B priority and a return that requires only the lamp clue. Both altered cartridges must fail.

The receipt identifies the ROM, emulator core, buttons and frame numbers. Pass a local file path for the core. A bare filename selects the file in the working directory. Before replay the verifier reads up to 128 MiB from the selected file into a private snapshot. Each board route and the Mode 7 fixture load that same copy, and the receipt records its SHA256. Replacing the installed core during verification affects only a subsequent invocation. Open `arrival.png` for the initial room at frame 7, `notice.ppm` for the edited line at frame 48, `returned.png` for the payoff at frame 80 and `folded.png` for the board after pressing B at frame 100. The receipt lists each file digest. Folding dismisses the open posting and keeps the earned ending. The frame numbers describe this replay on an emulator. A player can read at their own pace.

A caption mismatch after a source edit gives the first differing pixel. Check the expected caption against the intended story beat. If assembly fails, check that both ca65 and ld65 are installed; a linker segment overflow means code and assets exceeded the bank map. Each receipt directory must be fresh. The maker writes the bundle in a private sibling directory, then publishes the complete directory in one rename. On Linux and macOS, an interruption before publication leaves the requested output name free for retry. On hosts that reserve the output name with an empty directory, choose a fresh name if that reservation survives an interruption. A process killed during staging can leave an `tokens4snes-maker-receipt-*` directory. Retries use a new staging directory and leave earlier files alone. An incomplete output from an older CLI can be preserved by choosing a fresh output name. For a second emulator, repeat the command with its core and a new receipt directory.

## Run your edited scene with the stock transformer

The scaffold includes the native rumor backend. The Rust CLI uses your project for both editions of the scene and a local runtime checkout for the packed transformer. From outside the checkout, name its path explicitly. Stage the checkpoint and tokenizer in its `models/` directory. A source-only trial can use `--fixture-model` in place of `--model-on`.

```sh
"$CLI" game-maker verify --project my-village --core "$CORE" \
  --repo-root /path/to/tokens4snes --model-on --out live-replay
```

Open `live-replay/notice-live.sfc` and `live-replay/rumor.png`. The bundle also contains the 32 KiB authored cartridge. The 512 KiB FastROM edition uses your edited postings and the same clue rules. Try changing the missing-kettle caption in both the assembly and the independent text expectations to `MIRA NEEDS HER COPPER KETTLE`. Cancelling a rumor with B and opening the posting again with A must show that new line. The verifier checks that exact recovery on the live image. It also checks the authored ending without inference, both model outputs against Rust, late cancellation after one word, and refusal of a false source. The receipt records the core, both cartridge hashes, the displayed rumor, the selected IDs and completion frames. Both editions tokenize the two project summaries. The stock edition uses its pinned vocabulary and the offline fixture uses a small diagnostic vocabulary. Editing a caption changes the posting the player reads. With the example missing-kettle edit, both cores replayed FastROM `66ab550da1d25532b7e9002cc29e8a28c6a6be47d6be4e69e296d5c89875db54` and restored the edited caption after cancellation.

## Give a posting a pin

A pin lets the player keep one small interpretation of a clue. Start a fresh village with the optional action, then edit the two names in its data file. For example, use `SPOTTED` and `BORROWED` in place of `EYEWITNESS` and `KEEPSAKE`. Each line takes 1 to 16 uppercase letters, spaces or periods. Give the pins distinct names. You can also edit the lamp passage and its expected caption as in the quickstart.

```sh
"$CLI" game-maker scaffold --with-pin --project pin-village
printf 'SPOTTED\nBORROWED\n' > pin-village/test/notice/pin-action.txt
"$CLI" game-maker verify --project pin-village --core "$CORE" --out pin-authored
"$CLI" game-maker verify --project pin-village --core "$CORE" \
  --repo-root /path/to/tokens4snes --fixture-model --out pin-fixture
"$CLI" game-maker play --rom pin-authored/notice.sfc --core "$CORE" --goal keep-pin
"$CLI" game-maker play --rom pin-fixture/notice-live.sfc --core "$CORE" --goal fold-pin
```

Read a clue with **A**, then press **Y** to preview a pin. Press **Y** again to keep it or **B** to fold the offer. A folded offer leaves the previous pin in place. In the authored edition, the lost kettle offers the first label and the lamp offers the second. In the live edition, read Mira and a clue, then press **X** on that clue. After the rumor appears, **Y** proposes the first label for SAW or the second for HAD. Both words are native predictions. The cartridge checks the speaker, verb and earned posting, and checks the job and posting again before accepting the second Y. Changing postings or starting another read dismisses a preview. The cosmetic pin lives in eight bytes of volatile WRAM and uses one additional dirty HUD row. Both clues and the return to Mira still follow the authored rules.

Each live verification saves `rumor-busy.png`, `rumor.png` and `rumor-folded.png`. An enabled action also saves `pin-offer.png`, `pin-kept.png` and `pin-cancelled.png`. The receipt records their hashes and the native model outputs for both clues. The authored check supplies an out-of-domain proposal in a separate diagnostic cartridge and requires the game to refuse it. The independent `keep-pin` and `fold-pin` players use only visible captions and controller edges, including the offered label. To check a stock prediction, rerun with `--model-on`, locally staged weights and a fresh receipt directory.

![The dusk notice board shows WE SAW THE KETTLE BY MIRA above PINNED SPOTTED.](previews/notice-pin.png)

The Mesen-S image above shows the offline fixture at field 1601. It predicted WE SAW at the kettle and WE HAD at the lamp. The pinned stock checkpoint predicted WE HAD for both original contexts, so both clues offered BORROWED. In the stock kettle replay a second Y kept that pin. In a separate lamp replay B folded the offer. Sampled dirty transfers peaked at 50 bytes on the kettle route and 78 on the lamp route, with each measured interval inside NTSC VBlank. The initial room restore after inference uses a separate full tilemap upload. These two short prompts distinguish the native decision paths without establishing a general preference for either pin.

## Check the Mode 7 schedule

The maker also assembles a separate 32 KiB [register scheduling fixture](../test/notice/mode7.s) and boots it twice on the selected core. The first VBlank installs a Mode 7 identity matrix. At the next VBlank the fixture switches to Mode 1 and uses the shared multiplier for one signed kernel product, -7 times 9. With B released the two intervals record one owner each and the product is -63. Holding B requests a second map update between the operand writes and the result read. The second interval then records both owners and the changed coefficients yield zero. Verification checks the overlap and the arithmetic independently. The receipt gives the fixture ROM digest alongside the Notice Board replay.

A game that uses Mode 7 must record its own map and kernel intervals. The starter uses Mode 1 and the authored archive.

## Plan a SNES follow-on

Point the CLI at a named game directory in a staged Tokens4NES checkout. Each brief records a player interaction to keep, a scene to redraw for the SNES and a controller regression to run. The stock hardware budget covers WRAM, VBlank uploads, the Mode 7 multiplier latch and SPC700 audio. The command works offline without an assembler, core, model or provider account.

```sh
"$CLI" game-maker lineage --source ../Tokens4NES/examples/comet_dispatch --out comet-plan.md
"$CLI" game-maker lineage --library ../Tokens4NES/examples --out current-plans
```

The historical Tokens4NES checkout at `226f112` supplied 12 games: Comet Dispatch, Intermission Club, Low Water, Museum, Notice Board, Nowhere AM, PI Harness, Prompt Painter, Pulse Deck, Signal Chat, Signal Voice and TURTLE. The current Tokens4NES checkout at `ba0c70f` also supplied Second Shift, Dusk Field Notes (`game_image`), Harbor Signal (`game_speech`), Imagine, Tin Roof Rally and Voice Booth. Each of these six has a distinct source inventory and controller regression. For example, Harbor Signal's plan tests whether stopping a call keeps the beacon dark. The Tin Roof plan keeps shot timing and scoring under game control when switching between a learned and rules-based partner.

The library command enumerates the staged directories and publishes one plan per game beside a sorted `index.md` containing each plan's digest. A new unrecognized directory, a missing required source or a symlink in the inventory stops publication. Put the plan directory outside the sibling examples so a second run sees the original source tree. Each plan uses the common stock hardware contract and a title-specific redraw and regression. Compare complete libraries with `diff -r first-plans repeat-plans`.

On Linux, a replay under `unshare -Urn` with no external network interface or routes produced all 18 current and all 12 historical plans. A second current run reproduced every file. Their index SHA-256 values were `bcb2e81e4caad925d68523b4fc3e89104cd3309e06b5b47592e7509c74451033` and `305224140e4aa55ccc338d1f42c34932ae39e9c5fb01674483c480d9518d4dab`. In the same namespace the ordinary scaffold, an edited authored lamp passage and two Snes9x verifications ran offline. The complete receipts matched byte for byte, including the edited 32 KiB ROM `02d2da0d5488e0ce11c13edbce310b305eb7debd0a75aa572127ad94a4a5331f`. Namespaces are a way to test network isolation on Linux. Running the maker normally needs only the staged tools.

The planner reads each named gameplay include and the SXROM wrapper when present. Second Shift shares Pulse Deck's transport. Its plan fingerprints the local wrapper, producer, producer head and floor artwork. The list identifies the edition's local inputs. It does not fingerprint the whole sibling repository. The plan is a curated starting point. Review the listed interaction if you have edited the NES game. No assembler includes are evaluated and no ROM, save file or mapper code is imported. Each run publishes a fresh Markdown file. To preserve an earlier plan, change the output name.

For example, Second Shift's plan keeps the sixteen-bar take and its player-selected hook. The proposed redraw lights the dance floor on downbeats while the 65816 prepares an edit. The replay calls for a canceled edit, a complete rules take and captured audio to check the downbeats and final mute. The plan itself is design work. Cartridge and player verification come after implementation.

The [game design field guide](model-game-design.md) covers grounded lines, bounded creative suggestions and intermissions. The same workflow is available as an optional [repository-local maker skill](../skills/tokens4snes-game-maker/SKILL.md).

For another backend, follow the [65816 kit guide](kit-guide.md) for prompt-bank addressing, fragment ownership and cancellation during a step.

## Play a generated cartridge from its screen

The host can play a generated Notice Board by reading the SNES framebuffer and pressing the same buttons a person uses. Supply the cartridge itself. The player's observation callback receives a completed field number and a framebuffer. It reads the selected posting, passage and ending in the game's own tile font. The driver delivers controller input on subsequent fields. It takes no project source, reference captions, WRAM observations, network calls or model services. Arcade Learning Environment likewise documents RGB observations and identifies a fixed action sequence as a confound in deterministic games. Here a changed starting scene and changed clue exercise that distinction on the native SNES game. [ALE observations and stochasticity](https://ale.farama.org/environments/#observation-space) · [Player source](../tools/tokens4snes-cli/src/notice_player.rs)

```sh
"$CLI" game-maker play --rom edited-replay/notice.sfc --core "$CORE" --goal read-lamp
"$CLI" game-maker play --rom edited-replay/notice.sfc --core "$CORE" --goal return-kettle
"$CLI" game-maker play --rom live-replay/notice-live.sfc --core "$CORE" --goal kettle-rumor
"$CLI" game-maker play --rom live-replay/notice-live.sfc --core "$CORE" --goal lamp-rumor
"$CLI" game-maker play --rom live-replay/notice-live.sfc --core "$CORE" --goal fold-rumor
"$CLI" game-maker self-test --core "$CORE"
```

Use the receipt directory from your own `verify` command. Each play starts with fresh context. The goal determines which public passages to keep. Reading the lamp retains just its lookup. Returning the kettle retains the two clue passages, then requires the visible ending. Asking for a rumor retains Mira's passage and the specified kettle or lamp clue, then presses X. Only an observed change after a read is accepted as evidence. The policy rejects an unknown glyph, a refused posting or a missing transition. Text received from the game is treated as a quotation. The receipt lists the observed passages, source numbers and actual button choices on a particular ROM and core digest.

On the cartridge the live backend separately checks whether the player met Mira and read the selected clue. Those evidence bits select the bounded stock prompt. The model chooses two words, and game code owns the suffix and the ending. The host player has only its current goal, quote-by-posting evidence and the latest visible response. Each quote is at most 28 glyphs. Screens seen while waiting are discarded and the repeated wait message is logged once. Neither the model nor the host player can award a clue. [Live stock prompt and cancellation contract](kit-guide.md#play-a-live-notice-board-rumor)

To add the same check to another game, identify the displayed evidence and a legal action the player can choose because of it. Decode only those HUD regions inside a policy that accepts a completed framebuffer. Return the next observation interval, issue a short controller pulse and require a later visible acknowledgement. Test a starting position that forces a different first action, a changed fact that must appear in the receipt, and a refusal that cannot count as completion. On this template the maker self-test starts at Mira, changes the lamp clue to `KETTLE FOUND BY THE WINDOW.`, and plants a non-existent lamp source. The return and lamp goals pick different first directions from the same screen. The earlier general game checks still use WRAM to validate implementation invariants independently of this player. [General screen feedback driver](../tools/tokens4snes-cli/src/emu.rs) · [Maker regression scenarios](../tools/tokens4snes-cli/src/maker.rs)

On the edited scaffold, the player's lamp evidence was `KETTLE FOUND BY THE WINDOW.`. That experiment used the two default model summaries for the kettle and lamp source IDs. Editing this displayed fact alone therefore changes the player's evidence but leaves the tokenized prompt unchanged. In the synthetic cartridge the model selected WE SAW for the kettle and WE HAD for the lamp. The pinned model selected WE HAD for both. Only the speaker and verb are model outputs. The source-specific ending of each line is authored.

| Edited cartridge | Kettle rumor observed | Lamp rumor observed | Fold observed |
| --- | ---: | ---: | ---: |
| Synthetic 512 KiB FastROM, `1df218f5770e09c144448dd91b56e5899603fbfa4a6f96c4e33d4d5d537a7103` | Field 1,520 | Field 1,552 | Field 56 |
| Stock 512 KiB FastROM, `327049a6510c197f9dfdb276a27ba1b0b8bc1291a7ec832c42b1483966e7e0a5` | Field 6,384 | Field 5,744 | Field 56 |

The player issued X at field 40 and saw the waiting message at field 48. It checked every 32 fields while waiting for the model and every eight fields during navigation or cancellation. These are the first *sampled* fields with those screens. The separate native replay verifies exact token IDs, KV and logits. The authored-only player completed the two-clue return at field 48. [Notice Board model replay](kit-guide.md#play-a-live-notice-board-rumor)

## Edit the model context of a posting

To change what the live model reads, edit `test/notice/rumor-context.txt` inside the generated project. The first line summarizes Mira and the kettle posting. The second summarizes Mira and the lamp. For example, keep `Mira and the kettle` on the first line and replace the second line with `Mira at dusk`. A player must still read Mira's posting and the selected clue before X can request a rumor. The game chooses the corresponding summary by its verified source ID. This edit only changes the live cartridge. [Default summaries](../test/notice/rumor-context.txt)

Each summary is encoded at build time. The total file is at most 256 bytes and contains exactly two nonblank UTF-8 lines without control characters. The stock tokenizer must fit each summary into 15 IDs including BOS. The 16th position is reserved for feeding the generated speaker back to predict the verb. Shorten a rejected summary and retry. The fixture tokenizer uses the same BPE routine and its own tiny set of merges and byte pieces. An input can fit one tokenizer's budget and exceed the other's. An older scaffold missing this file receives the historical pair. A malformed existing file fails validation. [Context loader and boundary tests](../tools/tokens4snes-cli/src/notice_context.rs)

```sh
"$CLI" game-maker verify --project my-village --core "$CORE" \
  --repo-root /path/to/tokens4snes --model-on --out dusk-replay
"$CLI" game-maker play --rom dusk-replay/notice-live.sfc --core "$CORE" --goal lamp-rumor
```

Compare the two prompt ID lists and four restricted classifier scores in `live-replay/receipt.txt` and `dusk-replay/receipt.txt`. The verifier checks every ID copied through the game's 24-bit descriptor, the five layers' KV, the final logits and the rendered result against Rust. All four legal speaker/verb combinations remain available. Changing context can change the scores while preserving the selected words.

On the pinned checkpoint, changing the lamp summary from `Mira and the lamp` to `Mira at dusk` changed the input from 9 to 10 IDs including BOS. The native lamp candidate logits changed from `[616, 4987, 1612, 2619]` to `[1272, 2974, 1339, 1498]` in I, WE, SAW, HAD order. WE and HAD still won. The independent kettle prompt retained its original 10 IDs and scores `[1176, 5159, 1965, 2972]`. The edited 512 KiB stock cartridge is `e0e846cf507569845e15e808085c6286ea139dad2e1f182efa2fa61964f8d8d8`. Both summaries occupy the existing 34-byte descriptor slots, and the longest admitted prompt uses 30 bytes of the existing WRAM prompt area. The default summaries reproduce the published stock cartridge byte for byte.

The native boundary replay used thirteen lowercase z characters in the fixture vocabulary. BOS, the leading space piece and the thirteen letter IDs filled all 15 prompt slots. Snes9x completed that generation with exact KV and logit parity. A fourteenth z produced 16 prompt IDs and verification refused the build before publishing a receipt directory.
