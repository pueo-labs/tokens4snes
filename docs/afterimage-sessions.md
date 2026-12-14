# Afterimage Sessions

Sit by the river and put on [Glass Ferry](audio/glass-ferry.wav). The first electric piano note leans right. Listen for a quieter answer from the left just before the next high note. The boat crosses the window in half-bar steps.

![Glass Ferry crossing the river during the return](previews/glass-ferry.png)

## Three takes, one room

| Button | Take | What to listen for |
| --- | --- | --- |
| A | [Early Return](audio/afterimage-return.wav) | After the exposed keys and two brush sweeps, a low kick comes in on bar nine. |
| B | [Late Return](audio/afterimage-late.wav) | The same melody and bass come back alone with the brushes. The kick waits until bar eleven. |
| Y | [Glass Ferry](audio/glass-ferry.wav) | A second piano finds gaps in the melody. A new bass figure alternates over two bars. The kick waits two beats on the return. |

The A and B recordings are excerpts from the same point in the break. Glass Ferry plays all sixteen bars. Start replays a take. X stops and clears the desk. Start before choosing a record shows PRESS A B OR Y.

Try holding L on Glass Ferry for the two pianos. As the river lights come back, add R to hear just the bass. Now let go of L to hear the rhythm section, then release R for the whole room. The shoulders filter new attacks on the next sixteenth. Notes already ringing can finish. The five lamps show kick, bass, brush, lead and answer.

## Can you hear the return?

Select starts a blind round at bar eight. Listen for the first low drum under the high piano. Once the question appears, press A for early or B for late. Start repeats the same question from the break. If the bass fools you, hold R to take the piano out.

The room hides the take name and replaces the trigger lamps with three score lights. Each right answer lights one. A miss clears the streak and reveals the take. Press Select after the reveal for the next round. Three in a row wins. Select after a win starts fresh. X leaves the quiz. The choice comes from the timing of the Select press, so the same input trace repeats the same game.

![Three lights after correctly recognizing a late return](previews/afterimage-quiz.png)

## Keep your performance

Play a complete A, B or Y take. Try starting Glass Ferry with L held, adding R for the second bass phrase, then letting go of both for the return. Wait for UP KEEP THIS TAKE and tap Up by itself. If a mix already exists, release and tap Up again within 180 fields to replace it. Wait for KEPT before switching off.

Tap Down to play the saved performance, including after a restart. During saved playback the shoulder buttons leave the original choices intact. Start opens the same song for a fresh live performance. X stops without erasing the save. The listening quiz never writes to the battery.

The [save guide](save-format.md#afterimage-sessions) explains how to share one performance and a MIDI transcription.

## Build and replay

Image 24 is a 32 KiB LoROM with 2 KiB of battery SRAM and no model. The 65816 uploads 6,000 bytes. The SPC700 plays the 100 BPM swing clock and arranges Glass Ferry from the same four original samples. It reuses the electric piano on a fifth voice, copying the pitch from three sixteenths earlier when the lead leaves space. The [memory map and timing bounds](math.md) describe the tables.

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target afterimage-sessions
"$cli" afterimage-check --core /usr/lib/libretro/snes9x_libretro.so
"$cli" afterimage-check --core /usr/lib/libretro/mesen-s_libretro.so
```

Use fresh output paths for `--capture room.png --wav early.wav --late-wav late.wav --glass-capture glass.png --glass-wav glass.wav --quiz-capture win.png`. The [original room view](screens/afterimage-sessions.png) shows the early take.

Both cores replay ROM SHA-256 `9354d56b519bb03c6e86de3bdf67254ffff1b0e8e430c1d0f8b359f14c057770`. The check compares all three 256-step attack logs, swing timing, stereo placement, endings, both shoulder orders, ferry position and the quiz display. The two control scores differ by eight kick hits. A scripted player checks the actual drum attacks before guessing. Human recognition and listening preference remain open in [issue #52](https://github.com/pueo-labs/tokens4snes/issues/52).
