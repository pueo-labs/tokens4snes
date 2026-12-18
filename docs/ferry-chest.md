# The Ferry Chest

Three objects from the same quay are in the museum. One belongs to a ferry shipment whose cargo tag came loose. Match the maker's mark and the number of tide cuts to the entry in the ledger. A brass edge shows which case is selected.

![Three brass-edged cases containing a lantern, a bell and a key](previews/ferry-chest.png)

| Control | Action |
| --- | --- |
| Left or Right in the hall | Move between the three exhibits. Selection wraps. The keys also work while the hall reminds you to inspect first. |
| A in the hall | Inspect the selected object and its enlarged maker's plate. |
| Left or Right while inspecting | Open the turntable. Step between five angles, or press A to center the exhibit. |
| B on the turntable | Return to the maker's plate. |
| X on either inspection view | Ask the curator to compare the selected object with another object already inspected. |
| Y | Submit the inspected object as the ferry lot. A rejected claim explains which detail disagrees with the ledger. |
| B | Return from inspection to the hall, or close an open case file. |
| Select in the hall or after solving | Read the last filed solution, inspected objects and authored curator note. This option appears after the first solve. |
| Start after solving | Begin a fresh investigation. The filed solution stays available. The case-closed legend lists only Start and Select, the two keys that act there. |

The default cartridge is a 32 KiB stock LoROM with 2 KiB of battery SRAM. It runs all input, inspection, clue, claim and ending logic in 65816 assembly. The Mode 1 hall and inspection plates use original 4bpp art with a shared tile bank. The curator uses the story kit's begin, step and consume calls with a bounded authored response. Asking the curator is optional.

```sh
cli=tools/tokens4snes-cli/target/release/tokens4snes-cli
"$cli" build --target museum --out build/ferry-chest.sfc
"$cli" museum-check --core "$core" --capture build/ferry-hall.png --turn-capture build/ferry-turntable.png
```

## Case and evidence

