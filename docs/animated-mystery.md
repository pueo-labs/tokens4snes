# Animated SNES Mystery Scene (#286)

Parity tier: emulator (`cpu.rs` 65816 core in `ci host`, plus Snes9x 1.63 and Mesen-S in `ci snes9x` and `ci mesen-s`). No physical SNES hardware run is claimed.

## 1. Purpose and Boundaries

`examples/bell_below/animated_mystery.s` and `tools/tokens4snes-cli/src/animated_mystery.rs` test temporal scene animation (falling rain, swaying bell rope, and a 16-field layered transition) on a stock 32 KiB SlowROM LoROM (`$20`) + 8 KiB battery SRAM (`$70:0000`) cartridge while preserving:

- **Static baseline first:** pressing `X` toggles `W_MOTION_OFF = 1` (zero animation motion, zero animation VBlank DMA), running the exact same authored dialogue, witness discovery, `JuxtModel` inference, and SPC700 bell motif.
- **Unmodified existing ROMs and `#49` rights:** all assets are original project-authored Apache-2.0 (`PermissiveRomSafe`), reusing the original 4bpp layered town style, 2bpp font, `src/audio/bell_motif.spcasm`, and `bell-below-v1` (`pkg f95fdb7969f8...`) without modifying `examples/bell_below/bell.s` or any existing cartridge digest.
- **Stock 5A22 / PPU / SPC700 only:** no Super FX, no SA-1, no custom coprocessor, and Mode-7/D3 safe (zero writes to `$210D`-`$210E` or `$211B`-`$2120` during animation or NMI).

## 2. Animation Design and Equal-Artifact-Size Comparison

The animated loop spans `240` NTSC fields (`4.0 s` at `60 Hz`, trace CRC-16 `$7e41`):

- **Rain (`BG2` scroll, `0` DMA bytes):** updates `BG2HOFS` (`$210F`) and `BG2VOFS` (`$2110`) diagonally every field using two transparent-sky 4bpp rain tiles (`tiles 5..6`).
- **Bell rope (small-region delta, `8` bytes per cel swap):** swaps only the 4-tile vertical bell-rope strip (`BG1` col `15`, rows `7..10`) across 6 discrete sway cels (`tiles 7..12`, `29` swaps per `240`-field loop, visiting all `6/6` cels `mask=$3f`).
- **Palette cycling and short layered transition:** `4`-byte CGRAM rain/lantern shimmer every 4 fields, or a bounded `16`-field layered transition (`16`-byte CGRAM dusk ramp + `BG2` horizontal parallax offset) on witness site changes (`UP`/`DOWN`).

| Metric | Small-Region Layered Animation (`#286`) | Prepacked Independent Full-Screen Frames (Equal `3,584 B` Asset Pool) |
| --- | ---: | ---: |
| Asset pool (`tiles + BG1 + BG2`) | `3,584 B` | `3,584 B` |
| Unique full-screen frames / loop duration | `240` fields (`4.0 s` continuous) | `3` full frames (`1,024 B` nametable each) |
| Worst-case animation VBlank DMA | `24 B` (`192` master clocks) | `1,024 B` (`8,192` master clocks, `42.7x` heavier) |
| Worst-case HUD + animation VBlank DMA | `1,816 B` (`14,528` mc, `29.6%` of `49,104` mc safe VBlank) | `2,816 B` (`22,528` mc, `45.9%` of safe VBlank) |

## 3. Separate Resource Accounting

Measured from the built ROM `7546549534e5...` (`32,768 B` plain LoROM):

| Bucket | Bytes | Capacity / Share |
| --- | ---: | --- |
| 65816 code and constant tables | `3,658 B` | `11.2%` of `32 KiB` ROM |
| Tile, map, font, and palette assets | `4,496 B` | `13.7%` of `32 KiB` ROM |
| SPC700 audio (`bell_motif.spcasm` + BRR) | `281 B` | `0.86%` ROM / `0.43%` of `64 KiB` ARAM |
| Learned witness model weights (`4x8 i8 + 4 i16`) | `40 B` ROM (+ `48 B` WRAM state) | `0.12%` of `32 KiB` ROM |
| Battery save record (`AM01` + CRC-16) | `16 B` | `0.20%` of `8 KiB` SRAM |
| Unused ROM bank padding | `24,229 B` | `73.9%` of `32 KiB` ROM free |
| VRAM allocated (`tiles + BG1 + BG2 + BG3 font/map`) | `8,480 B` | `12.9%` of `64 KiB` VRAM (`57,056 B` free) |
| Peak WRAM footprint | `6,144 B` | `4.7%` of `128 KiB` WRAM |

## 4. Inference Parity, #147 Cancel Isolation, and SPC700 Continuity

- **Sliced concurrent inference (`4` fields):** witness juxtaposition runs 1 class row per field in private WRAM staging (`W_STAGED_SCORES`) while rain, bell-rope deltas, transitions, pad polling, and SPC700 audio run unbroken.
- **Bit-exact static vs animated parity:** both `motion=OFF` and `motion=ON` produce identical 65816 `JuxtModel` outputs (`Bram: class=1, score=18, margin=19`; `Ines: class=2, score=20, margin=20`), matching the Rust integer reference bit for bit.
- **#147 cancel, scene-switch, and reopen isolation:** pressing `B` or switching scenes mid-inference increments `W_INF_EPOCH`, clears `W_INF_PENDING` and `W_STAGED_VALID`, leaves `W_COMMIT_LOG_LEN` and `W_REPLY_BUF` untouched (`stale_leaks = 0`), and `AM01` battery SRAM (`$70:0000..$70:000F`) never persists uncommitted pending inference across power-cycle reopen.
- **SPC700 continuity:** reuses the `281`-byte `bell_motif.spcasm` driver (`$2140` epoch-acknowledged). On Snes9x 1.63 and Mesen-S (`--core`), `animated-mystery-check` verifies `0` mid-envelope silence dropout frames, stable bell pitch zero-crossings against the static baseline, `100%` APU command-to-ack parity, and immediate `B` mute (`peak <= 32`).

## 5. Verification and Planted Negative Controls

Run the offline 65816 check (wired into `ci host`) or pass `--core <libretro.so>` (wired into `ci snes9x` and `ci mesen-s`):

```sh
tokens4snes-cli animated-mystery-check
tokens4snes-cli animated-mystery-check --core /path/to/snes9x_libretro.so
```

Six fail-closed planted negative controls run in both `animated-mystery-check` and `cargo test`:

1. **NC1 (SPC700 audio continuity):** rejects mid-tone silence dropouts (`peak < 128`) and APU command/ack count mismatches.
2. **NC2 (VBlank DMA / scanline overrun):** rejects VBlank transfers exceeding `2,048 B` / `49,104` safe master clocks, nonzero overrun counters, or scanline spans `> 36`.
3. **NC3 (Corrupted / frozen animation):** rejects 1-bit trace CRC drift and frozen bell-rope cel masks (`!= $3f`).
4. **NC4 (Mismatched inference output):** rejects 1-point animated score drift relative to the static baseline and Rust `JuxtModel` oracle.
5. **NC5 (Stale cancel reply leak):** rejects any nonzero `stale_leaks` or extra committed reply after `#147` cancel/scene-switch.
6. **NC6 (Corrupted SRAM reopen):** rejects a 1-bit flip in the `AM01` battery SRAM record on CRC-16 mismatch.
