# Route Finder Guide (#70)

`route-finder` is a host-side Rust toolset that explores, searches, minimizes, and deterministically replays SNES cartridges through the repository's libretro harness (`Snes9x` and `Mesen-S`) strictly from public RGB screen observations and ordinary joypad inputs.

## Find the east pier letter

Run `route-finder --target morning-ferry --core <libretro.so>`. The success test reads the words BETWEEN TWO OLD PLANKS from row 16. The search found Down, Down, Right, A in 39 nodes and 42 edges. On Snes9x and Mesen-S the tool-assisted cold replay reached the same RGB goal after reducing 37 fields to 10. This is emulator screen parity for an input movie. Human play and physical timing are unmeasured.

## Guardrails

- **No commercial ROMs or derived files:** never commit commercial ROMs, firmware, savestates, or movies derived from commercial games. Repository checks exercise only original cartridges built in this repository.
- **Tool-assisted (TAS) labeling:** every route produced by `route-finder` is explicitly labeled `TOOL-ASSISTED (TAS)`. Keep TAS movies strictly separate from real-time human speedrun records.
- **Public screen only:** `emu::SearchCore` exposes zero WRAM or SRAM memory accessors. State signatures are computed solely from 5-bit RGB555-quantized video pixels inside the configured screen band.
- **Local processing only:** the tool runs offline without any model planner. If an optional `--local-planner` endpoint is supplied, only loopback URLs (`http://127.0.0.1`, `http://localhost`, `http://[::1]`) are accepted; remote or paid endpoints are rejected fail-closed.

## Pipeline

1. **Explore:** cold-boot the ROM until the first visible `256x224` screen, settle the boot period, and hash the configured UI row band in 5-bit RGB555 so Snes9x and Mesen-S produce identical state nodes.
2. **Search:** perform save-state branching breadth-first search over the manifest's pad action alphabet, building a directed route graph of discovered screen states until the screen-only goal predicate succeeds.
3. **Optimize (TAS):** convert the discovered action sequence into a frame-by-frame pad movie, binary-search every inter-pulse idle gap earlier, shrink held pulse durations down toward 1 frame, and cut trailing frames right at the goal frame.
4. **Cold Replay:** load a fresh emulator session with zero savestates, feed the minimized movie from frame 0, confirm the goal screen appears on the exact target frame, and print an annotated `TOOL-ASSISTED (TAS)` segment timeline.

## Commands

Run on a single target:

```sh
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  route-finder --core /path/to/snes9x_libretro.so --target notice
```

Choose `notice`, `notice-edited` (the relocated posting), `midnight` or `morning-ferry`. Add `--movie-out <new.tas>` to record a successful route. Use `--replay <movie.tas>` with the same cartridge and goal to verify it on another core.

## Define a screen goal

The [Low Water manifest](../test/routes/low-water.txt) matches the ledger line after saving the beds in spring and the boat in summer. The search reads the screen. It never receives the sequence of decisions. Run from the repository root with the release CLI and local core paths.

```sh
"$cli" build --target low-water
"$cli" route-finder --core "$snes9x" --rom build/low-water.sfc \
  --manifest test/routes/low-water.txt --movie-out build/year.tas
"$cli" route-finder --core "$mesen" --rom build/low-water.sfc \
  --manifest test/routes/low-water.txt --replay build/year.tas
```

Write seven lines in the order shown in the example. Use a preflight-compatible local cartridge and a stable 256 by 224 picture.

| Line | Meaning |
|---|---|
| `route-v1` | Format identifier |
| `rom` | Full lowercase SHA-256 of the image |
| `observe` | First and exclusive end tile rows for the state signature, between 0 and 28 |
| `goal` | Tile-row interval inside the observed region and its lowercase SHA-256. For each pixel left to right, top to bottom, write three bytes R, G, B each shifted right three bits. Hash those bytes without a header. |
| `buttons` | Distinct single-button actions in search order, drawn from B Y Select Start Up Down Left Right A X L R |
| `timing` | Boot settle fields (0 to 180), press fields (1 to 30), release fields (1 to 120) |
| `limits` | Maximum action depth (1 to 32) and node threshold for adding new states to the queue (2 to 512) |

A movie starts with `TOOL-ASSISTED v1`, the ROM digest and frame count, followed by one four-digit hexadecimal pad mask per field. It carries no ROM, SRAM or emulator state. Review the printed input timeline. Replaying a changed cartridge, truncated file, undeclared input or missed goal fails. Keep recordings local.

For this two-decision route, the Snes9x search explored 20 nodes and 43 edges. The B, X, A, X route shortened from 37 to 10 fields. Mesen-S replayed the exported movie cold to the same RGB555 goal. This is tool-assisted emulator evidence.

Run the five-target CI gate on each core.

```sh
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  route-finder-check --core /path/to/mesen-s_libretro.so
```
