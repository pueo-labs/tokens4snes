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

Supported built-in targets: `notice`, `notice-edited` (held-out relocated opening posting), and `midnight` (Super Midnight Signal English archive).

Run the full dual-core CI verification gate across all three targets:

```sh
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  route-finder-check --core /path/to/mesen-s_libretro.so
```
