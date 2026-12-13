# Super Intermission Club

Pick a premise, give it a setup and let the room breathe. At the matinee a
snail delivers the mail and a moth ushers the audience to its seats. At the
last train cabaret a suitcase travels alone and the station clock asks for
a raise. Each set has three beats. The final line depends on whether you
can call back the premise this audience actually heard.

| Acorn Hall matinee | Last Train Cabaret |
| --- | --- |
| ![The emcee delivers the snail postman's punchline to the crowd beneath the green curtains of a miniature woodland theater](screens/intermission-matinee.png) | ![Station windows and a clock overlook the late show's suitcase callback. The back row asks for an encore](screens/intermission-cabaret.png) |

| Controller | On stage |
| --- | --- |
| Left or Right | Pick one of two premises. After the tag, pointers mark the callback menu. No callback is chosen at first. Right picks the first and Left the second, then either switches. |
| A | Open the set, deliver its tag, then land the chosen callback. Press again after the ending for a fresh set. |
| B | Fold the set or leave the set list. |
| Select | Change rooms. The curtain, background and audience change together. A pending line and its sound end at the door. |
| Start | File a finished set in the current room. |
| X | Open the room's three most recent filed sets. The top row names the page, such as SET TWO OF THREE. Right turns forward and Left back, and both wrap. |

The front row tips its hats during the pause. Deliver the next line once
the prompt changes. Holding A through the pause leaves the next beat in
your hands. A fresh early A gets a reminder. The right callback brings
up the back row, and the wrong one gets a folding chair and silence.
At Acorn Hall a rising mallet phrase opens the set. At Last Train Cabaret
the tune falls away and a quick roll sets up the punchline. Listen for
a murmur as the audience settles, then staggered chuckles after the tag.
An encore earns a short burst of applause. B or Select cuts the sound.

[Hear the matinee](audio/intermission-matinee.wav) | [Hear the cabaret](audio/intermission-cabaret.wav)

## Cartridge

