# Super Pulse Deck

**Night Ferry** is an eight-bar live groove for a stock 32 KiB SlowROM cartridge. It starts playing as soon as the sampler is ready. The four rows show the kick, plucked bass, metal tick and pitched glass. The moving column is the sixteenth note you are hearing. The eight lamps above it show where you are in the phrase.

![Night Ferry performing a glass answer with the bass pinned](previews/pulse-deck.png)

| Controller | What you hear |
| --- | --- |
| A | Queue an answer for the next downbeat. The glass moves into the spaces between the beats. An unpinned bass answers a fifth higher on two steps. |
| B | Queue the original voicing. Press this before the downbeat to cancel an audition. A pinned bass keeps its current part. |
| X | Pin or release the bass you are hearing. The PIN lamp follows the switch immediately. |
| Left / Right | Queue House or Break. House leans on the half-bar kick. Break displaces the kick and metal ticks against the same bass pulse. |
| Start | Return to bar one on the next downbeat. QUEUED lights at once and goes dark when bar one sounds. The clock keeps running. |

Try pinning the bass with X, then pressing A just before the end of a bar. The QUEUED lamp comes on. At the downbeat it goes dark and the ANSWER lamp comes on. Listen for the change on the right while the bass holds its part. Press B to hear the original against the same rhythm. The [captured controller performance](audio/pulse-deck.wav) also includes an unpinned answer, an undo and a restart.

## Build and replay

