# Super Comet Dispatch

You have three contacts to bring home on the night watch. The cold blue comet
turns amber as it enters the brackets. Move the lit beacon onto its lane and
press A before it leaves the far bracket. Each lamp above the chart records
one successful redirect. An early press or a wrong lane gives you another
chance on the same approach. A missed contact leaves that lamp dark and the
next contact still flies.

![A gold beacon watches the first comet enter the north gate below a ringed moon](previews/comet-dispatch.png)

| When | Controls |
| --- | --- |
| Before launch | Hold Y to magnify the three lanes. The heading, status and legend rows stay at full size. Release to restore the full chart. Select switches between the three-contact Night Watch warm-up and the three-wave Convoy Shift. A launches. |
| In flight | Up or Down moves the beacon one lane per press. A redirects while the comet is amber and the amber ready diamond beside the beacon is lit (readable with sound off). Steering and firing can share a frame. |
| After the final wave | Read the number saved. In warm-up, A retries and Y surveys. In Convoy Shift, A launches a fresh shift and R immediately retries the exact frozen pattern sequence. Select switches shift mode. On the optional model cartridge, X calls the radio and B stops a pending response. |

## Competing convoys and between-wave director

Press Select before launch to enter **Convoy Shift**, a three-wave scored shift
with two simultaneous convoys per wave across six save lamps:

- **Advance forecast:** Each wave opens with an 18-frame forecast showing both
  incoming lanes with forecast chevrons beside their beacons before movement
  starts, so the player can choose a safe single rescue or position for a risky
  double rescue.
- **Explicit consequence and next-orbit drift:** Saving the first convoy shows
  `FIRST SAFE  RACE SECOND`; letting the second pass reports
  `SAFE SINGLE  SECOND PASSED`; missing the first and catching the second
  reports `RECOVERED  SECOND CAUGHT`; catching both reports
  `DOUBLE SAVE  CLEAN ORBIT`. Any miss triggers visible next-orbit debris drift
  on the following wave, shifting its second convoy to a different lane rather
  than only shrinking the timing window.
- **Immediate retry and musical resolution:** Pressing R on the results screen
  immediately replays the exact frozen pattern sequence from that shift. The
  final rescue of either shift mode plays a rising 500 Hz to 750 Hz musical
  resolution before muting cleanly.
- **Frozen between-wave director:** A compact director selects each wave from an
  authored eight-pattern library before the first forecast frame using only the
  wave index and previous wave outcome (never future input). A Rust 60 Hz BFS
  reachability verifier checks every base and orbit-drifted pattern at build
  time and rejects unfair combinations. Three directors share the same pattern
  library (`--director fixed`, `--director rules` and a fixed-point perceptron
  `--director learned`). [Pattern library and reachability solver](../tools/tokens4snes-cli/src/comet_director.rs) |
  [Convoy 65816 rules](../examples/comet_dispatch/convoy.inc)

## The cartridge

