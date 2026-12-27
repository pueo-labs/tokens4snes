# A Good Measure

Put the controller down and watch Matt, a red-bearded guitarist in
wire glasses, a plain rust shirt and brown pants, write a song. He opens his
notebook in the home studio and works through it one page at a time: a
topic, a title, a key and a feel, the chords, a hook lick and a melody, the
words, and a read-back where he fixes what does not rhyme. Then he takes the
song outside and plays it for the neighbors under the string lights, with
the words on screen as he sings them. When the applause dies down he goes
back inside and starts the next one.

If you want, hand him an idea. Press X for the idea card and give him a
topic word, or press Y on the card and hum a short lick with the pad. He
runs with it.

He keeps three guitars on the studio rack: a steel-string acoustic, a lake
blue offset electric he plays clean, and an oxblood single-cut he plays
through the drive. When the KEY AND FEEL page opens he takes the song's
guitar down, its hook stays empty, and he carries it out to the yard.

Cozy mode is on at power-on: when the song is ready he walks out and plays
it. Press R to turn it off, and the last notebook page waits with READY FOR
THE CONCERT? until you press A. A on that page takes him outside early in
either mode.

**The notebook**

![A seated guitarist in a lamp-lit studio. The panel below reads PAGE 4  CHORDS with the verse and chorus chords](previews/measure-studio.png)

**The backyard**

![The guitarist on a small wooden stage under string lights, with twelve neighbors clapping on the lawn and the chorus line lit gold as he sings it](previews/measure-yard.png)

[Listen to four bars of a chorus](audio/measure-session.wav). The recording is
the unedited stereo output of Snes9x 1.63, cut from the first song the
cartridge writes on a cold boot.

## What he does

Each song follows the same notebook. The pages stay up for about three
seconds each; the chord and lick pages also play a short audition.

| Page | What appears |
| --- | --- |
| Topic | The topic, and whether it was his idea, your word or your lick. A lick that climbs, falls or stays level points to a pair of topics. |
| Title | One of three titles that belong to the topic. |
| Key and feel | Steel string strum, clean electric picking or driven electric chugs, the key and the tempo. |
| Chords | The verse and chorus progressions, strummed once each. |
| Melody and lick | The hook lick as note names, and the verse and chorus tunes. The hook opens every chorus. |
| Words to the tune | The chorus hook and the first verse line. Every line has one note per syllable. |
| Read it back | One page for each rhyme that missed and the line that replaced it, or EVERY RHYME LANDS. If the chorus sits under the verse he lifts it. |
| Take it outside | The title and the song's length. With cozy mode off, READY FOR THE CONCERT? and A TAKE IT OUTSIDE. |

The song itself has an intro on the hook lick, two verses, three choruses
(four for a driven song), a bridge with a guitar solo, and an outro that
lands on the home chord. Over 2,000 seeds his own songs ran from 2 minutes
17 seconds to 3 minutes 10 seconds. The panel shows the title, the line being sung with the sung
syllables in gold, the next line in dusk blue, and the section and chord.
The neighbors sway through the verses, clap in the choruses and cheer for
the solo and at the end. Matt's mouth stays closed until he sings: it opens on each sung note of
a verse or chorus and closes between notes and through the licks and the
solo.

| When | Controller action |
| --- | --- |
| Outside the tape deck | Start rests or wakes him. Resting stops the band and dims the room. Waking starts a new song. |
| Awake outside the tape deck | R switches cozy mode. The panel says COZY ON  HE PLAYS WHEN READY or COZY OFF  HE ASKS FIRST for a few seconds. |
| Last notebook page | A takes the song outside. With cozy mode off the page waits for it. |
| Writing or playing | X opens the idea card. Left and Right choose a topic word, A hands it over and B closes the card. Y switches to humming. |
| Humming | Down, Left, Up and Right hum four notes of the scale, one per eighth note, up to eight. A hands it over. Y switches back to a word. |
| In the notebook | Select opens the songbook. Select steps back through the last four songs, A plays one outside, X plays a studio tape and B closes the book. |
| Studio tape | B stops and returns to the same songbook entry. Other buttons stay quiet until the take ends. |

An idea handed over in the studio starts a new song at once. During a
performance the band finishes first, the footer reads NEXT SONG   YOUR IDEA,
and the next notebook starts from it.

**Record a take**

![Porch Light On cassette with the running bar counter](previews/measure-tape.png)

