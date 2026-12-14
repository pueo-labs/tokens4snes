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
| Before launch | Hold Y to magnify the three lanes. The heading, status and legend rows stay at full size. Release to restore the full chart. A launches. |
| In flight | Up or Down moves the beacon one lane per press. A redirects. Steering and firing can share a frame. |
| After the third contact | Read the number saved. The legend changes to A RETRY and HOLD Y TO SURVEY. A clears the old log and launches another shift. On the optional model cartridge, the legend offers X to call the radio and B stops a pending response. |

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

At revision `7328fb5`, Snes9x and Mesen-S both replayed the authored image.
The authored ROM SHA-256 is
`0b1ab728d3bb3e0597416d94e98a2a5010d8cf27cfaed30f1172927a97000647`.
The suite boots a fresh cartridge for each controller route. Nine routes
check the magnified chart, first approach, early input, wrong lane, sustained
traffic, three saves, three misses, recovery after a miss and a fresh shift.
In the busiest input test, 180 alternating single-frame Up and Down edges
arrived over 180 consecutive flight frames. The perfect run took 138 active
frames after launch. Its three A edges and two Down edges set the three
lamps. Both cores reproduced the two-save recovery and all-miss reports.

The suite checks the result lines against the native glyphs. It compares
the complete survey image at frame 16 and approach image at frame 64 in
five-bit RGB channels. The committed PNG is the actual Snes9x approach
frame. The two cores expand native colors to eight-bit channels slightly
differently. Stereo PCM checks on each core detect the three high redirect
cues at about 750 Hz, with silence before the first and after the last.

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
| Rescue all three | 1, 296, 431, 411 | 382, 381 | WE HAD THE SIGNAL | 2883 |
| Miss all three | 1, 401, 356 | 382, 394 | WE SAW THE SIGNAL | 2324 |

Both cores received X at frame 231. Both completed at the frames shown with
T1/T2 parity against the integer reference for both IDs, four candidate
scores, all 512 final logits and each live five-layer KV record. The pinned
512 KiB cartridge SHA-256 is
`b802e0331cc4611021fd6cd56e09ced21c5a513f3774469a298f4c3b297b1cc4`.
The suite also presses X during the 180-frame alternating-steering test, checks
that the model cartridge takes every edge, and compares its score with the
32 KiB game. Separate replays cancel the listening card before a word and
after the first word, then check the next shift starts with no stale sign-off.

The synthetic suite uses independently generated weights and two probe
prefixes. Its reversed final choices exercise the same rendering and replay
checks without a checkpoint download. It measures implementation behavior.

Issue #5 still calls for a measured Mode 1 background-inference comparison,
two simultaneous contacts with recoveries, and blind player comparisons on
distinct neutral, near-miss and recovery logs. [Flight roadmap](https://github.com/pueo-labs/tokens4snes/issues/5)