The authored 32 KiB stock SlowROM uses the 65816 for the entire shift. This edition
needs no checkpoint, battery or enhancement chip. The NES game contributed
its three lanes, three-frame movement and eight-column capture window.
The SNES chart has original chunky Mode 7 tiles, a banded moon and radio
station skyline. Holding Y before launch changes the map's affine scale. Two HDMA channels
write the scale per scanline, so only the lane band between lines 48 and
175 is magnified. The heading above and the status and legend rows below
stay at one-to-one scale and remain readable. In flight the chart stays at one-to-one scale so the brackets keep their
positions. Contacts and beacons are background tiles. Updating them uses no
objects or sprite slivers. The 65816 sends gate and redirect events to the
SPC700, which plays a low or high cue. Each tone lasts six game frames
unless the next cue replaces it sooner.
[Cartridge source](../examples/comet_dispatch/dispatch.s) |
[Chart art and controller replay](../tools/tokens4snes-cli/src/comet.rs) |
[NES routing reference](https://github.com/pueo-labs/Tokens4NES/blob/117d738/examples/comet_dispatch/comet_dispatch.inc) |
[Mode 7 tilemap layout](https://snes.nesdev.org/wiki/Tilemaps)

## Build and replay

Use the repository CLI and the path to a staged SNES libretro core.

```sh
"$CLI" build --target comet-dispatch --out build/comet-dispatch.sfc
"$CLI" console-bench --suite comet --core "$CORE" --capture build/comet-approach.png
```

The authored ROM SHA-256 is
`234b1aee86473196b59f34e3a1dbc5f1b759feb47a55c4c52b8aeaec9a107050`.
The suite boots a fresh cartridge for each controller route. Nine warm-up routes
check the magnified chart, first approach, early input, wrong lane, sustained
traffic, three saves, three misses, recovery after a miss and a fresh shift.
In the busiest input test, 180 alternating single-frame Up and Down edges
arrived over 180 consecutive flight frames. The perfect run took 138 active
frames after launch. Its three A edges and two Down edges set the three
lamps. Both cores reproduced the two-save recovery and all-miss reports.

Additional convoy replays verify the 18-frame advance forecast, safe single
versus double rescue, visible next-orbit lane drift, recovery, immediate R
same-pattern retry, and matched comparisons of `fixed`, `rules` and `learned`
directors on identical wave-0 inputs. Separate diagnostic builds verify that
the Mode 7 guard blocks `$211B/$211C` during Mode 7, that a planted unguarded
write during Mode 7 is caught by the survey frame check, and that the Mode 1
comparison build (`--mode1`) matches all 180 edges and scores while measuring
H/V VBlank paint cost (3,076 master clocks in Mode 7 versus 3,356 in Mode 1 on
both cores). See [D26](decisions.md#d26-keep-mode-7-during-comet-dispatch-flight-and-run-radio-sign-off-exclusively-in-mode-1).

The suite checks the result lines against the native glyphs. It compares
the complete survey image at frame 16 and approach image at frame 64 in
five-bit RGB channels. The committed PNG is the actual Snes9x approach
frame. The two cores expand native colors to eight-bit channels slightly
differently. Stereo PCM checks on each core detect the first two 750 Hz
redirect cues, the rising 500 Hz to 750 Hz musical resolution on the final
rescue, and clean silence before and after.

## Optional stock radio

With the pinned stories260K checkpoint and tokenizer staged locally, build the
512 KiB FastROM edition. It fits a plain LoROM board with 128 KiB console WRAM
and no battery. At the results screen, A still retries immediately. X tunes
the receiver. The Mode 7 orbital chart gives way to a Mode 1 listening card
so the signed inference kernel can use the same PPU registers. The card
keeps the title, the number of comets saved and the listening status on
screen until the reply arrives. B stops it
and restores the chart and full flight log. [Sign-off assembly](../examples/comet_dispatch/signoff.inc) | [Native model replay](../tools/tokens4snes-cli/src/comet_live.rs)

```sh
"$CLI" build --target comet-dispatch --model-on --out build/comet-dispatch-live.sfc
"$CLI" console-bench --suite comet --model-on --core "$CORE" --capture build/comet-signoff.png
"$CLI" console-bench --suite comet --fixture-model --core "$CORE"
```

![All three rescue lamps lit above the receiver's final words, WE HAD THE SIGNAL](previews/comet-signoff.png)

The game sends the tokenizer's IDs for `safe` after three saves and `lost`
after any miss. The first model step chooses between I and WE. The second
conditions on that choice and ranks SAW and HAD. Both use signed logits from
the full classifier. Game code prints the surrounding radio label and
THE SIGNAL, and independently reports the rescue count. These four possible
phrases make the model's limited authorship visible. Player preference over
the authored result is still unmeasured.

| Real controller route | Prompt IDs including BOS | Predicted IDs | Display | Completion frame |
| --- | --- | --- | --- | ---: |
| Rescue all three | 1, 296, 431, 411 | 382, 381 | WE HAD THE SIGNAL | 2878 |
| Miss all three | 1, 401, 356 | 382, 394 | WE SAW THE SIGNAL | 2321 |

Both cores received X at frame 231. Both completed at the frames shown with
T1/T2 parity against the integer reference for both IDs, four candidate
scores, all 512 final logits and each live five-layer KV record. The pinned
512 KiB cartridge in that replay had the following digest. See the [current replay](verification.md#local-checkpoint-receipt-provenance) for the hash after single rounding.
`c06f745daee39d18afbaf1814fb722d35fee5ae5073761e091e84f7149a959e4`.
The suite also presses X during the 180-frame alternating-steering test, checks
that the model cartridge takes every edge, and compares its score with the
32 KiB game. Separate replays cancel the listening card before a word and
after the first word, then check the next shift starts with no stale sign-off.

The synthetic suite uses independently generated weights and two probe
prefixes. Its reversed final choices exercise the same rendering and replay
checks without a checkpoint download. It measures implementation behavior.

Blind human player preference on the director and sign-off variants remains open
for physical and recruited playtesting. [Flight roadmap](https://github.com/pueo-labs/tokens4snes/issues/5)
