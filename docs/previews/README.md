# Previews

Enlarged copies of 256 by 224 emulator frames. Each pixel is repeated in a 3 by 3 square, so the lettering stays readable at 768 by 672 without smoothing edges or changing colors. The [native captures](../screens/) are what replay verification checks. Hashes and routes are in [verification](../verification.md#playable-scene-captures).

The project README shows two of these: Super Midnight Signal at Cape Orion, and the recorded T4S Chat HELLO reply. The other two front-page previews live here.

| **Super TURTLE** · [Explore the pond](../games.md) | **Night Bus** · [Hear a drum fill](../audio/slipstream-fill.wav) |
| --- | --- |
| ![A school of minnows beneath the willow roots](turtle-dive.png) | ![Salt Air with eight voice lights and live controls](night-bus.png) |
| Dive beneath the willow roots and choose a memory to keep for tomorrow. | Play the last ride to the sea. Tap Right to change the drums for one bar. |

The rest of this directory is the same kind of enlargement for the other cartridges. Start from the [cartridge catalog](../games.md).

## Host showcase

Run `tokens4snes-cli showcase` from the repository root. Open the three
files in `build/showcase/` at the same zoom and switch from `fixed.png`
to `left.png` and `right.png`. Watch the window frames behind the cabinet
and the books in front. The speaker grilles move with the bezel. The
letters in [Rune's HELLO reply](../screens/rune-chat.png) stay put.
Use `showcase --force` to replace existing output.

All three views are 1200 by 912. The 768 by 672 display begins at (216, 90).
The command checks the source digest, decodes each generated PNG and tests
every display pixel against its native 3 by 3 block. A changed corner pixel
fails the test. The [NES capture workflow](https://github.com/pueo-labs/Tokens4NES/blob/main/tools/tokens4nes-cli/src/readme_captures.rs)
also keeps the native frame as the reference. This room is a host illustration.
The cartridge, capture hashes and `previews` inventory stay unchanged.
