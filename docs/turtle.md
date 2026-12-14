# Super TURTLE

Take the turtle around a little pond at dawn. The upper bank passes the
reeds, the lower bank skirts a patch of clover, and the two trails meet at a
fallen willow. Stop wherever you like. There is no timer or required route.

| At the pond | Controller |
| --- | --- |
| Walk | Hold Left or Right. At either end of the pond, Up picks the reed path and Down picks the clover path. |
| Stop and listen | A makes a pencil note about the current place. Each path has its own two-note call. A new observation replaces the pencil note. |
| Change your mind | B discards the pencil note. You can keep walking. With no note, B says nothing was lost. |
| Keep this visit | Press Start alone with a pencil note to copy it into the journal and rest. The next walk starts at the willow in the opposite season. |
| Look under the log | Stop at the east end. After the call fades, press X. Away from the log or during the call, the bottom row says why the dive waits. Y switches between wide and close views. Hold Left or Right to drift in close view. |
| Surface | B returns to the bank with the pencil note intact. A surfaces, then listens at the log. Pressing both chooses B. |
| Read an old visit | Select opens page one, the newest visit. R or Select turns to an older page. L turns to a newer one. Both directions wrap after four pages. A returns to observing the pond. |

Try the reed path to the log, take a note and rest. Come back along the
clover path. The floating leaves and clover patch change with the turn of
the season. Listening at the log brings back how you reached it on the
previous visit. Walking away without keeping your new note leaves the older
journal intact. The four most recent visits survive power-off. Spring and
autumn alternate by saved visit, independently of the date.

**First walk above the reeds**

![A small turtle rests on the upper path where reeds meet the green spring water](previews/turtle-spring.png)

**Return below the clover**

![A blue kingfisher waits on the willow branch as the turtle returns along the autumn shore](previews/turtle-autumn.png)

Listen at 4.3 seconds for the reed call rising from 500 to 750 Hz. Near
8.4 seconds the clover route answers in the opposite order. A route change
at the junction can choose your next walk. The journal still records the
bank you actually crossed. [Stereo controller replay](audio/turtle-walk.wav)

## Beneath the willow

A school of four minnows shelters under the fallen tree. Look close and
drift right to follow the fish into a shaft of light. The controls stay
fixed on screen as the water moves behind them. A line of gravel marks
the edge of a deep band, so the four lines of lettering sit on plain dark
water with a blank row between them. You can spend as long as
you like underwater. The turtle keeps its place on the bank and nothing
is entered in the journal until you decide to keep a visit.

**Under the log**

![Four minnows beneath twisted willow roots in a shaft of green light](previews/turtle-dive.png)

**Close view, drifting right**

![The magnified school of fish and trailing roots with controls at the foot of the picture](previews/turtle-dive-close.png)