From the repository root:

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target pulse-deck
"$cli" pulse-check --core /path/to/core_libretro.so --capture build/deck.png --wav build/deck.wav
```

The build produces `build/pulse-deck.sfc` without model files. A separate native SPC700 program reads its own timer, selects pitches and keys four finite BRR samples on the S-DSP. Timer 0 divides the nominal 8 kHz input by 125. Eight 64 Hz ticks make one sixteenth, for 120 BPM. Eight bars contain 128 steps. The 65816 reads the joypad and draws the SPC's committed state in Mode 1. An epoch on the audio ports publishes a complete requested voicing. The SPC applies the last accepted request on a bar boundary. [S-SMP timer and ports](https://snes.nesdev.org/wiki/S-SMP) · [S-DSP registers](https://snes.nesdev.org/wiki/S-DSP_registers)

The score and samples are original. The 6,000-byte audio RAM upload includes 2,160 BRR bytes, including one silent END block for each instrument. The remaining space holds code, the directory, control and pitch tables, and padding. Voices use dry stereo. The original and Glass Echo editions need no SRAM. The linker rejects a graphics or audio image that reaches the cartridge header. The NES sibling puts its synthesizer in the NMI; the SNES composition keeps playing on its independent sound processor. [NES counterpart](https://github.com/pueo-labs/Tokens4NES/tree/main/examples/pulse_deck)

## Emulator receipts

The replay holds the score and renderer fixed and compares actual stereo PCM against an untouched performance on the same core. Pinning leaves the kick, bass and metal tick intact, while the glass answers on the right. Undo restores the original mix after the previous notes finish ringing. An independent route changes to Break and back, then cancels a pending edit before it can sound. Nine framebuffer checks cover the committed and queued lamps, a queued restart, the bass pin, groove selection, bar number and every step cell. The title strip and part names are compared pixel for pixel with the original faceplate. An uninterrupted 1,150-frame run follows all eight bars and the natural wrap into the next phrase.

Both emulators executed ROM SHA256 `4cb7ba0a8f28bf087e574fbe0cb9390b05bbc729261c307efa27b13fc2e9bbcb`. The 590-frame edit route recorded 78 consecutive steps. Its four downbeat commits fell at game frames 122, 242, 362 and 482. Ten downbeats across the edit and genre routes passed the stereo energy check, including the restart. An oversized 24 KiB audio-bank control failed linking against the same header reservation.

| Exact changed PCM samples, left / right | Snes9x | Mesen-S |
| --- | ---: | ---: |
| Pinned bass, glass answer | 0 / 12,530 | 0 / 12,291 |
| Original after undo and release | 0 / 0 | 0 / 0 |
| Unpinned bass and glass answer | 8,105 / 18,256 | 8,098 / 18,077 |
| Break groove against House | 12,799 / 12,826 | 12,667 / 12,680 |

Each comparison uses its own interior window on the same core. The pending-command and cancelled-genre windows allow up to two least-significant PCM counts while the SPC services the mailbox. The linked 9.81-second Snes9x WAV contains 314,466 stereo pairs at 32,040 Hz. No phase or sample alignment between different emulators is assumed.

**Remaining model work.** This build plays authored material. Issue #13 still calls for a stock model director, replay of the same generated token IDs against Rust while this sequencer runs, and a listening comparison against the authored answers. The presented replay covers emulation. Physical playback can be checked later. [Pulse Deck issue](https://github.com/pueo-labs/tokens4snes/issues/13)

## Glass echo on the ferry

Build with `build --target pulse-deck --echo`. The faceplate reads GLASS ECHO beside the score title. On this edition the glass part returns once in the right speaker, 32 ms after its original note. The kick, bass and hat stay dry. The SPC700 enables the effect at score step four, after the new echo delay has settled. The uploader clears a dedicated 4,096-byte stereo buffer at $2000 through $2FFF before playback. The cartridge uses zero feedback, a single positive FIR tap, and routes only voice three to the echo bus. [Listen to the opening bars](audio/pulse-glass-echo.wav) · [DSP register definitions and startup timing](https://snes.nesdev.org/wiki/S-DSP_registers)

Run `pulse-check --echo --core <libretro.so>` on the 32 KiB cartridge with SHA-256 `47bf2fecc6f50afb6fe946171314d8702d91fbc1ce1cca46587e5364ebd9c8f5`. One control disables the glass send. A second also removes the glass instrument from every score row, allowing the bench to isolate its dry waveform. Each core reproduced the same 21 step reports across all three boots. The isolated return correlated with the dry waveform at a lag of 1,024 output sample pairs (1.00000 on both cores, rounded to five decimals). At zero lag the correlations were -0.00478 on Snes9x and -0.00412 on Mesen-S. In the comparison window the left speaker had zero samples differing by more than two PCM counts. The right speaker had 2,601 on Snes9x and 2,599 on Mesen-S. The original dry build and its recorded performance remain reproducible.

## Jam

![Night Ferry Jam with a second phrase over a looping answer](previews/pulse-jam.png)

[Hear a call, a reply and a duet](audio/pulse-jam.wav). The left speaker plays your mallet. The right speaker plays the Pilot's reed. Both parts sit over the four original Night Ferry voices.

1. Tap **Down**, **Y**, then **Up** in one bar. Leave a little space between them. Short, medium and tall lights on YOU show the three pitches.
2. Rest for a bar. The Pilot keeps the rhythm and turns the rising phrase into a falling one. The PILOT row shows what sounded. Each column keeps its last light until the playhead comes around again.
3. Press **R** during the answer. At the next downbeat the R lamp lights and the reply repeats. Play over it. If the Pilot is silent, R can also catch the phrase you are playing.
4. Press **B** to cancel before a reply starts or release the loop at the next downbeat. B also queues the original accompaniment, respecting the bass pin. Play your next call after that downbeat.

A held key gives one note. Two different taps before a sixteenth use the last tap. Simultaneous note keys are ignored. The separate A accompaniment, X bass pin, Left and Right groove choices and Start restart still work. A loop stays live until cleared or powered off. To keep the Pilot part, press Select.

```sh
"$cli" build --target pulse-deck --jam
"$cli" pulse-check --jam --core /path/to/core_libretro.so --capture build/jam.png --wav build/jam.wav
```

Open `build/pulse-deck-jam.sfc` or kit image 40. The Jam and Glass Echo editions are separate. Jam uses a fixed musical rule and needs no checkpoint. The replay compares a pinned performance with an untouched run on the same core. It checks step order, the sixteenth grid, both note rows, the loop lamp, stereo differences, cancellation and return to the original mix. The [audio and memory layout](math.md#pulse-deck-jam) describes the two alternating bars.

On both cores, the 590-field replay of ROM `c89e71763d8d90f7811de4a86991260576232409f38db08a511183a3d71faa9a` logged 77 successive steps. Counts below are samples differing from the untouched performance by more than two PCM counts. The second call overlaps the held reply.

| Jam passage | Snes9x left / right | Mesen-S left / right |
| --- | ---: | ---: |
| First call | 6,046 / 0 | 6,024 / 0 |
| Pilot reply | 0 / 5,030 | 0 / 5,004 |
| Duet | 7,718 / 5,030 | 7,699 / 5,004 |
| After clear | 0 / 0 | 0 / 0 |

### Keep a favorite answer

Release other buttons and tap **Select** to arm a first save. If a reply already exists, release Select and press it again at REPLACE to arm a replacement. B dismisses the question without clearing the live loop. The question expires after 180 controller fields. The SAVED lamp glows amber until the last step of a nonempty Pilot bar, then turns green. The saved part is the 16-step reed melody, including its rests. You can arm it during your call. Once armed, press Select to disarm it. Silence leaves the last saved reply intact.

**L** brings the saved part back. The lamp turns amber during transfer. The R lamp shows when looping starts at the next bar boundary after transfer. Try changing from House to Break underneath the same melody. **B** cancels an armed save or a pending recall and releases the loop at the boundary. It leaves the battery intact.

Jam remembers one reply on a 2 KiB battery. Your mallet improvisation, groove, bass pin and transport position remain session controls. [Export a MIDI file, share a single reply or restore a backup](save-format.md#pulse-deck-jam).