Connect a recorder to the audio output, press Select in the notebook and choose a song. Start recording before pressing X. The cassette gives you 120 fields of lead-in, about two seconds at 60 Hz. The full concert score plays through the close studio mix. The bar number follows the SPC700. The picture stays still and there are no crowd or menu sounds. After the final chord the score includes two rest bars. The deck holds another 180 quiet fields before returning to the book. Your notebook draft stays put.

**Your word**

![The idea card showing the word STARS between brackets, with its topic line beneath](previews/measure-idea-word.png)

**Your lick**

![The idea card showing five hummed notes, A D A E C](previews/measure-idea-lick.png)

![The room dimmed while the guitarist rests, with THE ROOM IS RESTING on the panel](previews/measure-rest.png)

## How the song is made

Every stage on the default 256 KiB cartridge is a rule, and the footer says
so: RULE WRITER   MODEL OFF. No trained model runs on the default volatile
cartridge; the Wave 16B lyric-fix scorer (`#83`, `#200`), an integer table with hand-authored weights and no fitting step, blind-listening
pack builder (`song-listen-pack`, `#42`), and opt-in 2-slot `T4S Slot v1`
battery favorites harness (`#198`) are verified separately via
`song-writer-check` while keeping the shipped default ROM volatile pending `#171`.
[Songwriter on the 65816](../examples/good_measure/writer.inc) |
[Rust reference](../tools/tokens4snes-cli/src/measure_song.rs) |
[Word lists](../tools/tokens4snes-cli/src/measure_words.rs)

1. **Seed.** A cold boot starts from seed `$ACE1`. Each song continues the
   same 16-bit Galois LFSR (taps `$B400`), so the next song follows from the
   last. A draw in 0..n takes the low byte of the next state times n, and
   keeps the high byte of the product from the 65816 multiplier.
2. **Topic and title.** Six topics (rain, the road, home, the river, the
   stars and the kitchen) each have a card word, two feels to choose from,
   three titles and 23 lyric lines. A hummed lick picks its topic pair from
   its first and last notes.
3. **Feel, key and tempo.** Each feel has five keys that sit well on its
   guitar and a tempo range.
4. **Chords.** Four-bar verse and chorus progressions come from short
   lists per feel, and the bridge from three more. Driven songs play power
   chords.
5. **Melody.** Verse, chorus and bridge tunes are contours over nine
   degrees of the major pentatonic scale. The hook lick is either one of
   three one-bar rhythms on the chorus contour, or your hummed notes, and it
   opens every chorus. Each lyric line gets one note per syllable on a
   rhythm chosen by its syllable count. Strong beats and the last syllable
   move to the nearest chord tone, and the answering second and fourth
   lines come home to the tonic.
6. **Words.** The draft picks lines without checking them: free lines for
   the first and third lines of a verse and lines from rhyme sets for the
   second and fourth. The chorus opens with the title hook.
7. **Read it back.** Four rhyme checks (both verses, the chorus and the
   bridge) and one lift check. A missed rhyme is fixed by the smallest
   rewrite: swap the second line for an unused partner of the first, or
   failing that, the first for a partner of the second. A chorus whose
   highest note does not climb above the verse is raised by up to the
   difference.
8. **Arrange and play.** A form template for each feel names every bar's
   strum, drum and bass patterns and dynamics. The 65816 compiles the recipe
   into a 578-byte song image and sends it to the sound CPU, which plays
   every bar on its own timer and reports bar, sixteenth step and melody
   onsets back for the karaoke.

Each stage stores its choice in a 48-byte recipe record, laid out for the
session songbook and for issue #82 to adopt for saves:

| Bytes | Field |
| --- | --- |
| 0 | Record version, 1 |
| 1 | Source: 0 his idea, 1 your word, 2 your lick |
| 2-3 | Seed, little-endian |
| 4-8 | Topic, title, feel, key, ticks per sixteenth |
| 9-11 | Verse, chorus and bridge progressions |
| 12-15 | Verse, chorus and bridge contours, chorus lift |
| 16-26 | Lick note count, onset mask (2 bytes), up to eight degrees |
| 27-39 | Lyric line numbers: two verses of four, chorus lines 2 to 4, two bridge lines |
| 40-41 | Revision count and the last check that failed |
| 42-47 | Zero |