The dive uses a 32 by 28 map built from 195 original chunky tiles. As the
turtle walks, the cartridge unpacks 64 ROM bytes per frame into a 16 KiB
tile buffer at $7E:2000-$7E:5FFF. The pond's shortest walk to the dive
site gives it time to finish. Upon diving, the PPU reads the map from the
low VRAM bytes and the pixels from the high bytes. Y changes both matrix
scale coefficients from $0100 to $00C0, enlarging the view by four thirds.
The lettering uses ordinary sprites and stays the same size.
[Mode 7 tilemap](https://snes.nesdev.org/wiki/Tilemaps) |
[Mode 7 transform](https://snes.nesdev.org/wiki/Mode_7_transform) |
[Cartridge dive and return](../examples/turtle/dive.inc)

The game labels this an authored view with the model off. The normal image
makes its next observation after restoring Mode 1. In a separate diagnostic
cartridge, two attempted arithmetic calls during dives stop before the
first multiplier write. Requesting a thought with A on the second visit
surfaces first, then the same guarded routine multiplies 7 by 3 and reads
21 from the PPU. On the live cartridge, the bench compares all 40,960
underwater pixels to the source before pressing A. The game records the
mode written to BGMODE and the dive flag immediately before the model
writes its first multiplier operand. Both the underwater and surface
requests reach that write in Mode 1 with the dive flag clear.
[Shared-latch rules](optimization.md) |
[Source artwork and transform checks](../tools/tokens4snes-cli/src/turtle_dive.rs)

## Cartridge

The game follows the wandering, optional observations and battery journal
of the NES sibling. This cartridge has original native-size pond and turtle
art, two joined shorelines, a scrolling layer of water beneath the reeds
and lilies, and a two-pitch SPC700 call that falls or rises with the route.
The 65816 handles the direction pad and the journal. The SPC700 plays
through the console DSP while walking continues. The default cartridge uses authored observations and callbacks. The optional live cartridge adds a short model reflection on two actual visits. [NES sibling](https://github.com/pueo-labs/Tokens4NES/tree/main/examples/turtle)
| [Super TURTLE issue](https://github.com/pueo-labs/tokens4snes/issues/12)

```sh
"$CLI" build --target turtle --out build/turtle.sfc
"$CLI" rom-check build/turtle.sfc --turtle
"$CLI" console-bench --suite turtle --core "$CORE" \
  --capture build/turtle-spring.png --return-capture build/turtle-autumn.png \
  --dive-capture build/turtle-dive.png --close-capture build/turtle-dive-close.png \
  --wav build/turtle-walk.wav
```

The stock LoROM has 32 KiB of ROM and 2 KiB of battery SRAM. The first 32
SRAM bytes hold two alternating slots. Each records its version, visit
number, and four location-and-route facts with inverse bytes. The cartridge
invalidates the destination, fills it and writes its commit byte last.
Opening the journal and booting the cartridge are read-only.

If you see **OTHER GAME SAVE**, your pencil note stays on the bank and the season stays put. B lets the note go. Both editions refuse to write over a version 1 header from Postcard Harbor, Pulse Deck Jam or Afterimage Sessions on either page. Those three cartridges also recognize a pond journal. Give the pond its own battery file and keep a backup. See [save formats](save-format.md).

[Game source](../examples/turtle/turtle.s) |
[Journal writer and reader](../examples/turtle/journal.inc) |
[Artwork](../tools/tokens4snes-cli/src/turtle_art.rs)


## A thought at the willow

Keep a note from the east log, sleep, and return to the log by the other
bank. Listen with A and press Y for a thought. If you are already under
the willow, press A to surface and listen. A matching pair of visits
starts the thought on the next surface frame. You can walk while waiting.
Press B to let it go, Select to open your journal, or Start to keep the
current note. Walking away from the log releases the thought, even if a
first word is ready. Returning requires a fresh observation.

**First the reeds, then the clover**

![A turtle rests near the willow. The thought reads WE PLAY WHERE TWO PATHS MEET above FIRST REEDS NOW CLOVER](previews/turtle-thought.png)

**First the clover, then the reeds**

![The turtle returns above the reeds. Its thought reads WE WANT TO COME HERE AGAIN](previews/turtle-return-thought.png)

The 512 KiB FastROM uses the same two-slot battery journal as the 32 KiB
edition. Only witnessed locations and routes go into SRAM. The 65816
runs the five-layer pinned stock checkpoint. The previous kept fact and
the current pencil note determine the input order. The model selects a
pronoun and a verb from two candidates each. The cartridge completes
the sentence and shows the verified visit order on a separate line.

| Previous and current observation | Model token IDs | Raw pronoun scores (I, we) | Raw verb scores (play, want) | Displayed line |
| --- | --- | --- | --- | --- |
| reeds then clover | 382, 337 | 1792, 2460 | 2389, 2337 | WE PLAY WHERE TWO PATHS MEET |
| clover then reeds | 382, 391 | 1242, 3240 | 2573, 2740 | WE WANT TO COME HERE AGAIN |

These two scenes were used to calibrate the vocabulary. Their different
verbs demonstrate a reproducible response to the visit order. They do
not measure general writing quality. Each real input has 11 tokenizer
IDs including BOS. The replay checks all 512 final logits, both selected
IDs, all four candidate scores and 4,080 visited KV bytes per scene
against the host integer reference.

During inference the NMI reads one controller sample per VBlank into a
15-sample FIFO. The foreground services that queue at kernel boundaries
and hands the next sprite position to the interrupt through two display
slots. Both Snes9x and Mesen-S observed one native pad sample per
complete inference field, a peak queue depth of one, and 60 direction
presses with 60 position changes in each route. A separate controller
replay matches the visible turtle at two positions and measures the
clover call and silence in both stereo channels during compute.
The bench checks queue overflow, full drain, early and late B,
departure after the first word, departure after display, and denial for
same-bank or stale observations. The post-thought save replay cuts power
after each of its 13 SRAM stores and boots the ordinary cartridge with
each intermediate image. The live dive stages its 12,480 bytes of tile
pixels in a 12,800-byte area at $7E:C800, beyond the model cache.

```sh
"$CLI" build --target turtle --model-on --out build/turtle-model-on.sfc
"$CLI" console-bench --suite turtle --model-on --core "$CORE" \
  --capture build/turtle-thought.png --return-capture build/turtle-return-thought.png
"$CLI" console-bench --suite turtle --fixture-model --core "$CORE"
```

The fixture substitutes synthetic model parameters and shorter inputs so
the same control, math and journal checks can run without a checkpoint.
The authentic ROM SHA-256 is
`a1175ac152401ae7e071a201b53ca5076881d037e9745369812b02b44f6be133`.
[Native thought and site validation](../examples/turtle/thought.inc) |
[Cartridge and host comparison](../tools/tokens4snes-cli/src/turtle_live.rs)

## Replay evidence

The 32 KiB ROM has SHA-256
`9a38437ea877b970ef480af66299d113a879445a9c342fe4ce55f930b5d6858a`.
A 555-frame controller replay walks the two trails, changes a route choice
at the log, crosses out a note, sleeps and reads the previous visit. The
checks compare the source artwork to the rendered banks, the walking and
resting turtle, and the kingfisher at the remembered return. The water
moves between still frames while the shore stays in place. Six stereo
windows check the distinct calls and quiet periods.

The dive replay also attempts entry from the wrong bank, during a step and
during an audible call. It reads the reason shown at the wrong bank and
during the call. A press while walking stays silent. It also presses B in
the journal with no note and checks that nothing is reported lost. It
checks all 40,960 pixels above the control panel against the source at
normal scale and at maximum rightward drift in close view. It reads the journal on the frame immediately after the B exit, walks
on the frame immediately after the A exit, checks the restored call in
stereo and verifies that diving alone changes no battery byte.

The sprite check caught Mesen-S displaying only the first 8 by 8 pixels of
the turtle. The cartridge now sets both OAM address registers explicitly and
writes the high-table size flags as a pair during VBlank. Both emulators
draw the full 16 by 16 sprite. [SNESdev PPU memory access](https://snes.nesdev.org/wiki/Reading_and_writing_PPU_memory)

The journal bench records the actual destination and byte for every store in
an instrumented cartridge. It confirms the final SRAM matches the normal
cartridge, then boots the normal cartridge with each intermediate battery
image. The 39 cut points cover an empty journal, its second slot and
replacement of an older slot. Separate cases scroll back, discard a note,
fall back from a corrupted record, and select day zero after day 255.
[Stereo, framebuffer and journal checks](../tools/tokens4snes-cli/src/turtle.rs)
