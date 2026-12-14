# Tokens4SNES

[![CI](https://github.com/pueo-labs/tokens4snes/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pueo-labs/tokens4snes/actions/workflows/ci.yml)
[![Mesen-S](https://github.com/pueo-labs/tokens4snes/actions/workflows/mesen-s.yml/badge.svg?branch=main)](https://github.com/pueo-labs/tokens4snes/actions/workflows/mesen-s.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

Machine learning on a stock Super Nintendo, from games and a text terminal to speech and music tools.

Every model runs on the console's own 5A22 CPU in original 65816 assembly, on a plain LoROM cartridge with no added chip, and sound comes from native SPC700 code. The host tools that train, fit, pack and verify the models are Rust. Two independent emulators must match the Rust integer reference byte for byte before any result is claimed.

**Super Midnight Signal** · Read the watch log and piece together a radio mystery at Cape Orion.

![Night watch log at Cape Orion with a lighthouse beam and a clue about three pulses](docs/previews/cape-orion.png)

**Text terminal** · Type a short prompt with the controller and watch the stock transformer continue it. Press X to change how it picks the next token. [See sample output](docs/verification.md#playable-terminal-decoding-settings)

![Terminal editor with FOG entered and top-two sampling selected at temperature two](docs/previews/terminal-decoding.png)

**Voice Workshop** · Type a short phrase like SOUP MOO and hear the sound chip play its sounds.

![Voice Workshop showing a portrait in headphones, the draft SOUP and the speaking indicator](docs/previews/voice-workshop.png)

**Pulse Deck** · Edit a beat on the step sequencer and listen to a bass reply.

![Pulse Deck showing the Night Ferry pattern, four percussion tracks and a queued answer](docs/previews/pulse-deck.png)

<details>
<summary>See five more games at 3x size</summary>

**A Good Measure**

![Matt, a bald red-bearded guitarist in glasses, plays for twelve neighbors under string lights with the chorus line lit gold](docs/previews/measure-yard.png)

**Postcard Harbor**

![A four-ink blue sailboat print drawn on the console from a typed caption](docs/previews/postcard-harbor.png)

**Super Comet Dispatch**

![Mode 7 orbital chart with three comet lanes and a ringed planet](docs/previews/comet-dispatch.png)

**Super TURTLE**

![Under the fallen willow: fish over the pond floor with the model-off authored view](docs/previews/turtle-dive.png)

**Intermission Club**

![The matinee stage at Acorn Hall with the crowd asking for an encore](docs/previews/intermission-matinee.png)

</details>

[Browse all enlarged screenshots](docs/previews/) · [Native captures and ROM hashes](docs/verification.md#playable-scene-captures)

These emulator captures show the original 256 by 224 pixels at 3x size. The Rust `previews` check compares every enlarged pixel with the native capture.

## What is here

- **A transformer on the cartridge.** The published TinyStories `stories260K` model in int8 runs all five layers with a 256-position key-value cache in work RAM. It matches the Rust reference token for token on SlowROM and FastROM boards.
- **Custom model development.** Rust tools build corpora, train on CUDA and compare checkpoints with integer evaluation. Six 260K assistant students reproduce short token sequences on both emulators. The 1.1M and 3.5M students run on the host. The assistant still misses the tool-use probes. [Custom models](docs/models/README.md) · [18 training runs and cartridge results](docs/models/assistant.md#prompt-weight-experiment)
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

Open `build/midnight.sfc` or `build/good-measure.sfc` in any SNES emulator. To add the live model, put the pinned `stories260K.bin` and `tok512.bin` in `models/` ([upstream files](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K)). The builder checks both against their SHA-256 digests. Then build with `--model-on`. [Midnight Signal guide](docs/midnight-signal.md) · [Every build command](docs/games.md)

`"$cli" playtest-kit` builds every cartridge into `build/playtest/` with a portable [playtest guide](docs/playtest.md). Use `"$cli" playtest-check` to verify the copied kit. For a kit without external checkpoints, add `--authored-only` to both commands.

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
| Story terminal, Action Desk | The model as an instrument: decoding controls, a cache inspector and legal-action scoring. | `stories260K` | [Verification](docs/verification.md#playable-terminal-decoding-settings) |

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

Waves 1 to 11 built and proved the platform. Waves 12 to 20 bring console-made models for text, pictures, speech, music and decisions into the games, then qualify hardware and regions. [Cartridge work plan](ROADMAP.md#cartridge-work-while-training-runs-elsewhere) · [Roadmap](ROADMAP.md) · [Open issues](https://github.com/pueo-labs/tokens4snes/issues)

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
