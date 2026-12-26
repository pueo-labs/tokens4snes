# What happens when the controller is down?

`watch-check` boots one of two existing cartridges and holds every button released for an exact number of libretro fields. The Rust harness reads work RAM and stereo output. Neither cartridge receives an extra instruction or depends on the host for game logic. Both are **model-off controls** for [the playtest plan](delivery-plan.md#what-counts-as-progress). The songwriter uses authored rules. A player can already walk, dive and call in the pond. This test deliberately leaves those controls alone.

## Reproduce

Build the CLI from the repository root with the usual assembler on the path. Use the [same cores as the other replays](verification.md). Each command starts from a fresh emulator session without importing a save. For A Good Measure the cartridge selects its usual cozy mode and starting seed `$ace1`. The default power-on setting is `zero`. To test noisy memory, put `--power-on random:1` before the verb.

```sh
cargo build --locked --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli="${CARGO_TARGET_DIR:-tools/tokens4snes-cli/target}/release/tokens4snes-cli"
for core in /usr/lib/libretro/snes9x_libretro.so /usr/lib/libretro/mesen-s_libretro.so
do
    "$cli" watch-check --target turtle --fields 900 --core "$core"
    "$cli" watch-check --target good-measure --fields 16000 --core "$core"
done
```

Those are the two CI lengths. For continuous local runs use 72,200 fields for the pond and 433,000 for the songwriter. Choose 600 through 20,000,000 fields. Emulated duration is fields divided by the reported core rate. At 60.098812 Hz a 72-hour trial needs at least 15,577,613 fields. Round up from the actual rate and check the printed duration. The separate host timer covers emulator execution including setup and observation. It excludes assembling the ROM. Neither duration measures inference speed.

## First observations

[Revision f1f1424](https://github.com/pueo-labs/tokens4snes/commit/f1f1424), fresh boot, header country byte 1, 60.098812 fields per second, stereo at 32,040 Hz. These are continuous emulator observations. See [the playtest issue](https://github.com/pueo-labs/tokens4snes/issues/19) for follow-up runs. Physical hardware, listening judgments and learned variants remain open.

| Cart and core | Fields | Emulated seconds | Game ticks after warmup | Wraps | Changes | Longest quiet interval |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| TURTLE, Snes9x | 72,200 | 1,201.355 | 71,900 | 1 | 106 | 47.616 s |
| TURTLE, Mesen-S | 72,200 | 1,201.355 | 71,900 | 1 | 106 | 47.616 s |
| A Good Measure, Snes9x and Mesen-S | 16,000 | 266.228 | 15,688 | 0 | 88 | 19.171 s |
| A Good Measure, Snes9x | 433,000 | 7,204.801 | 432,480 | 6 | 2,624 | 20.033 s |

In the baseline pond revision (`f1f1424`), the untouched pond stayed silent for the full 1,201 seconds with zero state changes. With [the pond encounter update](https://github.com/pueo-labs/tokens4snes/issues/207), the untouched pond now cycles calmly through distant reed calls, roost shifts, shadow flight and calm recovery: **106** tracked wildlife state changes across 20 emulated minutes, longest gap 1,920 fields (31.95 s), longest quiet audio stretch 47.616 s, zero near-rail pairs and identical event digests across Snes9x and Mesen-S while leaving the player's resting bank position untouched.

On the shorter run both cores returned to the notebook after the first concert and started the second. Over two emulated hours on Snes9x the songwriter started **37** performances, entered applause **36** times and returned to the notebook **36** times. The final performance was still underway. No compiled score was identical to a previous one in this run. The longest gap between tracked changes was 492 fields. Listen to the longest quiet passage before deciding whether it is a welcome rest. Lyrics, phrasing and the listener's impression can repeat even when the compiled bytes differ.

| Item | SHA-256 |
| --- | --- |
| TURTLE ROM | `585fe8073c59fd9415c20719a393e1dabd83008768c97812df5a5fb6e7eae674` |
| A Good Measure ROM in the original observation | `c1ad0fd11690294dc28a4e49c3e112ae6cb3a506b40e4c953b597572e4579f58` |
| Snes9x core | `29d3df5ab3f5d26b4ac1feff67e5b8b5b2cd0ec3b8bb8cf38c34ba65b99daec7` |
| Mesen-S core | `8083168bc455a689bee89f0a329e8d91d82e6649583791a6c69de282b19fb397` |
| Pond event sequence, both 72,200-field runs | `e7a86b14a455a964afcc1e28e3fecd376843787a5f4de5f18f17516f5f45f57f` |
| Songwriter event sequence, 16,000 fields, both cores | `1e50fdbf8f68462879c945fa110136666b38b18d169698f8b0322d286e45e616` |
| Songwriter event sequence, 433,000 fields, Snes9x | `c4fd1bc19b3fd2ecec4d507219806edf83697962aca83ffb326a705210b1dcc0` |

## Studio lighting replay

The studio artwork changed after the original run. The current gallery
uses this cartridge. The table above retains the original measurements.

| Item | SHA-256 |
| --- | --- |
| A Good Measure ROM | `7b4d67e9f56c07f1d8d31e2b63386d8330b892839b328c0128f0a6306ac83e92` |

With no controller input, Snes9x and Mesen-S each reproduced the
16,000-field songwriter event digest above, including 88 changes and
15,688 ticks. Snes9x also reproduced the 433,000-field event digest with
37 performances, 36 returns and a longest quiet stretch of 20.033 seconds.
It counted 432,478 ticks, two fewer than the earlier observation.
The event digest covers state changes, not exact timing or pixel identity.

## Reading the checks

- **Time.** Collect audio from the first field. Begin observing game state at field 300 after boot. Sum wrapping 16-bit clock differences in a 64-bit counter. Reject jumps over two ticks per field, 120 consecutive fields without a tick and total drift above 5 percent after warmup. These are regression limits for these two ROMs.
- **Pond.** Hash the opening position, shore, day, dive status, kingfisher roost/mood, visual clue/cause and fish state (seven little-endian 16-bit values), and each subsequent change. Require at least two state transitions over 900 or more fields. Raw frame, simulation and wildlife timer counters are excluded so a running clock alone cannot increment the event count.
- **Concert.** Track notebook pages, yard bars and applause. Require the band and cozy mode, page progress and audible output after warmup. Reject over 1,200 fields without a mode, page or bar change. Each completed yard performance needs at least 8,000 stereo pairs above the quiet threshold. At 16,000 fields or longer also require a complete notebook, yard, applause and notebook cycle.
- **Recurrence.** The SHA-256 stream takes four little-endian 16-bit values per state, including the initial state. The concert uses mode, page or bar (zero for applause), zero, zero. On yard entry append the SHA-256 of the compiled song image. Compare that key with the previous 64 performances. Sequence equality omits timing, pixel output and PCM. The longest gap includes the final stretch.
- **Audio.** Drain the sample buffer every field, reject missing or capped audio and require total PCM duration within 1 percent plus 0.1 seconds of the emulated duration. Quiet means both absolute channel values are at most 32. Count pairs at or above 32,767 on either channel as near rail. Quiet or near-rail counts flag passages for review. Neither establishes a mixing defect.
- **Limits.** Keep a fixed history and counters. Skip host framebuffer copies on this path. Use the existing `console-bench` routes for synchronized pictures, controller input, full song comparison and audio excerpts. This first check has no timed visitor, injected power cut or automatic judgment of musical similarity.