The museum follows the three-exhibit inspection and claim structure of the NES Museum of Missing Things. The ferry case, objects, clue plates, comparisons and cartridge code were written for the SNES version. [NES museum source](https://github.com/pueo-labs/Tokens4NES/blob/main/examples/museum/museum.inc)

<details>
<summary>Case solution</summary>

The ledger calls for a gull and two cuts. The tide lantern has the gull but only one cut. The gate bell has two cuts but carries a wave. The winch key satisfies both conditions. The curator can point out the shared gull or the shared cuts only after the player inspects both objects in that pair. The claim handler reads the exhibit facts directly.

</details>

Mesen-S and Snes9x passed the same stock ROM, SHA256 `7748db2b12f689a8bf882766b26842c1fa6bcc7d56158f4f3f7ef6fb4b554f17`. The published opening frame comes from Snes9x. The replay checks the opening hall, all three close inspections and the native text for each clue. It tries all three claims, checks both mismatch explanations, wins with and without consulting the authored curator, returns to the hall after comparisons and starts a new case. It checks the actual upper 256 by 128 pixels against each expected art plate. The opt-in edition also retains live curator tokens. Wider vocabulary tests and fresh-player solving sessions remain open in the Museum issue. [Museum production issue](https://github.com/pueo-labs/tokens4snes/issues/4)

## Turning an exhibit

![The winch key turned one stop clockwise on its inspection plate](previews/ferry-turntable.png)

The upper viewport displays a flat exhibit plate at five angles from minus 45 to plus 45 degrees. The 65816 writes signed 8.8 coefficients to the PPU affine matrix. Each exhibit uses a 32 by 24 region of the Mode 7 tilemap. HDMA channel one selects Mode 1 below the upper 128 scanlines so the clue, exhibit name and controller legend remain upright. The Mode 1 HUD map and native font sit above the Mode 7 VRAM region. [Mode 7 matrix and pivot](https://snes.nesdev.org/wiki/Mode_7_transform) and [Mode 7 map layout](https://snes.nesdev.org/wiki/Tilemaps)

The controller replay visits all 15 object-angle combinations. For each view it compares actual framebuffer pixels inside transformed tiles to the expected specimen and backdrop, then reads the stationary caption rows. It also exercises both end stops, recentering and returning to the ordinary plate. The Snes9x PNG above has SHA256 `1c6cd9f2f7c1501fa47f4c095a51e9bcac977bf2a74218b687460272f66f3301` and shows the winch key one stop clockwise. Reproduce it with the `--turn-capture` option in the command above.

Pressing X on the turntable forces blank, disables the scanline switch and restores Mode 1 before the kit begins a curator job. A diagnostic runs the signed PPU product 9 times minus 7 at this handoff and checks for minus 63 and the expected authored comparison. A planted build skips the handoff. The ownership check then records a conflict and refuses both the multiply and the caption. The default cartridge serves authored notes. The opt-in edition also tests the turntable handoff during a real model turn.

## Opt-in stock transformer curator

![Live curator line on the inspected winch key](previews/ferry-live-curator.png)

With the pinned `models/stories260K.bin` and `models/tok512.bin` present, the live edition builds a 512 KiB FastROM at `build/ferry-chest-live.sfc`. The 32 KiB authored edition builds to `build/ferry-chest.sfc`. Both use a plain cartridge with 2 KiB of battery SRAM. The live edition stores the same int8 model and uses the same five native inference layers as the terminal. No accelerator, external execution or network connection is involved in play.

```sh
"$cli" build --target museum --model-on
"$cli" museum-check --model-on --core "$core" --capture build/ferry-live-curator.png
"$cli" museum-check --fixture-model --core "$core"
```

Inspect the lantern and key, or the bell and key. On either inspection view, X requests a live comparison. The turntable restores Mode 1 before inference begins. The thinking screen accepts B to cancel. L on the ordinary inspection plate requests the authored comparison. With only one object inspected, X asks the player to inspect a matching pair. The game owns the clue, inspected-object mask and claim decision throughout.

The live turn generates two vocabulary tokens. The five-layer transformer reads the prompt `gull` or `cuts`, scores all 512 vocabulary rows and chooses the higher-scoring allowed first word (`I` or `we`). It feeds that token back through all five layers before choosing `saw` or `named`. The renderer appends the verified evidence as `THE GULL` or `THE TWIN CUTS`. This is a small constrained language task. Solving files the last completed live turn alongside the last authored note. Cancelling a later request preserves the completed turn.

| Inspected pair | Native input token IDs | Q9 scores for I / we | Q9 scores for saw / named | Generated IDs |
| --- | --- | --- | --- | --- |
| Lantern and key | 1, 298, 425, 306 | 1390 / 3008 | 1057 / 807 | 382, 394 |
| Bell and key | 1, 280, 323, 419 | 2129 / 5708 | 959 / 425 | 382, 394 |

Mesen-S and Snes9x ran identical live ROM `3763aab4d8dd2b10bfa2328198acbc2a7c960748b627099cf43665be69b6713d`. Both prompts produced the same two model words, **WE SAW**, with different logits. For each turn the emulator matched the integer reference on the two emitted IDs, four candidate scores, all 512 final logits and all five layers' KV records at every used position. It checked the printed line, cancellation, the missing-pair refusal and the independent solve. `--fixture-model` exercises the same link and replay using deterministic synthetic weights for environments without the checkpoint. `--turn-capture` remains part of the default authored replay.

The [current replay table](verification.md#local-checkpoint-receipt-provenance) records the rebuilt live ROM after single rounding.

The Snes9x capture of the first live comparison has PNG SHA256 `c7dce42e073a1b4cbe6eddace7ef823815d09be9b499fc57a5eff8bf4d7ba9f4`.

## Reading the case file after a restart

Solving automatically files this case. Both editions retain the inspected-object mask and the last authored note requested during that visit. It shows the label AUTHORED CURATOR NOTE before the text. A solve without a note records NO NOTE REQUESTED. Select opens the file after a cold boot, and B returns to the previous view. Opening or closing the file leaves the current investigation intact.

The default edition uses two eight-byte records in the first 16 bytes of SRAM. Each contains a one-byte commit tag, format version, generation, evidence and note ID, followed by complemented copies of the three data bytes. An update invalidates the alternate record, writes the seven body bytes, then publishes the commit tag. Loading validates the tag, version, complements and evidence needed for each comparison before choosing the next generation modulo 256.

The emulator replay halts a diagnostic build after **each of the nine native SRAM byte stores**, first with an empty battery and then with two previously committed records. For all 18 cuts, the test checks the entire 2 KiB against the expected write prefix, cold-boots the ordinary cartridge with those bytes and reads its actual case-file screen when a file is present. It also checks both pre-write states, a damaged note byte, a well-formed note referring to an uninspected object, generation rollover, and Start reopening the investigation. Physical battery retention remains unmeasured.

### Live case file

Select opens the last solved file from the hall or verdict screen. A file with a completed live turn opens on **FILED LIVE CURATOR TURN**. Its two words are decoded from the saved token IDs. The game adds the saved pair's evidence. X switches between the live turn and the separately labeled authored note. A visit without a completed model turn opens directly on its authored page.

Cartridge release 1 reads the original version-one case records and writes the following version-two records into two 64-byte slots starting at SRAM offsets 16 and 80. The 2 KiB battery remains sufficient. A new-format save leaves both legacy slots intact.

| Byte offsets | Meaning |
| --- | --- |
| 0 through 4 | Commit marker `CB` hex, format 2, generation modulo 256, inspected mask, authored note ID |
| 5 through 9 | Pair ID (0 for no completed turn, 1 for gull, 2 for twin cuts) and two little-endian vocabulary IDs |
| 10 through 14 | Policy 1 selects the higher signed logit, with a tie favoring the first candidate. The four-byte seed is zero because this policy takes no random draws. |
| 15 through 46 | SHA256 of the native packed model image followed by the game's 76-byte prompt and candidate-ID map |
| 47 through 48 | Little-endian CRC-16/CCITT-FALSE over bytes 1 through 46 |

The loader checks the checksum, identity, policy, seed, permissible word for each slot, and evidence for both the live pair and any authored note. A no-turn record requires both token IDs to be zero. When the new records fail verification it can still open the original authored file. A foreign model identity cannot supply words for this cartridge's decoder.

The live replay starts with a legacy generation-255 file, files an actual gull turn at generation zero, and replaces an older alternate slot with the twin-cuts turn. In a diagnostic build the 65816 copies the two layouts' 144 reserved SRAM bytes to WRAM immediately after each store. The host compares each snapshot with the expected byte prefix, then cold-boots the ordinary cartridge with that battery and reads the rendered verdict and note. This covers all 50 store boundaries for each of the two updates. The ordinary build also plays and saves both turns and must produce the same final 2 KiB. The replay damages each of the 49 bytes in the newer record separately and exercises CRC-correct records containing invalid evidence, authored note, pair, token IDs, policy, seed or identity. Each rejection must redisplay the previous case.
