# Afterimage Sessions

The River Room plays an original sixteen-bar downtempo set on a stock 32 KiB LoROM. Press **A** to hear the kick return on bar nine. Press **B** to leave it out for two more bars. Listen for the exposed electric piano in bar seven, the brush pickup and the bass answering the higher melody as the bridge lights come back. The desk names the chosen take, EARLY RETURN or LATE RETURN, beside the room title. **Start** replays the current take from the opening. Before a take is chosen, Start shows PRESS A OR B FIRST. **X** stops playback and returns to the take selector.

![The River Room at dusk, with the bar lamps and The Return on the listening desk](screens/afterimage-sessions.png)

[Hear the early return](audio/afterimage-return.wav) or [hear the late return](audio/afterimage-late.wav). Both stereo cuts begin in the same break. About two seconds in, listen for the low drum underneath the piano. On the late take, it waits another two bars.

## Build and replay

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target afterimage-sessions
"$cli" afterimage-check --core /usr/lib/libretro/snes9x_libretro.so
"$cli" afterimage-check --core /usr/lib/libretro/mesen-s_libretro.so
```

The 65816 uploads a 6,000-byte sound image at startup, reads the controller and draws the river room. The SPC700 plays a swung 100 BPM groove with a soft kick, round bass, brushed percussion and an electric piano. Its four patches and score are unique to the room. Compare the [straight 120 BPM Pulse Deck groove](audio/pulse-deck.wav). Both takes use the same pitches and attacks except for eight omitted kick hits. The display reads the actual trigger mask and step returned by the audio CPU. The original Mode 1 scene, score and synthesized BRR kit are built from repository sources. The board uses no battery or expansion chip.

The replay checks both full 256-step trigger logs and the onset time of every step, verifies the ending settles, and compares the stereo waveforms before, during and after the changed return. The transport check also stops a take, chooses the other one and restarts it from the controller. At each checkpoint it compares the chapter strip and the take name with the original lettering pixel for pixel, and it checks the hint after Start at the selector. Snes9x and Mesen-S both ran ROM SHA-256 `6a245d7605bae7da22028127ca6c82d405534fd5fc0b268099a00a9d888178f0`. Add `--capture build/room.png --wav build/return.wav --late-wav build/late.wav` to record the listening desk and two 600-field stereo excerpts.

This edition is the authored musical control for the proposed producer. The next comparison needs a rules arranger and a model making bounded edits to the same score, with the same kit, motif and transition deadline. [Afterimage Sessions issue](https://github.com/pueo-labs/tokens4snes/issues/52) · [Native arranger research](native-agent-research.md)
