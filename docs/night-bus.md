# Night Bus

![A cream and teal bus under a striped moon, with a live eight-voice display](previews/night-bus.png)

Catch the last bus to the sea. Press a face button to put on a record. The first pass is for listening. On the second pass, take over the drums.

| Button | Full Snes9x take | Listen for |
| --- | --- | --- |
| A | [Salt Air](audio/salt-air.wav) | House, about 126 BPM. The bass slips between four kicks. The floor falls away in bar nine. Count the snare climb into bar thirteen. |
| B | [Slipstream](audio/slipstream.wav) | Drum and bass, about 170 BPM. A broken kick pattern under a high call. The tune drops an octave as the drums disappear, then a roll breaks the quiet. |
| Y | [Blue Hour](audio/blue-hour.wav) | Swung electronica, about 100 BPM. A lopsided clock, soft chords and a little delayed answer that becomes a running arpeggio. |

## Trade a bar with the drummer

Play B and tap Right during the first bar. [Hear Slipstream play the second bar differently](audio/slipstream-fill.wav). Listen for the snare double, the pair of kicks and the space just before the beat comes back. The bass and melody keep their place. On Salt Air the fill pushes two kicks ahead of the beat. On Blue Hour a late hat answers the kick and the last two steps fall silent on the drums.

Try cutting one bar with Up, then tapping Right during the cut. Let the fill bring the drums back. A second tap before the downbeat cancels the fill. Holding Right plays it just once. X stops even if you hit a track button at the same time.

## Play a four-bar break

[Hear the break on Salt Air](audio/salt-air-break.wav). Play A. While one bar light is on, tap Up. When the second light appears, the drums fall out. Now tap Down. On the third light the snare climbs from quarter notes to sixteenths, then leaves a tiny gap. The fourth light brings the original beat back. Try the same moves on Blue Hour to hear the build swing.

![The cut is playing and the snare build is next](previews/night-bus-cue.png)

LIVE shows what you hear. NEXT holds one cue. Tap the same direction again to cancel or the other direction to replace it. Holding a direction across the bar line still gives you just one bar. Hold a shoulder to play over a cue, then release it to pick up the rest of the bar. Changing records or stopping clears both cues.

**Try this by hand** On Salt Air hold L as the eighth bar ends. Keep it down through bar thirteen. The arpeggio comes in without the beat. Release just before bar fourteen. On the next lap try holding R instead, then let go as the bass comes back. X stops. Any track button starts that track from the top.

HITS reads left to right as kick, snare, hat, bass, two chord voices, lead and reply. A light means a new attack. Notes may ring after the lamp goes dark. BARS fills once per measure. L takes priority over R and suppresses new drum hits on the next sixteenth. No part of the backing track waits for the controller.

## Build and replay

From the repository root with the [build prerequisites](../README.md) installed, set CORE to a libretro core path.

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target night-bus
mkdir -p build/night-bus-takes
"$cli" night-bus-check --core "$CORE" --out-dir build/night-bus-takes
```

Open `build/night-bus.sfc` or [kit image 41](playtest.md#night-bus). The 32 KiB LoROM needs no checkpoint or battery. It takes the groove controls from the NES Pulse Deck idea and gives the sound CPU its own three scores, patches and timer. These are authored parts.

The check reads back the first 256 step numbers and attack masks per track, measures the wrap, checks PCM peaks and exercises both shoulders, release, track change and stop. On each record the replay compares four bars with the original, checking every attack mask, onset fields within one field and the audio before and during the break. A separate replay tries both shoulder orders inside a cut. For each record the fill check compares 48 consecutive attack masks and onsets against the original and checks for a PCM change in the middle bar. The three full takes are one measured lap each, starting a few fields before the opening attack, with no added processing. Snes9x captures are compared byte for byte in CI. Mesen-S checks the performance independently. Neither replay measures listener preference or physical hardware.
