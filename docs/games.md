# Cartridge catalog

Every playable build, how to make it and what to try. Set `cli` first:

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
```

The flagship game has its own guide for [Super Midnight Signal](midnight-signal.md). `"$cli" playtest-kit` builds the 42-cartridge plain LoROM [hardware playtest lineup](playtest.md) (add `--extended` for all 62 cartridges including Low Water and 4 MiB HiROM builds). Chat builds separately.

| Build command after setting `cli` above | What to try |
| --- | --- |
| `"$cli" build --target low-water` | [Choose the fate of the ferry](playtest.md#low-water), then walk the waterfront and hear two accounts of the same decision. |
| `"$cli" build --target morning-ferry` | [Read six letters](playtest.md#morning-ferry) and test the separate checkpoint relay. |
| `"$cli" build --target chat` | With a [local T4S Chat v1 checkpoint](models/chat-v1.md), press Y and Start for a greeting or type a question with the controller. B interrupts generation and restores the draft. Add `--cast` for the Rune and Mara contact desk. |
| `"$cli" build --target chat --quick` | [Quick mode](models/chat-v1.md#quick-mode) adds a calculator and a reference deck. Try L, Y, X for MARS. Hold both shoulders to clear the draft. Start still runs the neural model. |
| `"$cli" build --target picture --prompt "a little sailboat"` | Print a postcard, edit its caption with Start and save it with X. Add `--turntable` to rotate your print on its mount. To train from your own captioned drawings, add `--prints <training.txt>`. [Picture maker and example](model-lab.md#train-a-picture-cartridge-from-your-own-prints) |
| `"$cli" build --target turtle` | Follow the reeds or clover to the fallen willow, listen for a two-note call and keep a line in your four-visit journal. Dive beneath the willow for a closer look at the pond floor, then return in autumn to see what changed. Add `--model-on` with the pinned inputs to ask for a thought about the order of your visits and keep walking while the cartridge computes. [Pond controls and screenshots](turtle.md) |
| `"$cli" build --target vanishing-act` | Raise a silk, ring a bell and watch the volunteer before swapping the prop. Try the same cue twice across the three volunteer cartridges in a blind rehearsal. [Controls and volunteer comparison](model-lab.md#comparing-the-volunteers) |
| `"$cli" build --target intermission-club` | Work the matinee at Acorn Hall or the late show at Last Train Cabaret. Give the crowd time to react before landing a callback. Each room keeps its own set list. Add `--model-on` for a generated callback and play a filed tag again at a later show. [Controls and native captures](intermission-club.md) |
| `"$cli" build --target pulse-deck` | Perform Night Ferry on a four-voice groovebox. Pin the bass, try a glass answer, then change from House to Break on the next downbeat. Add `--echo` for glass echo or `--jam` for the six-voice duet. [Controls and replay](pulse-deck.md) · [Hear the cartridge](audio/pulse-deck.wav) · [Glass echo edition](pulse-deck.md#glass-echo-on-the-ferry) |
| `"$cli" build --target afterimage-sessions` | Play a sixteen-bar downtempo set overlooking a pixel-art river, test your ear on the hidden kick return, solo Glass Ferry stems with L/R, and export shareable mixes. [Listening guide](afterimage-sessions.md) |
| `"$cli" build --target night-bus` | Ride three sixteen-bar electronic records (`Salt Air`, `Slipstream`, `Blue Hour`) with queued one-bar cuts, snare builds, drum fills, and shoulder-held rolls. [Ride the bus](night-bus.md) |
| `"$cli" build --target good-measure` | Watch Matt write a full song page by page, take the song's guitar off the rack and play it for the neighbors with the words on screen. Hand him a topic word or hum a lick and he runs with it. R switches cozy mode: off, he asks READY FOR THE CONCERT? and waits for A. Add `--composition` for the earlier cadence cartridge with a learned bass answer. [Controls and screenshots](good-measure.md) · [Listen to a chorus](audio/measure-session.wav) |
| `"$cli" build --target parlor-sketch [--exhirom]` | Drawing-room guessing game on 4 MiB HiROM (or 6 MiB ExHiROM, D24) revealing Scene Composer pictures through hardware MOSAIC stages plus Wren's Fix It clue repair and 32 KiB SRAM high score. |
| `"$cli" build --target woodshed [--exhirom]` | 12-bar blues in F trio living inside the SPC700's 64 KiB APURAM (`2 KiB` resident Markov model), with tempo control, fills, stop-time trading fours, live X/Y/B vibraphone solos, and MODEL ON/OFF. |
| `"$cli" build --target singing-telegram [--exhirom]` | Pick one of six occasions: 65816 drafts a 4-line verse while the SPC700 vamps, then sings it syllable-by-syllable via Option A formant synthesis with karaoke brass highlight and B cancel. |
| `"$cli" build --target jackdaw [--exhirom]` | Praise-taught bird driven by an on-console multiplication-free 16-clause Tsetlin learner in battery SRAM, with a readable thought viewer (`L`) and clean-slate `Start` reset. |
| `"$cli" build --target riposte [--exhirom]` | Fencing salle comparing an authored rival against an adaptive 8-state rival that learns your habits inside the bout while showing visible stance tells (`Select` switches rivals, `Start` rematches). |
| `"$cli" build --target agent-studio` | Four-tab 32 KiB pad studio (`SCENE`, `SKILLS`, `CONTEXT`, `BENCH`) hosting Wave 17B closed tool kernels, Wire Format v2 checks, and the Wave 1 benchmark summary. |
| `"$cli" build --target lantern-quiz [--exhirom]` | Zero-stall 16-question parlor trivia refereed by shared `#146` ROM fact cards with `L` Fact-Card Challenge inspection and rematch support. |
| `"$cli" build --target copy-desk [--exhirom]` | Fact-check 20 wire items against shared `#146` ROM fact cards (`A` Print, `B` Kill, `X` Clippings File) and catch plausible false figures before press time. |
| `"$cli" build --target harbor-almanac [--exhirom]` | Flagship three-thread assistant desk (`Rune`, `Mara`, `Rune #2`) combining Quill predictive chips, closed tool dispatch, `#146` fact cards, and battery tray notes. |
| `"$cli" build --target midnight-desk` | 32 KiB + 8 KiB SRAM 256-position original-character conversation desk with isolated contact threads, explicit forgetting, and cold-boot SRAM recall. |
| `"$cli" build --target morning-ferry [--exhirom]` | Overnight pen-pal letter cartridge running 120-token recurrent generation with a 16-token two-copy battery SRAM journal (`#145`, `#158`) and 4-slot `L` undo surviving mid-letter power cuts. |
| `"$cli" build --target night-school [--exhirom]` | 16-card Kana spaced-repetition tutor using Leitner boxes in two-copy battery SRAM with zero-leak hints and clean learner reset. |
| `"$cli" build --target fair-copy [--exhirom]` | Pad-only poetry and prose writing desk with opt-in ROM rhyme chips, explicit `L` before/after diff rewrites, and CRC-16 SRAM plain-text export. |
| `"$cli" build --target night-line [--exhirom]` | Telephone drama dialing `100` (Speaking Clock), `204` (Harbor Baker), or `999` (Operator) with Option A formant speech, instant `B` hang-up, `X` cold-boot SRAM redial, and `Select` mute. |
| `"$cli" build --target sealed-storybook [--exhirom]` | Four ROM-memoized stories with instant reading plus `Y` Proof View that runs live 65816 16-token recomputation to stamp a `WAX SEAL` in two-copy battery SRAM. |
| `"$cli" build --target signal-watch` | Standalone harbor weather-watch mystery built as the second `#20` Game Maker genre, integrating the shared Wait Companion (`#97`) and live `B`-cancel forecast resume. |
| `"$cli" build --target bell-below` | Mode 1 layered-town mystery with pad keyboard, fast verb/object strip, SPC700 return-visit bell motifs, bounded 65816 witness-juxtaposition classifier (`bell-below-v1`), and cold-boot sky changes. |
| `"$cli" build --target idea-machine` | On-console `PLAN -> CRITIQUE -> REVISE` pitch generator (`idea-critic-v1`), `T4S Slot v1` `IdeaPitch` SRAM saves, and `21x21` RGB `IP1` hand-off matrix feeding `game-maker new --from-idea`. [Idea Machine guide](idea-machine.md) |
| `"$cli" build --target bindery [--exhirom]` | 5-scene branching sound-novel maker on 4M HiROM / 6M ExHiROM with `#73` planner backdrops, Quill text, native Proof Checker, Play Mode, two-copy `BN01` SRAM, and `game-maker new --from-save`. |
| `"$cli" voice-duration --listen --fixture --out build/kana-fixture.sfc` | Hear the same three kana readings with two different timing policies. Use the labeled corpus to build the fitted edition. [Controls, build and timing results](voice-and-portrait.md#japanese-timing-listening-cartridge) |
| `"$cli" build --target terminal` | Open `build/terminal.sfc`. Use the D-pad and A to type up to eight characters. Select inserts a space. Or browse FOG, OWL and KEY with L/R and copy a starter with Y. X cycles greedy and top-two temperatures HALF, ONE and TWO. B erases and Start generates. While the prompt is read, an arrow appears for each position. B returns to the draft during inference with a STOPPED note and preserves the decoding choice. Commas, periods and apostrophes print as themselves. After a turn, Y opens the cache inspector. Each layer has a position count and a fill gauge. B returns to the transcript. The default budget is eleven positions including the prompt. Builds with six to ten positions use a three-letter editor. Add `--count 256 --fastrom` for the full 87,040-byte WRAM cache or `--dry` for repetition-aware decoding. Requires the pinned inputs. [Decoding settings and sampled replies](verification.md#playable-terminal-decoding-settings) · [Two-word editor and replay](verification.md#eight-cell-terminal-editor) · [Inspector and capture](verification.md#terminal-cache-inspector) |
| `"$cli" build --target comet-dispatch` | Open `build/comet-dispatch.sfc`. Route three comets on a Mode 7 orbital chart. Choose a lane and time the redirect as the comet reaches its gate. The authored shift includes a survey, missed passes and a retry. Add `--model-on` to tune the result-screen receiver. The stock model chose “WE HAD” on a perfect flight and “WE SAW” after a miss in the tested routes. [Controls and screenshot](comet-dispatch.md) |
| `"$cli" build --target museum` | Open `build/ferry-chest.sfc`. Three exhibits arrived from the quay. Inspect their maker marks and tide cuts to find the one that belongs to the ferry shipment. Rotate each exhibit with the D-pad. Ask for an authored curator note or solve it yourself, then file the result in battery memory. Add `--model-on` with the pinned inputs for the live FastROM edition. Its curator scores two words on the console, attaches them to an inspected clue, and keeps the words in the case file after a restart. [Museum guide and screenshot](ferry-chest.md) |
| `"$cli" build --target notice-board` | Open `build/notice-board.sfc`. Read the missing-kettle and evening-lamp clues with A and return the kettle to Mira. The authored game builds without weights. Add `--model-on`, read Mira and a clue, then press X to read a bounded rumor. [Live rumor and cartridge replay](kit-guide.md#play-a-live-notice-board-rumor) · [Make your own scene](game-maker.md) |
| `"$cli" ferry-post` | Open `build/ferry-post.sfc`. Take the mail bag, file the harbor correction and resume the voyage after power-off. The native radio continues its saved phrase. Choose the open pier to file the delivery. Add `--long-reply` to control the first radio piece in a sixteen-token continuation. Requires the pinned inputs. [Ferry Post controls and replay](verification.md#ferry-post) |
| `"$cli" build --target action-desk` | Open `build/action-desk.sfc`. Type AS or AQ, press Start, and watch the model propose one of five legal actions. The editor refuses an order shorter than two letters. A accepts the proposal and produces a game-owned observation. X requests another turn after a nonfinal action. For a two-order shift, add `--station-policy indexed`; you can overrule the proposed action before filing it. Compare with `full` or `authored` on the same orders. Requires the pinned inputs. [Station Shift controls and results](verification.md#playable-station-shift) [Action desk replays and waits](verification.md#station-action-desk) |
| `"$cli" build --target voice-workshop` | Open `build/voice-workshop.sfc`. Start clears the editor, the D-pad selects letters, A writes, X speaks and B interrupts. [Pronunciation and controls](voice-and-portrait.md#voice-workshop) · [Hear a cartridge-rendered phrase](audio/workshop-moo-pap.wav) |
| `"$cli" build --target signal-voice` | Open `build/signal-voice.sfc`. A and X play two syllable orders and B interrupts. The portrait follows the audio processor. [Speaking portrait and recording recipe](voice-and-portrait.md#two-orders-from-three-shared-sound-units) |
| `"$cli" build --target scene-composer` | Pick one of eight captions and watch the cartridge compose it with no language model. A keyword planner chooses a kit, subjects and time of day. The cartridge blocks out zones, fills the far and near layers with a seeded tile solver that backtracks a bounded amount, places and scatters, then a critic tries up to ten fixes. Wren, an original painter, presents it as a painting show while the solver works, a timer counts seconds and tenths, and the final panel shows TOTAL time and the score. [Replay on two emulators](verification.md#scene-composer-on-the-cartridge) |
| `"$cli" build --target station-sound` | Open the sound diagnostic, press A and X for two pitches and B to mute. A native SPC700 program owns the sound. [Stereo checks](verification.md#native-stereo-controller-diagnostic) |

## The Last Waltz

![Two musicians under lanterns at East Pier](previews/last-waltz.png)

The ferry has one seat left. Nell wants her gran to hear the bells. Bo insists the drum inside his locked suitcase sounds fine. Give one of them a ride or hear both out. The first musician you meet leads the call. [Hear the game](audio/last-waltz.wav) or [read the controls](playtest.md#the-last-waltz).

Build with `"$cli" ferry-post --night-crossing` and open `build/last-waltz.sfc`. No checkpoint is needed. The same story begins with Start on the final receipt in both Ferry Post mail runs.

### Moon Post

Select on the pier opens a second mail run. Rain washed off the addresses. One customer signs for everything, another only wants the box. Find each owner, copy their three-note knock and collect an illustrated signature. The three calls come back in a [tap routine](audio/moon-post.wav) when you empty the bag. [Controls](playtest.md#the-last-waltz) · [Finale spoiler](screens/moon-post.png)

## Scene Composer

The Scene Composer builds a picture on the console with no language model. Choose one of eight captions, such as A LIGHTHOUSE AT DUSK or A KETTLE AND LAMP ON A TABLE. A keyword planner picks the coast, pond or interior kit, the subjects and the time of day. The 65816 code then blocks out zones, fills the far and near background layers with a seeded metatile solver, places and scatters the subjects and lets a critic keep only the fixes that raise the score. The solver works out of sight while Wren, an original painter, presents the result as a painting show: a talk over a pencil sketch, a sky wash, broad strokes from back to front, each subject carried in, the critic's notes and a signature. The panel ends with the TOTAL time and score. `composer-check` replays every caption on Snes9x and Mesen-S and compares each step and the final PPU state with the Rust reference. The shows take 27 to 52 seconds of emulator time, with the painter moving the whole time. [Replay, timings and parity tier](verification.md#scene-composer-on-the-cartridge)

## Experimental cartridges

**Postcard Harbor** is a second, experimental cartridge. Give it a short prompt and its own image model draws a four-ink print on the console. Try `a sailboat and a pine tree at dusk`, then reverse the two subjects to swap the panels. End a prompt with “at dawn” or “at dusk” to change the paper and inks while keeping the drawing in place. Press Start to edit the prompt, X to save a postcard and Y to browse the last three prints after a restart. [Build a picture cartridge](model-lab.md#postcard-harbor) · [See an unseen roof and doorway drawn on the console](model-lab.md#an-unseen-roof-and-door-on-one-print)

**The Vanishing Act** uses a 32-byte decision policy. Distract a volunteer, swap three stage props while their eyes are elsewhere and take a bow. The battery saves your best catch count for each volunteer. Try the same trick on an attentive or distracted volunteer to see which cues still work. [Build and play the stage rehearsal](model-lab.md#the-vanishing-act). At curtain call press A for a replay. The three tricks get different punchlines depending on whether you got caught. B returns to the score.

**Postcard Harbor, "a little sailboat at dusk"**

![Four-ink blue sailboat with controls for editing, saving and opening the gallery](previews/postcard-harbor.png)

**The Vanishing Act, curtain call**

![Volunteer at center stage after three reveals, with Select Encore in the footer](previews/vanishing-act.png)

Both frames come from stock 32 KiB cartridges. CI replays them in Snes9x and compares the screenshots byte for byte. [Capture recipes and ROM hashes](verification.md#playable-scene-captures)

The [speaking portrait research](voice-and-portrait.md) measures recorded speech through the stock audio path and fits a 128-byte Japanese phoneme-duration model. Both emulators reproduced the learned timings. A separate 32 KiB cartridge plays two syllable orders from three shared sound units. Its original portrait moves its mouth when the audio processor starts each unit and closes it when you interrupt with B. In Voice Workshop you can type a short phrase such as SOUP MOO, hear its supported sounds, and interrupt playback. The field recorder keeps your text and animates its mouth. Broader pronunciation and listener scores remain open.

**[Night Bus](night-bus.md)** plays three original sixteen-bar electronic tracks. Cut the drums or roll the snare with the shoulder buttons. Tap Up or Down to cue a one-bar cut or snare build. Build with `"$cli" build --target night-bus`.

**Afterimage Sessions** plays a sixteen-bar downtempo set overlooking a pixel-art river. Guess when the kick comes back, then take apart Glass Ferry with the shoulder buttons. [Play the cartridge and hear the return](afterimage-sessions.md)
