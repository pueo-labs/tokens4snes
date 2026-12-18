# Cartridge saves on a computer

For music, see [Pulse Deck Jam](#pulse-deck-jam) or [Afterimage Sessions](#afterimage-sessions). For the newer unified 8 KiB / 32 KiB `T4S Slot v1` save journal (`saves` / `save-slots`, `#82`) used by Scene Composer recipes, Idea Machine pitches, and opt-in Good Measure favorites (`#198`), see [docs/save-slots.md](save-slots.md).

## Low Water

Keep the 2,048-byte battery with its own cartridge. Records start at file offsets 0x100 and 0x110, corresponding to $70:0100 and $70:0110 in [LoROM SRAM](https://snes.nesdev.org/wiki/Memory_map). The descriptor at $00:FF90 uses layout kind 10. Each record contains `LW`, version 1, an eight-bit serial, the [year path](math.md#low-water-village-10), CRC-16/CCITT over the first five bytes (initial $FFFF, polynomial $1021, low byte first) and an $A5 marker.

An odd serial goes in the first slot, an even serial in the second. Clear the target marker, write seven bytes and commit the marker last. The other slot stays intact. A valid path is 1 through 31. Choose the newer serial by signed eight-bit difference, including 255 to 0. With no valid slot the village opens in spring. Browsing and cancelling leave the battery alone. Starting a new year requires explicit confirmation.

## Morning Ferry

Use a separate 32 KiB battery. The two MF01 pages at 0x0000 and 0x1000 hold a deterministic relay, the selected sender and topic. Only committed checkpoints survive power loss. Undo is volatile. See the [record bounds and CRC](math.md#assistant-recipes-recurrent-state-two-copy-sram-runtime-and-morning-ferry-142-143-145-76-149-150-90-158).


## Pair a save with its game

TURTLE, Postcard Harbor, Pulse Deck Jam and Afterimage Sessions all use 2,048-byte batteries. The same file size does not make them interchangeable. Keep a copy of the original before importing or moving a save.

**OTHER GAME SAVE** means a cartridge recognized another game's journal and blocked writing. You can still play. Close the emulator, preserve the file and pair it with the correct cartridge. Give each game its own battery file.

The [cartridge check](../src/creative_battery.inc) reads the two-byte marker and version at offsets 0 and 1,024. It recognizes the three creative games' version 1 headers, even on a page with a damaged checksum. A cleared commit marker still permits the normal interrupted-write recovery. This check cannot identify unrelated formats or a file whose identifying bytes have been lost.

The pond uses two smaller slots at offsets 0 and 16. The other three cartridges protect the first slot by its version 1 marker. When only the second slot survives, they use [TURTLE's reader](../src/pond_slot.inc) to check the marker, observation IDs and five inverse bytes. Offset 16 also falls inside a postcard or song, so a valid page from the current game takes precedence over a match there. The check can miss a damaged second slot if the first marker is gone.

Press the save button by itself. Use X for a postcard, Select for a reply, Up for a finished mix or Start for a pond visit. Release the button before confirming a replacement.

## Postcard Harbor on a computer

Save a print with X in Postcard Harbor or its turntable edition. Close the emulator so it finishes writing the battery, then work on a copy of the 2,048-byte `.srm`. An emulator save state contains more than battery RAM and will not work here.

```sh
"$cli" save export picture.srm postcards
"$cli" save import postcards/gallery.t4s restored.srm
cmp picture.srm restored.srm
```

Use a new export directory and a new restore filename. Neither command overwrites an existing destination. Both run offline without a ROM, model, emulator or additional library. The directory contains one set of files per saved print, newest first.

| File | Purpose |
| --- | --- |
| `card-1.png` | The 256 by 192 artwork, with the caption and controls cropped out. |
| `card-1.txt` | The complete caption bytes, including any part that did not fit on screen. No newline is added. |
| `card-1.srm` | A separate battery with just this print and its caption. To open it, use a separate copy of the cartridge with this battery, boot and press Y. |
| `gallery.t4s` | Private backup of the whole battery. Import restores the original bytes, including the other journal page and any unused space. |

**Share only the files you mean to share.** The PNG contains no caption. The single-card battery includes the selected caption and zeros the other slots, unused caption space and second page. The backup can contain previous cards and deleted text. Editing a PNG or caption does not change a battery. Import accepts only the backup.

## Cartridge layout

The [native writer and reader](../src/picture_gallery.inc) use two 1,024-byte pages at offsets 0 and 1,024. All multibyte fields are little endian. The cartridge invalidates the inactive page first and writes its commit marker last.

| Page offset | Bytes | Value |
| --- | --- | --- |
| 0 | 1 | Commit marker `$A7` |
| 1 | 1 | Format version 1 |
| 2 | 2 | Generation modulo 65,536 |
| 4 | 1 | Occupied count from 1 to 3 |
| 5 | 774 | Three 258-byte records in reverse save order |
| 779 | 2 | CRC-16/CCITT over bytes 1 through 778, initial `$FFFF`, polynomial `$1021`, no reflection or final XOR |
| 781 | 243 | Unused |

Each record starts with caption length (1 to 64) and palette (0 or 1), then 64 bytes of caption storage and 192 ink indices (0 to 3) in 16 columns and 12 rows. Each cell covers 16 by 16 pixels. Only occupied records are interpreted. The CRC covers all three records.

The reader rejects pages with invalid metadata, checksums or occupied records. If both pages are valid it selects the second only when its generation immediately follows the first, including wrap from 65,535 to zero. Otherwise the first wins. An empty battery or two broken pages produce an error before export.

The host backup begins with the ASCII bytes `T4SNES-PICTURE-1` and one LF, then the 32-byte binary SHA-256 digest of the battery followed by the battery itself. Import checks the length, tag, digest and gallery before creating the output file. SHA-256 detects accidental changes. It cannot identify who made a save.

## Replay evidence

The picture benchmark saves four prints on one cartridge, exports the journal, restores it byte for byte and cold-boots the middle retained print alone. It compares the rendered artwork with the emulator viewport at rows 16 through 207. The same per-channel tolerance of eight as the cartridge screen test accommodates the cores' five-bit color expansion. The reader is also checked against an interrupted write and damaged pages. These are emulator tests. Other games use different formats.

## Pulse Deck Jam

Press Select while playing. If REPLACE appears, release and press Select again to confirm or B to cancel. Wait for the SAVED lamp to turn amber and then green. Close the emulator to flush its battery file. Use new destination names for each export and restore.

```sh
"$cli" save export 40-pulse-deck-jam.srm my-tune
"$cli" save import my-tune/reply.t4s restored.srm
cmp 40-pulse-deck-jam.srm restored.srm
```

- **reply.mid** plays the reed melody in a MIDI player. It uses the nearest equal-tempered pitches and a clarinet sound. At 120 BPM each sixteenth lasts 24 ticks, with a 12-tick gate. Rests count toward the full bar.
- **reply.srm** contains only that melody at generation one on an otherwise zeroed battery. Open it alongside a separate copy of Jam under the same base name and press L.
- **reply.t4s** is private. It holds the ASCII string `T4SNES-REPLY-1` and LF, the 32-byte SHA-256 digest and all 2,048 battery bytes including the older reply and unused space. Import checks the header, length, digest and journal before restoring the exact bytes.

The [65816 journal](../src/song_journal.inc) uses the same page offsets, generation rule and CRC polynomial as Postcard Harbor. Its tag and payload identify this edition separately. Neither reader treats the other cartridge as a supported older version.

| Page offset | Bytes | Meaning |
| --- | ---: | --- |
| 0 | 1 | Commit marker `$D5` |
| 1 | 1 | Format version 1 |
| 2 | 2 | Little-endian generation modulo 65,536 |
| 4 | 4 | Item 2, generator 1, model 0, length 16 |
| 8 | 16 | One index per step, 0 rest, 1 high, 2 middle, 3 low |
| 24 | 2 | Little-endian CRC-16/CCITT over bytes 1 through 23, initial `$FFFF` |
| 26 | 998 | Unused |

A silent or out-of-range record is invalid. The writer clears the inactive tag, writes offsets 1 through 25, then commits the tag. The replay reconstructs each of the 26 intermediate states and cold-boots the cartridge on each. It checks the old melody, the newly committed one, the exported melody, recall after the eight-bar wrap, and cancellation during transfer. These are emulator tests.

## Afterimage Sessions

Use a copy of the 2,048-byte battery after closing the emulator. Keep the backup private. It contains both pages, including the previous mix and unused bytes. The output directory and restored file must be new.

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" save export 24-afterimage-sessions.srm river
"$cli" save import river/mix.t4s restored.srm
```

Share `river/mix.srm` to replay the performance with Down on another copy of image 24. This file contains one generation and zero padding. Share `river/mix.mid` to listen with MIDI instruments. It preserves the 100 BPM tempo, swing, attacks and solo choices, with separate pianos, bass and percussion. Timbres and note lengths are approximations. The original samples and envelopes play on the cartridge.

The [song journal](../src/song_journal.inc) and [mix recorder](../examples/afterimage_sessions/mix.inc) store one finished take. Each 1,024-byte page has the following fields.

| Offset | Bytes | Meaning |
| --- | --- | --- |
| 0 | 1 | Commit marker `$D6` |
| 1 | 1 | Format version 1 |
| 2 | 2 | Little-endian generation modulo 65,536 |
| 4 | 4 | Item 2, generator 2, model 0, length 65 |
| 8 | 1 | 1 early, 2 late, 3 Glass Ferry |
| 9 | 64 | 256 two-bit choices in step order, earliest in bits 0 and 1. 0 full, 1 rhythm, 2 piano, 3 bass |
| 73 | 2 | Little-endian CRC-16/CCITT over bytes 1 through 72, initial `$FFFF` |
| 75 | 949 | Unused |

The inactive page loses its marker before the body is written and regains it last. Page two wins if it is the only valid page or its generation is exactly one ahead of page one, including a wrap to zero. The private archive begins with `T4SNES-MIX-1` and a line feed, then a 32-byte SHA-256 digest of the entire battery followed by the battery itself. Unknown versions and mixed valid journal types fail export.

## East Pier souvenirs

The Last Waltz and both Ferry Post editions use the same small area of their own 2 KiB batteries. Leave each cartridge paired with its own save. These are permanent unlocks, separate from the route record in bytes 0 through 55.

| Decimal offset | Signature | Meaning |
| --- | --- | --- |
| 64 | `4E B1` | Nell |
| 66 | `42 BD` | Bo |
| 68 | `57 A8` | Whole pier |
| 70 | `53 AC` | Seal |
| 72 | `47 B8` | Gull |
| 74 | `43 BC` | Cat |

Each signature is a fixed letter followed by its bitwise complement. A completion writes just its own two bytes. A missing or damaged pair leaves that reward unclaimed. The matinee requires all three animal signatures. There is no shared count to repair. These marks do not authenticate a save or protect against a coincidental match in arbitrary data. An older battery with blank animal slots keeps its dance stamps and can start Moon Post immediately on reaching the pier.