The [NES Intermission Club](https://github.com/pueo-labs/Tokens4NES/tree/main/examples/intermission_club)
supplies the three-press performance, separate all-ages and late rooms,
and immediate cancellation. This 32 KiB LoROM has original sets, two Mode 1
background layers, a 16 by 16 emcee, ten audience sprites with two costume
palettes and an eight-voice pit band. One room gives the line 22
gameplay fields and the other gives it 30. Both can wait indefinitely for
the next press. The [SPC700 driver](../src/audio/club.spcasm) plays the
[original score](../tools/tokens4snes-cli/src/club_band.rs) independently of the controller. Each phrase ends on its own.

```sh
"$cli" build --target intermission-club --out build/intermission.sfc
"$cli" rom-check build/intermission.sfc --intermission
"$cli" console-bench --suite intermission --core "$core" \
  --capture build/intermission-matinee.png --late-capture build/intermission-cabaret.png \
  --wav build/intermission-matinee.wav --late-wav build/intermission-cabaret.wav
```

Each room owns two nine-byte records, 16 bytes apart in the 2 KiB battery.
Each record has a room-specific commit marker, a generation, three premise
and ending IDs, and the four complementary bytes. Zero denotes an empty
history entry. Start invalidates the destination first and commits it last.
The next boot selects the latest valid generation for that room. These IDs
refer to authored lines; no language model runs in this edition.

The controller bench plays all four setups to both endings. It reads the
empty callback menu, the chosen callback, and an A press that waits until a
callback is picked. It turns every set list page both ways. It compares
38,912 stage pixels per captured frame against the original two layers,
the emcee and all ten audience members. It checks the two encore poses,
the quiet pose, held and fresh A edges, stereo reactions and a room switch
during an audible tag. A diagnostic that deliberately retains the old
pause must fail the isolation check. The save bench traces every actual
store across five commits, reboots the ordinary cartridge at all 50 cut
points, checks the displayed set lists and tries loading the other room's
otherwise valid records.

## The optional live callback

On the 512 KiB stock FastROM, open a set with A and let the audience settle.
Press A for the immediate house tag, or Y for the model. The emcee fidgets
while the cartridge works. Tap A to tip the hat, press B for the house
tag, or use Select to leave for the other room. Finish the set with the
usual callback choice. Start files it, and X lets you revisit the actual
generated line, even after the power is off. On a page with stored words,
press the right shoulder button to reprise that tag on stage and play its
callback. The reprised line needs no new inference.

| Acorn Hall | Last Train Cabaret |
| --- | --- |
| ![The emcee's big snail travels express by salad](screens/intermission-live.png) | ![The cabaret clock takes a minute off](screens/intermission-live-cabaret.png) |

The selected room and premise load one short prompt into the five-layer
stock transformer. The cartridge ranks two genuine vocabulary candidates
twice. The first decision selects a descriptor. The second selects the
initial tokenizer piece of one of the two nouns allowed in that room.
The cartridge completes that noun and delivers its authored punchline.
For example, selecting `little` and `m` in Acorn Hall delivers **LITTLE
MOTH   LAMP FOR ONE**. The same input is deterministic. Four distinct
premises produce four distinct lines with the pinned checkpoint.

| In-game prompt | Selected token IDs | Snes9x sampled VBlanks |
| --- | --- | ---: |
| snail mail | 370, 262 (big, s) | 5,055 |
| moth light | 376, 284 (little, m) | 5,044 |
| my bag was | 291, 268 (The, b) | 4,439 |
| my clock was | 291, 280 (The, c) | 5,044 |

These measurements include prompt processing and the extra forward pass for
the noun. At nominal 60 fields per second, two decisions take roughly 74
to 84 seconds. That wait led to a two-decision limit, the immediate house
option and the interruptible hat animation. The cartridge abandons work at
8,192 sampled VBlanks. A shortened diagnostic deadline exercises the same
fallback. On Snes9x an early B showed the actual house-tag pixels six fields after the
press on the pinned cartridge and five on the fixture. A single A gesture
changed nine emcee pixels. For the longer edition, the cartridge can instead spend three more forward
passes on words for the same set.

The pinned
two-piece cartridge SHA-256 is
`a3b986ca55fb0d6aca371be785e446e71b1b5dec352fe39722c173bea0535688`.

The benchmark changes only the last selection for each timing comparison.
For the same premise, the generated tag, a strong authored tag naming the
premise and a tag naming the opposite premise all incur the same forward
passes and the same number of sampled fields on each core. In four calibrated
setups they recall the correct noun **4/4, 4/4 and 0/4** respectively.
Changing the four inputs to *the snail*, *the moth*, *my bag* and *my clock*
gives the host integer model **2/4**. For the clock prompt, the noun scores
are only seven integer units apart (4,482 against 4,475). The synthetic
replay's learned result is **2/4**. It exercises the full route in CI
without using the checkpoint. None of these measures establishes that a
listener prefers the generated timing or wants an encore.

```sh
"$cli" build --target intermission-club --model-on --out build/intermission-model-on.sfc
"$cli" rom-check build/intermission-model-on.sfc --intermission
"$cli" console-bench --suite intermission --model-on --core "$core" \
  --capture build/intermission-live.png --late-capture build/intermission-live-cabaret.png
"$cli" console-bench --suite intermission --fixture-model --core "$core"
```

### Five-piece long set

Build with `--long-set` to give the emcee a longer tag. The usual A still
delivers the immediate house line. Y starts the five-piece tag. A **WORDS**
meter on its own row gains a diamond for each completed piece while the
next piece is running. The final line replaces the meter. The
room and hat controls keep working, including after four decisions when
one word remains. The checkpoint fits the same 512 KiB FastROM, 128 KiB
WRAM and 2 KiB SRAM as the short version.

| The fourth piece has landed | A late-room tag |
| --- | --- |
| ![The matinee's waiting emcee with four diamonds on the WORDS meter above the controller hints](screens/intermission-long-wait.png) | ![The emcee tells Last Train Cabaret that the clock named the day](screens/intermission-long-clock.png) |

| Setup | Five pinned-model IDs | On-stage tag | Snes9x VBlanks |
| --- | --- | --- | ---: |
| Snail mail | 370, 262, 394, 311, 374 | BIG SNAIL SAW HER FRIEND | 7,005 |
| Moth light | 376, 284, 381, 311, 357 | LITTLE MOTH HAD HER MOM | 6,990 |
| My bag was | 291, 268, 395, 265, 328 | THE BAG NAMED THE DAY | 6,350 |
| My clock was | 291, 280, 395, 265, 328 | THE CLOCK NAMED THE DAY | 6,982 |

The selected noun still uses its first tokenizer piece and a room-owned
completion. The remaining three decisions select whole words from a finite
grammar. Each winner feeds the next model position. The two late-room
setups chose the same final three words. Curated vocabulary keeps the
result in its room and allows a recognizable callback, while giving up
free-form prose. At nominal 60 fields per second, this long choice takes
about 106 to 117 seconds. All four examples finish under the same 8,192-field
deadline. The bench measures the full wait separately for the strong authored
and deliberately swapped lines, checks the ten competing logits, every final
classifier output and every visited cache row, and compares rendered captions.
A four-word progress display and fourth-piece cancellation are also checked
directly in the emulator.

```sh
"$cli" build --target intermission-club --model-on --long-set --out build/intermission-long.sfc
"$cli" rom-check build/intermission-long.sfc --intermission
"$cli" console-bench --suite intermission --model-on --long-set --core "$core" \
  --late-capture build/intermission-long-clock.png --wait-capture build/intermission-long-wait.png
```

Version 2 keeps the original 33-byte word record at the front of each
64-byte slot. It uses 27 more bytes for a room marker, generation and facts,
nine literal token low bytes, and complementary copies of the payload.
The validated suffix vocabularies all have bit eight set, so the low byte
identifies the exact tokenizer ID. A damaged suffix leaves a readable
two-piece tag. Reprise restores all five original selections from a valid
long record. The cross-edition bench opens a long save in the ordinary short ROM and
opens a genuine short save in the long ROM. In both directions it recovers
the same original token pair. The three-scenario power-cut replay checks
216 individual native SRAM stores. Packing the four upper stage maps as 19 rows per layer
makes room in the game bank. The two-piece edition packs its maps the same
way to fit the callback menu and the set list page numbers. The cartridge clears the omitted rows in VRAM
during the forced-blank room transition. The 38,912 independently composed
stage pixels still match the source art.

Pinned long-cartridge SHA-256
`706196f804c5482cecc09b53dd23cd1e76f675a5091e227fce41917c085746c5`.

The live NMI handler falls through to its return and omits the generic B path, which the club handler never reaches. The whole handler now fits the 256-byte window that `rom-check` reads for multiplier-latch writes. The earlier long image, `edde6c48...`, failed that preflight. Both live editions matched their previous replays and published Snes9x captures after the change.

### Blind encore test

```sh
"$cli" console-bench --suite intermission --model-on --core "$core" \
  --auditions build/intermission-auditions --audition-order 1
```

Add `--long-set` to audition the longer script. Choose a fresh output directory. The checked kit includes three 512 KiB
cartridges under neutral labels, twelve native tag frames, a play card,
a blank ballot and a separate reveal key. Each premise has three trials.
Follow the order in the ballot. Roll the order from 1 through 6 for successive
participants to vary the condition behind each cartridge label. A participant
can answer whether they want another set before learning which tag they
played. Record whether the rating came from actual play or the shorter
frame-only reading. A rendered frame has no sound or wait. The kit is
local and the blank ballot contains no participant identifiers.

The authored, two-piece and five-piece boards all use 2 KiB of battery SRAM. The version 1 live board keeps the
authored facts at the same addresses and adds four 33-byte word records
64 bytes apart beginning at `$70:0040`. Each binds the room, generation,
three facts and up to three actual token pairs. The word record is finished
before the primary commit publishes the new generation. A stale, torn or
foreign word record leaves the room's valid authored facts readable. Only
IDs in that room's two finite lists can recover a stored line. The bench
traces 44 native SRAM stores per save and reboots at 132 cuts across a
generated save, an overwrite of the original matinee slot and a late-room
record above SRAM byte 255. It checks the other room's active record
during overwrites. Another authored performance must leave the generated
line on the previous page, where the player can bring it back on stage and
earn an encore without running the model again.

The live replay checks both token IDs, four candidate scores, all 512 final
logits and all five layers' visited KV records against the independent
integer reference. It also interrupts before the first word and after it,
changes rooms during inference, and checks that the original prompt, partial
output and cached rows disappeared. The ordinary room switch still cuts an
audible applause sample. The primary acceptance evidence is controller and
emulator output. Listener preference and physical console behavior remain
unmeasured.

[Native performance](../examples/intermission_club/club.s) |
[Set list format](../examples/intermission_club/club_list.inc) |
[Two-core replay](../tools/tokens4snes-cli/src/club.rs) |
[Live controls and comparisons](../tools/tokens4snes-cli/src/club_live.rs) |
[Game issue](https://github.com/pueo-labs/tokens4snes/issues/9)
