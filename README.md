# Tokens4SNES

[![CI](https://github.com/pueo-labs/tokens4snes/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pueo-labs/tokens4snes/actions/workflows/ci.yml)
[![Mesen-S](https://github.com/pueo-labs/tokens4snes/actions/workflows/mesen-s.yml/badge.svg?branch=main)](https://github.com/pueo-labs/tokens4snes/actions/workflows/mesen-s.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

Machine learning on a stock Super Nintendo, from games and a text terminal to speech and music tools.

The cartridge models run on the console's own 5A22 CPU in original 65816 assembly, on plain LoROM with no added chip. Sound comes from native SPC700 code. The Rust tools train, pack and check each model. A host experiment becomes a cartridge result only after two independent emulators match the Rust integer reference.

| **T4S Chat v1** · [Try the assistant](docs/models/chat-v1.md) | **Super Midnight Signal** · [Follow the beam](docs/games.md) |
| :--- | :--- |
| ![Recorded HELLO reply above a longship in the moonlight](docs/previews/rune-chat.png) | ![Cape Orion lighthouse and the three-pulse clue](docs/previews/cape-orion.png) |
| Type with the controller. [Chat with Rune or Mara](docs/models/chat-cast.md) or [see the recorded HELLO turn](docs/models/chat-v1.md#controller-replays). | Read the watch log, catch the flashes and decide which broadcast to file. |
| **Super TURTLE** · [Explore the pond](docs/games.md) | **Night Bus** · [Hear a drum fill](docs/audio/slipstream-fill.wav) |
| ![A school of minnows beneath the willow roots](docs/previews/turtle-dive.png) | ![Salt Air with eight voice lights and live controls](docs/previews/night-bus.png) |
| Dive beneath the willow roots and choose a memory to keep for tomorrow. | Play the last ride to the sea. Tap Right to change the drums for one bar. |

[Browse all enlarged screenshots](docs/previews/) · [Cartridge catalog](docs/games.md) · [Native captures and ROM hashes](docs/verification.md#playable-scene-captures)

Open any preview for a 3x enlargement of a 256 by 224 emulator frame. The Rust `previews` check compares every enlarged pixel with the native capture.

## What is here

- **A chat model on a 512 KiB cartridge.** [T4S Chat v1](docs/models/chat-v1.md) runs a 260,032-parameter transformer trained from random weights on conversation data. It takes one short request at a time. Both emulators check tokens, cache, logits, layer checksums and the displayed reply. It can greet you, but often misses the point of a question.
- **Custom model development.** Rust tools build corpora, train on CUDA and test integer checkpoints. Chat uses its own weights. [Rune's Desk](docs/rune.md) and the original diagnostics retain the published story model for [replay](docs/verification.md#story-terminal-transcript). Larger 1.1M and 3.5M students are host experiments. [Custom models](docs/models/README.md) · [Training and cartridge results](docs/models/assistant.md#prompt-weight-experiment)
- **Games that use them.** The game owns the rules, controls and saves. The models supply words, pictures, voices and choices, and most games have an authored edition that plays with no model at all. [Cartridge catalog](docs/games.md)
- **A reusable kit.** A 65816 runtime with a cancel-safe lifecycle ABI, an offline game maker and a playtest kit. [Kit guide](docs/kit-guide.md) · [Game maker](docs/game-maker.md) · [Playtest](docs/playtest.md)
- **Verification you can rerun.** A Rust integer reference, a native auditor, a ROM preflight and replays in two emulator lineages. [Verification](docs/verification.md)

## Quick start

You need stable Rust and the cc65 V2.19 assemblers `ca65` and `ld65` on your path. The authored games build offline without any model file.

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target midnight
"$cli" build --target good-measure
```

Open `build/midnight.sfc` or `build/good-measure.sfc` in a SNES emulator. For the optional story model in Midnight Signal, see the [game guide](docs/midnight-signal.md).

**Chat is a separate local build.** With the [verified chat checkpoint and tokenizer](docs/models/chat-v1.md#build-and-play) in `models/`, run `"$cli" build --target chat`. Open `build/chat-v1.sfc` and press Y, then Start. The cartridge generates the reply itself. Checkpoints are outside Git and the chat builder has no story fallback.

For [Quick mode](docs/models/chat-v1.md#quick-mode), add `--quick` and open `build/chat-quick.sfc`. Start reuses six fixed prompt positions. Press R, Y, then X to calculate SIX TIMES NINE directly on the SNES. X also searches 64 reference cards. Both paths fit beside the same model in 512 KiB.

`"$cli" playtest-kit` builds the [playtest lineup](docs/playtest.md) into `build/playtest/`. Use `"$cli" playtest-check` to verify the copied kit. For a kit without external checkpoints, add `--authored-only` to both commands.

## Games

| Game | What you do | Model | Guide |
| --- | --- | --- | --- |
| Super Midnight Signal | Keep the night watch, investigate a transmission and file the logbook while the console writes the radio reply. English and Japanese. | `stories260K`, optional | [Guide](docs/midnight-signal.md) |
| A Good Measure | Watch Matt write a full song page by page and play it in the backyard. Hand him a word or hum a lick if you like. | Rule writer, model next (#83) | [Guide](docs/good-measure.md) |
| Postcard Harbor, Scene Composer | Type a caption and the console draws a four-ink print, or composes a scene with a painter's show. | Learned print model, rule planner | [Catalog](docs/games.md#scene-composer) |
| The Vanishing Act | Fool a volunteer whose gaze comes from a 32-byte learned policy. | Decision policy | [Model lab](docs/model-lab.md#the-vanishing-act) |
| The Last Waltz and Moon Post | Choose a passenger for the ball, or deliver three parcels and unlock a [midnight tap dance](docs/audio/moon-post.wav). | None | [Board the ferry](docs/playtest.md#the-last-waltz) |
| Comet Dispatch, Ferry Chest, Notice Board, Turtle, Intermission Club, Ferry Post | Orbital routing, a museum case, a village mystery, a pond walk, a comedy club and a harbor voyage. | Optional live lines | [Catalog](docs/games.md) |
| Night Bus | Ride three electronic tracks and [play the drop](docs/audio/salt-air-break.wav). [House](docs/audio/salt-air.wav) · [Drum and bass](docs/audio/slipstream.wav) · [Swing](docs/audio/blue-hour.wav) | None | [Ride the bus](docs/night-bus.md) |
| Pulse Deck, Afterimage Sessions | A six-voice call and response game, a blind listening quiz and [shareable mixes](docs/save-format.md#afterimage-sessions) of [Glass Ferry](docs/audio/glass-ferry.wav). | None | [Pulse Deck](docs/pulse-deck.md) · [Afterimage](docs/afterimage-sessions.md) |
| Voice Workshop, Signal Voice | Type a phrase and hear it, with a portrait that follows the sound CPU. | Duration model | [Voice](docs/voice-and-portrait.md) |
| Rune's Desk, Action Desk | The model as an instrument: decoding controls, a cache inspector and legal-action scoring. | `stories260K` | [Verification](docs/verification.md#playable-terminal-decoding-settings) |
| T4S Chat v1 | Type up to 30 letters and spaces, interrupt a turn or inspect its cache. | Local chat checkpoint | [Build and replay](docs/models/chat-v1.md) |

You can [export Postcard Harbor saves](docs/save-format.md) as PNG artwork, full captions and single-card batteries, or restore a complete backup.

## How it is verified

| Tier | Check |
| --- | --- |
| T0 | Each 65816 kernel matches the Rust integer reference bit for bit. |
| T1 | Per-layer activations dumped from the ROM match the reference. |
| T2 | Generated token IDs and their CRC-16 match for every receipt prompt. |
| T3 | The integer reference stays within its gates against the float reference. |

```sh
cargo test --manifest-path tools/tokens4snes-cli/Cargo.toml
"$cli" all
```

Public CI builds pinned Snes9x and Mesen-S cores and replays controller input, kernels, games and captures. Checks that need the model file run locally. No speed figure appears without its parity tier, and nothing here has yet run on a physical console. [Verification guide](docs/verification.md) · [Math and bounds](docs/math.md)

## Roadmap

Waves 1 to 11 built and proved the platform. Waves 12 to 20 bring console-made models for text, pictures, speech, music and decisions into the games, then qualify hardware and regions. [Issue-by-issue plan](docs/delivery-plan.md) · [Unattended playtests](docs/watch-check.md) · [Roadmap](ROADMAP.md) · [Open issues](https://github.com/pueo-labs/tokens4snes/issues)

Harbor Almanac is the planned flagship assistant, targeting 4 MiB HiROM and 6 MiB ExHiROM. The model shape depends on native kernel measurements and routing experiments. [Model program](docs/models/model-program.md) · [Decision D25](docs/decisions.md#d25-a-general-assistant-cartridge-is-the-flagship-text-product) · [Model work index](https://github.com/pueo-labs/tokens4snes/issues/86)

Harbor Almanac has three planned play styles. **Fast** handles short conversations and card lookups. **Quality** takes longer on difficult turns and can use more of the model. **Overnight** pursues the best answer the cartridge can produce, with hours or a full day available for a long letter or draft and progress saved to battery RAM. The ML waves test each tier and each specialized model in its own playable cartridge. Hugging Face publication comes after the final quality, parity and rights review. [ML waves](ROADMAP.md#ml-waves) · [Assistant tiers](ROADMAP.md#harbor-almanac-tiers)

The Rust tools can now compare the 1.1M and 3.5M students in float and int8 on the same development conversations. The [first calibration](docs/models/assistant.md#integer-calibration) shows why a larger student needs its own fixed-point range. Both are host experiments awaiting cartridge parity. See the [training playbook](docs/models/training-playbook.md) for the commands and checks.

The [native ternary benchmark](docs/verification.md#native-ternary-projections) measures the cost of building lookup tables on the SNES. At width 192, four 64-row projections sharing one input took 43.2% fewer nominal FastROM clocks than rebuilding the same mixed tables four times. All rows matched the Rust integer reference on Snes9x and Mesen-S (T0, blank display). A full assistant turn still needs its own test.

## Learn more

| If you want to... | Start here |
| --- | --- |
| Design a game around an on-console model | [Game design field guide](docs/model-game-design.md) · [Native agent research](docs/native-agent-research.md) |
| Train and compare models for the console | [Custom models](docs/models/README.md) · [Model lab](docs/model-lab.md) |
| Understand the cartridge, arithmetic and timing | [Architecture](docs/architecture.md) · [Math](docs/math.md) · [Optimization](docs/optimization.md) · [Measured kernels](docs/65816-optimization.md) |
| Trace a decision or compare related work | [Decisions](docs/decisions.md) · [Principles](PRINCIPLES.md) · [Hardware research](docs/research.md) · [Prior art](docs/prior-art.md) |
| See how it relates to the NES sibling | [Feature parity](docs/feature-parity.md) · [Tokens4NES](https://github.com/pueo-labs/Tokens4NES) |

## Contributing

Read [AGENTS.md](AGENTS.md) for the working rules: original 65816 and SPC700 code only in the ROM, Rust for host tools, no committed weights or ROM images, and docs updated in the same change. Run `cargo test` and `"$cli" all` before opening a pull request. CI decides whether a change is done.

## License and independent homebrew

Project code is Apache-2.0. The checkpoint and tokenizer have their own upstream terms. Releases are source only: build ROMs locally from verified inputs. Tokens4SNES is independent homebrew and is not affiliated with, sponsored by, endorsed by or licensed by Nintendo. SNES and Super Famicom name the compatibility targets. [License](LICENSE) · [Release review](https://github.com/pueo-labs/tokens4snes/issues/49)
