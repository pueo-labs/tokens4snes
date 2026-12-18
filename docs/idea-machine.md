# Idea Machine Guide and Worked Example (#69, #79)

Idea Machine (`examples/idea_machine/idea.s`) is a 32 KiB SlowROM LoROM + 8 KiB `T4S Slot v1` battery SRAM cartridge that runs a bounded 3-stage on-console agentic loop (`PLAN -> CRITIQUE -> REVISE`) using a 116-byte Mode-7-safe integer coherence critic (`t4s-pkg-v1` family 3 `Critic`), paints a `21x21` hand-off matrix directly on Mode 1 BG1, persists favorite `ItemType::IdeaPitch` records to SRAM, and hands off cleanly to `game-maker new --from-idea`.

## Controls

- `A`: generate a new pitch from the next visible Galois LFSR (`$B400`) seed.
- `Y`: cycle through the 10 curated seeds (`$0101` through `$0ab5`).
- `X`: save the active pitch to battery SRAM (`T4S Slot v1`, `ItemType::IdeaPitch = 4`).
- `B`: cancel Round 2 revision while preserving the valid Round 1 draft.
- `L` / `R`: step seed backward or forward by 1.

## Worked Example: Automated Cycle Selection and Hand-Off

Every pitch generated on the cartridge uses the 116-byte integer coherence critic (`t4s-pkg-v1` family `3`, `PLAN -> CRITIQUE -> REVISE`, 2 anytime rounds with live `B`-cancel between rounds) over legal 12-button SNES genres (`SIGNAL-WATCH`, `NOTICE-BOARD`, `HARBOR-MYSTERY`, `TOWER-CHRONICLE`), hooks, twists, and supported toolkit features (`WAIT-COMPANION`, `FACT-CARDS-146`, `SPC700-MOTIF`, `T4S-SLOT-SAVE`). Across the 10 curated cycle seeds (`$0101` through `$0ab5`) and 32 probe seeds, every output passes structural validation (`32/32` legal with an exact `IP1` round trip). The search raises the critic's own score on `32/32` probe seeds (mean `14.7 -> 72.4`). The critic is an authored table, so that shows the search follows the table and not that the pitches are better. The revised set is less varied than the drafts (`16/32` distinct against `21/32`).

During `idea-machine-check`, cycling `Y` three times selects Cycle slot `#3` (`seed = $043d`), whose console-drawn `21x21` RGB hand-off matrix decodes strictly from pixels to:

- **Hand-off code:** `IP1-49500102050303023d0418f6`
- **Genre:** `HARBOR-MYSTERY` (maker template: `signal-watch`)
- **Hook:** `POSTMARK FROM OLD PIER`
- **Twist:** `FERRY CREW SWAPPED TAGS`
- **Toolkit feature:** `T4S-SLOT-SAVE`
- **SRAM parity:** matches `T4S Slot v1` `ItemType::IdeaPitch` (`4`) saved by pressing `X` byte for byte, and builds + passes `game-maker verify` on both Snes9x and Mesen-S via `game-maker new --from-idea IP1-49500102050303023d0418f6`.

## End-to-End Commands

```sh
# 1. Build the Idea Machine cartridge
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  build --target idea-machine --out build/idea-machine.sfc

# 2. Verify 65816 T0 parity, 21x21 RGB hand-off matrix, SRAM save, B-cancel, and Game Maker round trip
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  idea-machine-check --core /path/to/snes9x_libretro.so

# 3. Turn any console-generated IP1 code into a standalone cartridge project
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  game-maker new --from-idea IP1-<24-hex-chars> --project ./my-pitch-game

# 4. Build and verify the generated cartridge
cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- \
  game-maker verify --project ./my-pitch-game --core /path/to/snes9x_libretro.so --out ./my-pitch-receipt
```
