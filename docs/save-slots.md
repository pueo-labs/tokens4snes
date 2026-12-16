# Unified Save Slots (`T4S Slot v1`, #82)

Persistent Tokens4SNES cartridges store compact deterministic recipes in battery-backed SRAM rather than raw framebuffers or PCM audio. Because every generator is integer-deterministic and verified byte for byte, a saved recipe rebuilds the exact output on the console and on a PC.

## Supported SRAM boards and page geometry

| Board class | SNES header `$FFD8` | Total SRAM | Journal pages | Page size | Max active slots |
| --- | --- | ---: | ---: | ---: | ---: |
| Period LoROM / HiROM (8 KiB) | `$03` | 8,192 B | 2 (`$70:0000`, `$70:1000`) | 4,096 B | 16 |
| Period HiROM / ExHiROM (32 KiB) | `$05` | 32,768 B | 2 (`$B0:6000-$B1:7FFF`, `$B2:6000-$B3:7FFF`) | 16,384 B | 64 |

The shared 65816 journal implementation lives in [src/save_slots.inc](../src/save_slots.inc) (Mode-7 safe: zero writes to `$211B-$2120` or `$4202/$4203`) and is verified by [src/bench_save_slots.s](../src/bench_save_slots.s) and [save_slots.rs](../tools/tokens4snes-cli/src/save_slots.rs).

## Binary page and slot format

### Journal page layout (`page_bytes` = 4,096 or 16,384)

| Offset | Size | Field | Bounds / rule |
| --- | ---: | --- | --- |
| `0..4` | 4 B | `page_magic` | ASCII `"T4SS"` (`$54 $34 $53 $53`). Zeroed first before write; committed last. |
| `4` | 1 B | `format_version` | Must equal `1`. |
| `5` | 1 B | `slot_count` | `1..=16` on 8 KiB boards (`1..=64` on 32 KiB boards). |
| `6..8` | 2 B | `generation` | Unsigned 16-bit LE monotonic counter wrapping `$FFFF -> $0000`. |
| `8..10` | 2 B | `used_bytes` | Unsigned 16-bit LE offset of `page_crc16`; `21 <= used_bytes <= page_bytes - 2` and must equal exact end of last slot record. |
| `10..used_bytes` | variable | `slots[]` | Concatenated versioned slot records (`slot_count` records, zero unvalidated slack). |
| `used_bytes..+2` | 2 B | `page_crc16` | CRC-16 CCITT (poly `$1021`, init `$FFFF`) over `page[4..used_bytes]`. |

### Versioned slot record (`10 + payload_len` bytes)

| Offset | Size | Field | Bounds / rule |
| --- | ---: | --- | --- |
| `0..2` | 2 B | `slot_magic` | ASCII `"SL"` (`$53 $4C`). |
| `2` | 1 B | `item_type` | `1` = `PictureRecipe`, `2` = `SongRecipe`, `3` = `TextTokens`, `4` = `IdeaPitch`. |
| `3` | 1 B | `slot_version` | Must equal `1`. |
| `4..6` | 2 B | `model_version` | Unsigned 16-bit LE generator/model version (`CURRENT_MODEL_VERSION = 1`). Non-current versions remain readable and emit an explicit mismatch note on export. |
| `6..8` | 2 B | `payload_len` | Unsigned 16-bit LE; `1 <= payload_len <= 512`. |
| `8..8+len` | `len` B | `payload` | Item-type payload validated strictly with zero trailing bytes. |
| `8+len..+2` | 2 B | `slot_crc16` | CRC-16 CCITT (poly `$1021`, init `$FFFF`) over `slot[0..8+payload_len]`. |

### Item payload schemas and bounds

