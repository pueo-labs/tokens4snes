# Super Midnight Signal

You take the night watch at Cape Orion, investigate a transmission and decide what goes in the logbook. The lighthouse sweeps and the controller stays active while the console writes the radio reply. The live edition fits the model, its tokenizer and the game in a 512 KiB cartridge with 32 KiB of battery SRAM. A physical-console receipt is still pending.

**Cape Orion, English**

![English watch log with a lighthouse and the clue about three pulses](previews/cape-orion.png)

**Cape Orion, Japanese**

![Japanese watch log with the same lighthouse, clue and two filing choices](previews/cape-orion-ja.png)

Native 256 by 224 frames captured after controller input in Mesen-S. [Capture recipes](verification.md#playable-scene-captures) · [Japanese cartridge and capture](verification.md#japanese-midnight-signal)

## Build the authored cartridge

From the repository root, use stable Rust with Cargo and the cc65 V2.19 assemblers `ca65` and `ld65` on your path. The authored night watch builds offline once the toolchain and Rust crate sources are available.

```sh
cargo build --release --manifest-path tools/tokens4snes-cli/Cargo.toml
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target midnight
"$cli" rom-check build/midnight.sfc --midnight-tape
```

Open `build/midnight.sfc` in a SNES emulator. **A** takes the watch. Choose the voice stamp or the service pulses with the D-pad, then press **A** to inspect it. **X** plays the archived message. File a correction or keep the original entry. **Select** at the title reads the last four filings. On a live cartridge, filing a completed radio reply also saves its token IDs. Open Past Nights after a reboot to read the line again. Add `--language ja` to build `build/midnight-ja.sfc`.

On a later night, press **X** before choosing a clue. The day watch calls back about what you filed. [Four possible callbacks](verification.md#returning-the-day-watchs-call)

## Put the live receiver on the same cartridge

Place `stories260K.bin` and `tok512.bin` in `models/`. The builder verifies both inputs against their pinned SHA-256 digests. [Upstream model and tokenizer](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K)

```sh
"$cli" build --target midnight --model-on
"$cli" rom-check build/midnight-live.sfc --midnight-live
```

While the live receiver works, two gulls ride the wind beyond the lighthouse. Watch the beam sweep the headland or play along. Tap **Y** when the beam points low, high, low and high. The mark after LAMP on the hint row counts each flash. Four flashes light the lamp. A miss shows a cross and you can try again on the next low sweep. **B** still skips the reply and **A** still files your choice. [Lighthouse challenge replay](verification.md#playing-the-lighthouse-sweep-during-inference)

The default live build is SlowROM. For a FastROM-capable board, add `--fastrom` and check `build/midnight-live-fast.sfc` with `--midnight-fast`. Japanese editions add `-ja` before `.sfc`. The menus, clues, endings and logbook use kana. The model generates English. Existing output files require an explicit `--force` to replace.

**Y** at the title switches between live reception and tape. **X** on the watch log requests the model. **B** skips reception, and **A** files the selected ending while the model works. The measured FastROM T1/T2 replay shows the first letters within 9.9 seconds of X, the first complete word within 40.1 seconds and the full eight-token line at 82.6 seconds of emulated NTSC time. [Streaming measurements](verification.md#streaming-the-radio-line-during-play) · [Battery recovery tests](verification.md#interrupting-the-logbook-writer)

For a different transmission, choose **Count the service pulses**, then press **X** at a different point in the sweep. The model samples each next token from its two highest scores. The voice-stamp route uses its highest score every time. The current host survey produced 10 different lines across all 128 tuning phases. [Outputs and replay](verification.md#how-much-the-pulse-receiver-varies)

See the [offline receipt procedure](playtest.md#offline-midnight-signal-receipt) to verify a completed live filing against the original cartridge file and a local model replay.