The record holds no text and no notes. Replaying it through the compiler
reproduces the performance exactly; the encore does that. The songbook is
a ring of the last four records in powered WRAM. The cartridge has no SRAM,
by design for this title, so songs last for the session (#40, #82).

Any stage can be swapped for a learned one without changing the compiler, band,
or screens. Wave 16B (`#83`, `#42`, `#200`, `#198`, PR `#235`) landed the
`t4s-pkg-v1` family 6 song writer, 16 runtime-hooked Matt notebook poses,
`song-listen-pack --out <dir>` equal-loudness blind-listening pack builder, and
an opt-in `T4S Slot v1` 2-slot battery favorites bench (`song-writer-check`).
On the default volatile cartridge, the footer keeps saying MODEL OFF until
blind listening beats the rule writer and `#171` approves any default change.

## The band

The sound CPU owns the time. Timer 0 ticks every 2 ms and each sixteenth note
lasts the song's tempo in ticks: 66 to 104, which is 72 to 113 beats per
minute. [SPC700 band driver](../src/audio/measure_band.spcasm) |
[Samples and tables](../tools/tokens4snes-cli/src/measure_band.rs) |
[SPC700 assembler](../tools/tokens4snes-cli/src/spc700.rs)

- **Guitars.** All eleven BRR samples are synthesized by the Rust builder,
  with no recorded audio. The steel string and clean electric guitars use
  Karplus-Strong plucked strings with a pick-position comb, body
  resonances and, for the electric, a pickup comb. The driven guitar adds a
  soft clipper and a speaker-cabinet lowpass. Each guitar has a low and a
  high sample whose attack is 192 ms, followed by one exact loop period.
- **Strums.** Five DSP voices strum each chord. The strings start 4 or 6 ms
  apart, downstrokes low to high and upstrokes high to low. Chugs are palm
  muted with a short release, and the last chord rings with a slow strum.
- **Voice.** The sung melody is a lead guitar on voice 6, centered and on
  top of the mix. The first note of every chorus slides up a whole step,
  and driven licks slide into leaps.
- **Bass and drums.** Voice 5 plays a synthesized bass on roots, fifths and
  octaves. Voice 7 plays kick, snare, hat, shaker, brushes and a crash, with
  fills at the end of each section.
- **Rooms.** The studio is dry and close. The backyard pans wider and adds
  more echo with a four-tap FIR on the 64 ms echo buffer.

The driver, the patterns, the pitch tables and the samples take 43,464
bytes of ARAM from `$0200`. The song image goes to `$1400` and the echo
buffer sits at `$C000`. The 65816 uploads the bank through the IPL in two
blocks at power-on, then talks to the driver through an acknowledged epoch
on port 0.

## Build and replay

Use the repository CLI and the path to a staged SNES libretro core.

```sh
"$CLI" build --target good-measure --out build/good-measure.sfc
"$CLI" console-bench --suite measure --core "$CORE" \
  --capture build/measure-studio.png --yard-capture build/measure-yard.png \
  --tape-capture build/measure-tape.png \
  --rest-capture build/measure-rest.png --wav build/measure-session.wav \
  --word-capture build/measure-idea-word.png \
  --lick-capture build/measure-idea-lick.png \
  --pages build/measure-pages --songs build/measure-songs
```

Choose fresh paths for captures and recordings. An existing file stops the export and keeps its previous contents.

`--pages` writes every notebook page, both idea cards, a chorus and the
applause for each route, plus the studio tape screen. `--songs` writes the three outdoor performances and `studio-tape.wav`, a dry take of PORCH LIGHT ON with its lead-in and three seconds after the last sample above 32 in either channel.

The cartridge is a 256 KiB (2 Mbit) SlowROM LoROM with no SRAM:
`7b4d67e9f56c07f1d8d31e2b63386d8330b892839b328c0128f0a6306ac83e92`.
Code and text are in bank 0, the two halves of the sound bank in banks 1
and 2, the songwriter's tables and words in bank 3, the 831 background tiles
in bank 4, and the maps, palettes and the 160 crowd sprite tiles in bank 5.
Banks 6 and 7 are fill.

The [studio drawing](../tools/tokens4snes-cli/src/measure_art.rs) uses
16 colors. The cool recessed panel separates Matt's rust shirt from the
wall, and the desk lamp leads the eye to the open notebook. The window,
lit apartments, lamp and woven rug use original pixel geometry. The same
palette also colors the cassette. The packed backgrounds, including the
cassette and lettering, take 26,592 bytes of the 32,768-byte tile bank.
The [long watch](watch-check.md) records the earlier room and retains
its original cartridge hash.

The bench plays the real cartridge in the core. It checks:

- **Three songs.** It plays the unattended first song (his idea) and the
  first song from each idea route. It reads the 65816's recipe and page
  list from work RAM and compares them byte for byte with the Rust
  reference. The compiled song image and both audition images get the same
  comparison.
- **Every page and card.** Each notebook page, both idea cards, the
  songbook and every yard picture are read back pixel by pixel against
  panel text built independently in Rust, in the right ink.
- **The words as sung.** At every sampled moment of the performance, the
  gold part of the sung line must end on a syllable.
- **The crowd.** Each of the twelve neighbors must show lit, colored pixels
  and no dark silhouette.
- **Length.** Each song must play within a second of its planned length.
- **The melody.** It listens for the sung melody in the PCM: on the notes
  that are not in the chord under them, the expected pitch must stand at
  least twice over both semitone neighbors. A copy of the cartridge with its
  scale table one semitone sharp sings every note wrong. On that copy the
  same listener must fail.
- **Rest, wake and the songbook.** Rest must go quiet and dim. Wake must
  write the next song. The songbook must replay the first song.
- **Studio tape.** Both the encore and tape must match the same 578-byte score. The bench checks the leader, bar counter, final chord, silence, peak, melody and still cassette artwork. It interrupts a second take with B and checks for quiet output and an intact draft.
- **Cozy mode.** R must show COZY OFF  HE ASKS FIRST. The last page must
  then hold READY FOR THE CONCERT? for 700 fields without going outside,
  and A must take him to the yard holding the song's guitar.

| Route | Song | Feel | Length | Pages | Melody heard (Snes9x / Mesen-S) | Peak (Snes9x / Mesen-S) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| His idea | PORCH LIGHT ON | Steel string | 169.4 s (2:49) | 10 | 84% / 84% of 43 | 24430 / 24690 |
| Word STARS | BIG DIPPER BLUES | Driven electric | 143.4 s (2:23) | 9 | 97% / 97% of 101 | 28801 / 30819 |
| Hummed lick | PUDDLE LIGHT | Clean electric | 149.4 s (2:29) | 9 | 91% / 91% of 47 | 25438 / 25459 |

The studio tape of PORCH LIGHT ON had a 2.050 s lead-in (peak 24101, melody 86% of 43) on Snes9x and a 2.049 s lead-in (peak 24150, melody 84% of 43) on Mesen-S. Both playback routes used score SHA-256 `233d6f06fd6b13c612d29ec901fbc1ea137d2f660ed5d2951460c5ad8419df12`.

The semitone-sharp control was heard on 7% of 43 of the same notes on both cores.
The pictures and the recording come from Snes9x 1.63. Both Snes9x and Mesen-S also verify the memory and VBlank budgets (`scene-budget-check` and `playtest-routes`): VRAM uses 33,760 of 65,536 bytes (zero overlap), OAM uses at most 12 sprites and 24 eight-pixel slivers per scanline (12 lit neighbors, 1,580 lit pixels), ARAM uses 43,464 bytes for the driver and 11 BRR samples plus 578 bytes for the compiled score and 2,048 bytes for echo (19,446 bytes free), SRAM is 0 bytes, and all 3,328 volatile WRAM session bytes (`$0000..$0cff`) boot identically under `zero`, `random:1` and `random:2`. Across 2,153 VBlanks through the studio-to-yard transition (yard field 2,247), the busiest frame (1,216 B room map + 32 B palette + 576 B panel + 544 B OAM + patches) spanned `225,51..244,168` (26,384 master clocks, 23,880 margin) on Snes9x and `225,52..244,169` (26,384 master clocks, 23,876 margin) on Mesen-S with zero overruns. The checks show that the notes, words and pages
are the ones the rules wrote. Whether the songs are good is for a listener
to decide; no listening study has been run yet (#41).

## Play with the cadence

The earlier two-room build is kept as an optional composition cartridge. It
compares a learned bass answer with an authored contour rule on a 2-bar
phrase. It has its own room art and score player.
[Cadence cartridge](../examples/good_measure/cadence_room.s) |
[Its builder and bench](../tools/tokens4snes-cli/src/measure_cadence.rs) |
[Its art](../tools/tokens4snes-cli/src/measure_cadence_art.rs) |
[Its score player](../src/audio/measure.spcasm)

The optional composition cartridge extends each studio take to two bars of
eighth notes. Listen once, press X to open the notebook, then press Left to
leave space or Right to ask the bass to answer. The musician plays the
whole phrase again. Compare the two versions of Rain on Tin below. Listen
for the first half of beat three in the second bar, about 2.3 seconds in.
Once you like a take, press A to keep it and A again to play it outside.
With the notebook open after a take, the footer shows the edit keys and,
on the line below, A KEEP and B TRY ANOTHER. The family hears the edit you
kept.

[Hear the bass answer](audio/measure-bass-answer.wav) |
[Hear the same guitarist leave space](audio/measure-leave-space.wav)

![Open studio notebook during the replay, with the bass answer on A shown beneath the guitarist](previews/measure-cadence.png)

The notebook starts with the fitted policy. Y cycles through the fitted
policy, the contour rule and the authored bass. Each audition uses the same
guitar notes, bass recording and pulse. The fitted policy reads the two
pickup notes and an earlier bass note from the finished performance. The
65816 adds six feature weights per candidate and picks a rest, G2 or A2.
Only the first eighth of bar two's third beat is editable. The SPC700
receives that event when it starts the next performance. The other fifteen
events, including the pickup and final silence, stay in the written score.

The Rust trainer fits an 84-byte perceptron table on twelve original two-bar
motifs. Six further motifs are reserved for checking the two requests.
Exact copies and transpositions are rejected across the ledger. The contour
rule leaves space on request. For a bass answer it chooses A2 after a rising
pickup, G2 after a fall, and the earlier bass pitch after a level pickup.
The authored comparison also leaves space when asked and otherwise plays the
pitch already on the page. [Scores and target edits](../test/measure/edits.tsv) |
[Training and comparisons](../tools/tokens4snes-cli/src/measure_policy.rs) |
[Cartridge chooser](../examples/good_measure/cadence.inc)

| Held-out request | Fitted | Contour rule | Authored |
| --- | ---: | ---: | ---: |
| Leave space | 6/6 | 6/6 | 6/6 |
| Bass answer | 6/6 | 6/6 | 1/6 |

These counts measure agreement with written targets. The fitted policy tied
the simple contour rule. Their Snes9x bass-answer WAVs are byte-identical
for both studio tunes, so the fitted policy stays an optional comparison. Rain gets an
A2 answer and Oak gets G2. The original written pitches were G2 and A2
respectively. Both rooms use one DSP voice. The composition build takes
2,208 bytes of ARAM, including the same two BRR instrument samples.

```sh
"$CLI" build --target good-measure --composition --out build/good-measure-composition.sfc
"$CLI" console-bench --suite measure --composition --core "$CORE" \
  --capture build/measure-cadence.png --wav build/measure-bass-answer.wav \
  --space-wav build/measure-leave-space.wav --auditions build/measure-listening
```

The 32 KiB composition cartridge has SHA-256
`9035f63d443c016f66f4f414309e18e379f6f8f3fb16184bc8c44334298ed4ea`.
Snes9x 1.63 and Mesen-S replayed all twelve combinations of released tune,
chooser and request. Before each edit they also checked the open notebook's
chooser line and both footer rows. The notebook capture and linked WAVs come from Snes9x. Four diagnostic score substitutions also render each remaining
held-out motif with both fitted edits. The listener checks the DSP audio
against every note and rest. Controls try to change a locked note, submit a
stale revision and play an invalid bass. Zeroing all weights separately tests
whether a legal but irrelevant proposal fails the musical target. Another
controller route takes the fitted keeper outside and checks the replay.

For a listening comparison, supply a fresh directory to `--auditions`.
Listen to the four numbered clips for Rain, then the four for Oak. Write
down which bass reply fits best, which clips sound alike and where the
musician leaves room. Open `reveal-after-listening.tsv` after recording
your choices. Each set contains the three policies' bass answers and one
space control. Human preference results have yet to be collected. This set covers one
thumbpicked style. Section returns, softer endings and a full song with a
recognizable recurring motif remain open in issue #42.

## Remaining work

- A human listening comparison of the three feels, of fixed against unfixed
  drafts (`#41`), and of the randomized `song-listen-pack` blind set (`#42`, `#83`).
- Owner decision (`#171`) on whether to promote the opt-in `#198` `T4S Slot v1`
  favorites edition or keep the default cartridge volatile (`#82`).
- Bigger word lists, more forms, and a key change for the last chorus.
- Audio timing under concurrent inference (#43).
[Game design](https://github.com/pueo-labs/tokens4snes/issues/40) |
[Art and listening](https://github.com/pueo-labs/tokens4snes/issues/41) |
[Composition comparison](https://github.com/pueo-labs/tokens4snes/issues/42) |
[Runtime and memory](https://github.com/pueo-labs/tokens4snes/issues/43)