| `item_type` | Name | Payload bound | Payload layout | PC export artifacts |
| --- | --- | ---: | --- | --- |
| `1` | `PictureRecipe` | `<= 128 B` | `caption_len(1)` + `caption(1..=64)` + `seed(u16)` + `kit(0..=2)` + `flags(gallery:1, time:2)` + `n_items(1..=6)` + `(concept,count)*n` + `n_rels(0..=4)` + `(a,r,b)*n` (`a,b < n_items`) + `n_srels(0..=4)` + `(o,r)*n` (`o < n_items`) + `frames(u16)` | `slot-NN.png` (256x224 integer Scene Composer render), `slot-NN.txt`, portable `slot-NN.srm` |
| `2` | `SongRecipe` | `<= 512 B` | Generic (`title_len(1)` + `title(1..=32)` + `bpm(30..=240 u16)` + `preset(0..=127)` + `swing(0..=4)` + `n_notes(1..=128)` + `(midi_pitch, dur16, vel)*n`) OR exact 48-byte A Good Measure recipe (`#198`, strictly validated before compile) | `slot-NN.mid` (SMF Type 0, 96 PPQN), `slot-NN.wav` (32 kHz stereo S-DSP render, `#99`), `slot-NN.txt`, portable `slot-NN.srm` |
| `3` | `TextTokens` | `<= 512 B` | `vocab_id(0=ASCII, 1=tok512)` + `n_tokens(1..=128)` + `tokens(u16 LE)*n` + `preview_len(1)` + `preview(1..=64)` | `slot-NN.txt` (decoded text + token IDs), portable `slot-NN.srm` |
| `4` | `IdeaPitch` | `<= 128 B` | `genre_len(1)` + `genre(1..=24)` + `hook_len(1)` + `hook(1..=48)` + `twist_len(1)` + `twist(1..=48)` + `seed(u16)` | `slot-NN.txt`, portable `slot-NN.srm` |

## Torn-write-safe journal protocol

1. **Page selection on boot (`slots_init`):** Both pages are independently validated (`"T4SS"`, format version, slot count, exact `used_bytes`, every per-slot `"SL"` + `slot_crc16`, and `page_crc16`). If only one page is valid, it is loaded. If both pages are valid, Page 1 is selected if and only if `page0.generation.wrapping_add(1) == page1.generation`; otherwise Page 0 is kept. This asymmetric tie-break handles `$FFFF -> $0000` rollover and rejects stale opposite pages without losing data.
2. **Atomic commit order (`slots_append_and_commit`):** Always write to the inactive page while leaving the active page untouched:
   - Write `$00 $00 $00 $00` to `target_page[0..4]` first (invalidates any previous header).
   - Write header bytes `4..10`, all slot records with their per-slot CRCs, and the trailing `page_crc16`.
   - Write `'T'`, `'4'`, `'S'`, and finally `'S'` at offset `+3` last as the single-byte commit point.
   A power cut before byte `+3` leaves the previous journal page 100% intact; a power cut after byte `+3` leaves the new journal page 100% intact.

## Reading and sharing saves on a PC

```sh
# Export every slot from an 8 KiB or 32 KiB .srm (or legacy 2 KiB battery) into a new directory:
tokens4snes-cli saves export battery.srm exported-dir

# Restore a private full-journal backup (.t4s) or import a shared single-slot .srm:
tokens4snes-cli saves import exported-dir/slots.t4s restored.srm
tokens4snes-cli saves import exported-dir/slot-01.srm shared-copy.srm
```

- `slots.t4s` contains both journal pages plus a SHA-256 integrity digest and is kept private.
- `slot-NN.srm` contains only that single slot at generation 1 on Page 0 with zero leaked sibling slots or Page 1 history.
- `SongRecipe` slots export both standard MIDI (`slot-NN.mid`) and an emulator-free 32 kHz stereo S-DSP audio render (`slot-NN.wav`) via the independent Rust S-DSP synthesizer (`#99`).
- Both `save` and `saves` are accepted as CLI verbs; neither ever overwrites an existing output file or directory.
- Flash carts (such as FXPak Pro or Everdrive) expose `.srm` files directly on SD; real cartridges can be dumped with open-source cart readers once real-hardware verification is recorded under `#68`.

## Per-title boundary: A Good Measure

A Good Measure remains intentionally session-only (zero cartridge battery SRAM, SNES header `$FFD6 = $00`, `$FFD8 = $00`). `save-slots-check` enforces this boundary on both emulators by resetting A Good Measure under distinct dirty WRAM/ARAM power-on seeds with no emulator save-state restore and verifying zero persistent carry-over, alongside the persistent `bench_save_slots.s` positive SRAM control.
