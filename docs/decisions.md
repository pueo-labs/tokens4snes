# Design decisions

Each call is made from the research in [research.md](research.md) and [math.md](math.md) and the review in [tokens4nes-review.md](tokens4nes-review.md). Each can be reopened when a measurement contradicts its reason.

## D1. Same checkpoint, same quantization rule as `Tokens4NES`

**Call:** `stories260K` unmodified, int8 weights with one scale per row, symmetric `[-127, 127]`, dynamic int8 activations, 24-bit accumulators, as written in `Tokens4NES`'s [math doc](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/math.md).
**Why:** The two projects then answer the same question on two machines, and every host reference, fidelity gate and receipt format can be reused. Only the kernels change. The 24-bit accumulator bound (2,774,188 for the longest dot product, below 2^23) is a property of the model, not of the CPU.

## D2. LoROM first, FastROM as a second build

**Call:** Baseline is a LoROM image with battery SRAM declared and no enhancement chip, built twice: SlowROM and FastROM. Matrices are laid out so that no weight column crosses a 32 KiB bank boundary.
**Why:** LoROM is the most-used map (about 1,500 games against 500 for HiROM, [fullsnes](https://problemkaputt.de/fullsnes.htm)), keeps I/O and ROM in the same bank so no data-bank changes are needed for register access, and SRAM sits at `$70:0000` in one contiguous 32 KiB window. Weight data is under 300 KB, so LoROM's 32 KiB banks cost a padding rule, not capacity. FastROM needs 120 ns ROM and a header bit, and not every cart has it, so both builds are reported ([math](math.md) section 1). **Revisit** if measurement shows bank-crossing logic costs more than 2% of a token.

## D3. PPU signed multiplier as the baseline kernel

**Call:** The matrix-vector kernel uses `$211B/$211C` and reads `$2134-$2135`. The 5A22's `$4202/$4203` is a comparison kernel in Wave 1, not the plan.
**Why:** It is signed, takes a 16-bit and an 8-bit operand, and needs no wait ([SNESdev](https://snes.nesdev.org/wiki/Multiplication)), so the symmetric int8 rule from D1 applies without the offset-binary correction `Tokens4NES` needs on MMC5. A third party reports it as the cheapest int8 primitive on the stock console, 2.6x cheaper than quarter-square tables ([reported], [math](math.md) section 3).
**Hazards recorded as rules:** the shared `old` latch is `$210D-$210E` and `$211B-$2120`. `$210F-$2114` is a separate BG latch. The broader range `$210D-$2114` plus `$211B-$2120` stays the safe default, and a latch-chain matrix forbids any write to the shared range, not only between the two `$211B` writes (optimization rule 17). Main-thread code owns those registers during inference. Mode 7 is not used during inference. Super game screens (Comet Dispatch orbital map, Prompt Painter, TURTLE pond) may draw with Mode 7 between inference steps, when the multiplier is idle ([feature-parity.md](feature-parity.md), games section).

## D4. No custom or ternary model in the baseline; no bigger checkpoint

**Call:** The baseline stays on `stories260K`. The SNES "bigger model" upgrade is context (256 positions planned, against 84), not a bigger checkpoint. `stories15M` is documented as infeasible under the principles. A co-designed ternary model is a later, separately named track.
**Why:** `stories15M` needs about 8.13 MB of int4 ROM against a 6 MB commercial maximum, 864 KiB of KV against 128 KiB of WRAM, and minutes per token ([math](math.md) section 8). A co-designed ternary model is reported to be about 2x faster per MAC on the SNES ([reported], [elya-snes](https://github.com/Scottcjn/elya-snes)) but it is a different project: training, a custom vocabulary and a 20-token context in the report we found. **Decision for the owner:** whether the ternary track belongs in this repo or its own.

The maintainer opened a separately named stock-fit model maker. Corpus preparation, host training and candidate cartridge replays belong in that lane. Every candidate is identified by digest and compared against the published reference. [Model lab](model-lab.md)

## D5. Coprocessors: none in the baseline; SA-1 opt-in later; Super FX out

**Call:** Baseline: stock 5A22, no enhancement chip. SA-1 is allowed as a separate track (`tokens4snes-sa1`, same repository, its own ROM) after the reproducible stock emulator baseline in Wave 6, because its code is still 65816 assembly. Super FX, DSP-1 and the other fixed-function chips are out of scope.
**Why:** The SA-1 is a 65C816 at 4x the S-CPU clock with a 40-bit multiply-sum unit ([SA-1 wiki](https://wiki.superfamicom.org/sa-1), [fullsnes](https://problemkaputt.de/fullsnes.htm)), so an estimated 0.33 to 0.65 s per token is plausible ([estimate], the SA-1's own cycles, with neither the 5% nor the 15% overhead). But it cannot reach WRAM or the PPU multiplier, its memory timing is unverified here, it needs an SA-1 board or an FPGA flash cart, and it changes the project's central claim. The Super FX runs its own instruction set, which breaks "100% 65816 assembly on the target". **Decision for the owner:** whether to open the SA-1 track at all.

**D5 timing budget.** The documented SA-1 board profile uses SlowROM for S-CPU cartridge fetches, including code for NMI, the terminal and setting up DMA. Nintendo specifies 2.68 MHz for S-CPU game-pak ROM access even when the SA-1 CPU is elsewhere. During shared game-pak execution the manual lists 5.37 MHz for the SA-1 CPU. fullsnes agrees on the S-CPU high-speed restriction. SnesLab reports that enabling high-speed access can stall the SA-1. That is a separate hardware behavior claim outside this budget. The normal-speed baseline needs no optional-board test. [SNES Development Manual, Book II, SA-1 section 2.2.1, printed page 1-2-3](https://www.backoldgaming.com/data/medias/files/documents/book2.pdf#page=15), [SnesLab hardware notes](https://sneslab.net/wiki/SA-1_Hardware_Behavior).

## D6. Context and state

**Call:** Baseline context cap is 256 positions in WRAM (85 KiB of KV at 340 B/position). SRAM stores the story as token ids with sampler state, a format version and a checksum. No KV snapshot in the baseline. The host record also stores the model SHA-256 and the tokenizer SHA-256, and a load rejects a mismatch.
**Why:** 256 fits with 27 KiB spare; the trained context of 512 does not fit WRAM and a 32 KiB SRAM holds only 96 positions of KV ([math](math.md) section 6). Reloading a story means re-running the prompt, which `Tokens4NES` already accepts as an honest cost. Saves are written so a power cut at any point leaves either the old or the new save valid, the property `Tokens4NES` tests.

## D7. Toolchain and test harness

**Call:** ca65/ld65 pinned to a commit; MesenCE as the primary headless emulator; `ares` or `bsnes` as the second, independent lineage; cycle counts read on the console from the PPU H/V counter latch (`$2137`, then `$213C/$213D`) with the frame length measured, not assumed.
**Why:** ca65 is what `Tokens4NES` already uses and the only assembler with full Mesen debugging ([SNESdev tools](https://snes.nesdev.org/wiki/Tools)); asar and WLA-DX are viable fallbacks. `sim65` cannot run 65816, so the kernel-parity step needs a different headless harness; Wave 2 chooses it. The H/V-counter timer method is how elya-snes reports its numbers ([reported]) and avoids trusting an emulator's cycle counter. **Unverified:** that MesenCE's test runner drives SNES ROMs headlessly; M2 confirms or replaces it.

## D8. Native assembly on the cartridge and Rust on the host

**Call (Dec 8, 2026, owner request at 7:02 PM PT):** Everything linked into the ROM is hand-written ca65 65816 assembly plus generated data tables. Host tools (reference, converter, verifiers, game maker, replay and hygiene checks) are Rust only, with no Python and no shell scripts beyond trivial CI glue. Rust crates are limited to the two Tokens4NES already uses, `flate2 = "1.1"` and `sha2 = "0.11"` ([Tokens4NES Cargo.toml](https://github.com/pueo-labs/Tokens4NES/blob/main/tools/tokens4nes-cli/Cargo.toml)), and only where the same need exists.
**Why:** The owner confirmed that Tokens4SNES is 65816 assembly on the cartridge and Rust only for host tooling, the same as Tokens4NES. This supersedes the earlier wording that host tools "may be any language".

**Amendment (Dec 10, 2026).** The maintainer chose assembly appropriate to each SNES processor. Gameplay and inference use 65816. Audio may use original SPC700 assembly. The Rust packer assembles the bounded instruction set used in `src/audio/station.spcasm`. The cartridge boots the resident audio IPL, uploads the driver and sample, and sends controller events through the CPU/APU ports. No additional build dependency is required.

## D9. Docs-first repository

**Call:** Until Wave 2 there was no CI, no code, and no ROM. Wave 2 landed the blank SlowROM, the Rust CLI, and GitHub-hosted CI. Weights stay out of git. No bot or release automation is configured. A tagged release is still a separate decision and needs hardware evidence.
**Amendment (Dec 9, 2026):** The owner asked for a source tag of the current tree. A tag may name a revision. It attaches no ROM, no weights, and no firmware. It does not say the cartridge runs on a real SNES. That sentence still waits on a recorded console run.
**Why:** Adding CI before code would only have tested the docs' links. The first workflow ran the auditor, blank ROM, `mac-check` and hygiene. The current workflow also runs independent Snes9x cartridge replays on GitHub-hosted CI.

## D10. Model sizing: stay on `stories260K` int8

**Call (Dec 8, 2026):** After surveying open small checkpoints from 260K to 110M parameters ([math.md](math.md) section 5), the baseline stays on `stories260K` int8.
**Why:** It is the only candidate that fits ROM, WRAM, context and speed at once. `stories15M` ternary fits the 6 MB commercial ROM maximum by size only, holds at most 33 to 42 positions of context, and takes an estimated 135 to 166 s/token on the stock console at the 5% overhead assumption, or about 147 to 181 s at Tokens4NES's 15% ([math.md](math.md) section 5.4). `stories42M` and `stories110M` do not fit. The GPT-Neo TinyStories models are a different architecture with a 50,257-token vocabulary and no stated model license.

## D11. Feature parity with Tokens4NES, including the agent-playable and game-kit features

**Call (Dec 8, 2026, owner request at 7:00 PM PT):** Every Tokens4NES feature is planned for Tokens4SNES, including the reusable game-AI kit, the game-maker skill, the agent harness and all 17 cartridge targets. An earlier draft left the agent-playable and game-kit features out; that exclusion is reversed. [feature-parity.md](feature-parity.md) maps every feature to a roadmap wave.
**Why:** The owner asked for feature parity for all the great things the NES one does.

## D12. Super games and their order

**Call (Dec 8, 2026, owner request at 7:01 PM PT):** Every Tokens4NES cartridge gets a "Super" SNES version. The showcase cartridges follow the kit and its two reference games.
**Why:** The owner amended the sequencing on Dec 10, 2026. Freeze the emulator-tested platform and continue through the software waves. The owner can reproduce that candidate on a console later. Record physical evidence separately.

## D13. Tokens4NES is the template; super everything

**Call (Dec 8, 2026, owner requests at 7:03 and 7:05 PM PT):** Mirror Tokens4NES's repository structure, README sections and order, docs layout and file names, roadmap waves, principles wording, CI shape and tooling layout. Change only what SNES hardware forces, and note each difference in [feature-parity.md](feature-parity.md). Every component starts from its Tokens4NES counterpart, then uses the SNES hardware as fully as possible.
**Why:** The owner asked for the SNES version to be extremely similar to the NES one, with super upgrades where the hardware supports them.
**Applied:** `docs/hardware-budget.md` became `docs/research.md` (platform facts) and `docs/math.md` (budgets, speed, sizing); `docs/sources.md` was merged into `docs/research.md` section 6; `docs/lessons-from-ricohlm.md` became the NES lineage review, now `docs/tokens4nes-review.md`; `.gitignore`, `.gitattributes`, `CLAUDE.md` and `AGENTS.md` follow Tokens4NES's.

## D14. The language auditor runs in Rust until a 65816 emulator is pinned

**Call (Dec 8, 2026):** `tokens4snes-cli audit` enforces rules R1-R6 and a planted self-test. `tools/audit/auditor.s` states the same rules and must assemble. Wave 5 runs that binary on the pinned headless emulator, and the two results must agree.
**Why:** `sim65` executes 6502 and 65C02 only. Shipping a 65816 file that nothing runs would hide a rotten auditor. Shipping only the Rust scanner would drop the "the rules live in 65816" half of the language rule. Both exist, and the Rust half is the one CI can execute today.

## D15. Kernel shape follows the optimization playbook

**Call:** FastROM code, weights streamed from ROM, hot vectors in the low 8 KiB WRAM mirror, KV cache in the rest of WRAM, 16-bit accumulator and 8-bit index in the MAC loop, no self-modifying stub, NMI limited to the joypad and a cancel flag. The full list is [optimization.md](optimization.md).
**Why:** Operand movement dominates the PPU multiply on this machine. The NES habits that do not survive the move are the RAM code stub, the unsigned multiply correction, and mapper banking inside the inner loop.

## D16. Assembler pin

**Call:** ca65 and ld65 are cc65 V2.19, commit `555282497c3ecf8b313d87d5973093af19c35bd5`. CI builds that commit from source. The binaries report `V2.18 - Git 5552824`, which is the version string that release publishes.
**Why:** V2.19 is the latest stable cc65 release and it assembles 65816, including `.p816` and `.smart` register-width tracking. A newer snapshot is not the stable pin.

## D17. Picture: period SNES color

**Call (Dec 8, 2026):** The stock terminal and Super Midnight Signal stay phosphor green or amber on true black. The other Super games are redrawn for the SNES: 256x224, 4bpp backgrounds and sprites, the background mode the scene needs. Mode 7 only while inference is idle. No neon and no magenta. No NES tile stretched to 16-bit, and no Nintendo art.
**Amendment (Dec 9, 2026):** The owner rejected the phosphor gate. The picture uses the console's 15-bit color, in the range of a 1991-1995 game. The blank title is field `$38C2` (R=2 G=6 B=14), ink `$433D` (R=29 G=25 B=16), and a one-row shadow `$1840` (R=0 G=2 B=6). The pad screen uses that field and ink, and the cursor is gold `$129F` (R=31 G=20 B=4). The terminal and Midnight Signal use the same palette, not a green or amber terminal. Later screens use more of CGRAM, 4bpp layers, and the mode the scene needs. Mode 7 still runs only while the multiplier is idle. No neon, no stretched NES tile, and no Nintendo art.
**Why:** The owner asked for the same games, rebuilt with what the SNES can show. The console had color. A phosphor terminal was a monochrome-monitor look, and it does not bind the picture. The model stays `stories260K`. The picture is the super part.

## D18. `stories260K` stays, and the packer waits on the layout

**Call (Dec 8, 2026):** `stories260K` int8 remains the baseline. Issue #21 proposes `tiny1m` as an optional quality lane on the same tokenizer. Issue #23 proposes `tinyqwen2m` as the flagship, with `stories260K` kept as a fast lineage. The two disagree, and neither table has been reproduced by an in-repo host eval. D1, D4, and D10 are not rewritten from those issues. They stay open until that eval exists and the owner decides.

**Dec 10 evidence.** The [paired Rust study](math.md#paired-tiny1m-candidate-study) now compares the two Llama float models. The larger model improved byte loss on 293 of 296 complete excerpts. Its full int8 KV mantissas alone would require twice the stock work RAM. The 256-position tiny1m cache exceeds the stock WRAM budget.

**Stock-cartridge decision (Dec 10).** The maintainer prioritized working inference on a stock SNES and cartridge. Ship the verified stories260K int8 LoROM. Keep tiny1m and tinyqwen2m as research candidates. A proposed replacement must show its exact ROM, WRAM and cartridge SRAM use for the context it actually offers, then run a controller-to-output replay on that board profile and match the host integer reference. Record the wait to a useful reply in that replay. The existing emulator checks can establish these software results while a physical test is pending.

The weight converter emits logical tensors independently of either layout. The 512 KiB, 16-bank LoROM now runs the checkpoint in both the terminal and the radio. D19 selects direct page `$2100` for their matrix kernels. D20 selects the compact packing for this checkpoint. [Compact memory map](architecture.md#2-rom-allocation-512-kib-lorom-16-x-32-kib-banks)

**Amendment (Dec 9, 2026):** `mac-check` matched the integer dot product, which was the gate in front of any table. `convert` now writes canonical-v1 logical tables: signed row-major int8, a per-row scale, norm gains, the tokenizer, and the LUTs ([math.md](math.md) section 2.1). It does not place those bytes in a ROM bank. D19 and D20 below record the subsequent direct-page and placement decisions.

**Why:** Packing weights into 512 KiB banks, or into the 2 MiB bank-sliced map in the research doc, before one assembled row matches the integer dot product would freeze the wrong layout. A larger checkpoint before that measurement would do the same on a board the games cannot use yet. The logical tables can exist before that choice, because a later packer is the only step that freezes a map.


## D19. Direct page for stock compact projections

Use D=$2100 for the shipped compact byte-weight matrix kernel in the
terminal and Super Midnight Signal. DBR selects the weight bank. The
activation vector and signed accumulator stay in the low WRAM mirror.
This settles rule 8 for these cartridges. An alternative kernel or
graphics schedule can repeat the comparison in its own calling context.

On Mesen-S and Snes9x the identical Wq and W2 projections matched the T0
integer reference with either direct page, including the returned D and DBR
at a display call site. The PPU page saved 17 to 18 scanline boundaries for
FastROM Wq and 49 to 50 for FastROM W2 across the measured pairs, after
charging setup, correction, calls and register restoration. The diagnostic
maintained a visible Mode 1 backdrop. [Full measurements and reproduction](math.md#preserving-caller-registers-across-the-matrix).

The terminal NMI leaves D and DBR in place, saves the full accumulator and
returns with RTI. Its controller reads use long addresses. The game variant
can update the lighthouse tilemap selection and cursor tiles using separate PPU
registers. HDMA remains off during the matrix. Ownership of the Mode 7
operand latch lasts through each row. The NMI returns to the interrupted
instruction without reprime. A cancellation request transfers control at a
row boundary and abandons the inference. A new matrix rebuilds its input
correction, and each new row primes the latch with the final activation byte.
The kernel provides no mid-row yield to another multiplier owner.

### Working RAM during a stock token

The addresses below are inclusive. Low offsets use the bank-zero WRAM
mirror. The rows distinguish data that coexist from scratch reused later.

| Use | Range | Lifetime |
| --- | --- | --- |
| Stack and matrix operands | $0100-$01FF stack, $0012-$0014 signed 24-bit sum, $0018-$0019 result cursor, $001A-$001B input correction | S starts at $01FF. The input copy at $0700-$07AB holds the longest 172-byte stock vector. |
| Residual and normalized input | $1480-$14FF attention residual, $1E80-$1EFF layer result, $0B80-$0BBF normalized input | Each residual is 64 Q11 words. W1 and W3 share the normalized input. |
| SwiGLU inputs and product | $1800-$1957 W1, $1960-$1AB7 W3, $1B00-$1D03 raw row store, $1D10-$1E67 gate | Both 172-word inputs survive until gating. The 516 raw bytes are reused between projections. The gate packs to 172 bytes at $1510-$15BB followed by the two scale bytes at $15BC-$15BD for W2. |
| Classifier and inspector | $1100-$16FF raw sums, $1800-$1BFF logits, $7E3210-$7E3219 inspector counts | After the final layer, 512 signed 24-bit rows and 512 Q9 words reuse earlier scratch. The inspector stores five 16-bit cache counts. |
| Terminal display and history | $7E2800-$7E2FFF map, $7E3000-$7E31FF long token IDs, $7E3204-$7E3205 button and cancel bytes | The 2048-byte transcript map and the 256-word history sit above the low mirror and below the first layer cache. |
| KV records | $7E4000-$7EC7FF, $7F0000-$7FCBFF | Two layers in bank $7E and three in bank $7F, each with 256 records of 68 bytes. Total 87,040 bytes. |

Assembly bounds check the matrix input, feed-forward windows, saved query,
residual, short ID history, embedding and each bank-local KV allocation.
The emulator interrupt probe fills the stack page with a guard pattern,
sets D to $0000 or $2100 and DBR to $81, then waits for real VBlank
between the low and high M7A writes. All four M/X combinations check the
returned registers, carry, stack pointer, automatic pad release and signed
24-bit product. A second image writes zero to the latch and changes the
product. A third changes DBR to $00, which still addresses the same PPU
mirror, so the register check detects it independently of the multiplication.
A fourth image drives a Y edge through the radio handler, advances the first
flash and checks its tile selection and restored X. The stack watermark
covers six bytes on the terminal release path and ten on the radio flash
path, including the native interrupt frame. Both handlers restore S to
$01FF. These measurements start at the operand pair with an empty caller
stack. The complete game replay below includes the outstanding calls.

Run `console-bench --suite mac-nmi --core <libretro.so>` for the four ROMs
and their SHA-256 values. The Snes9x and Mesen-S CI jobs also run this probe.


### Stack and DMA scratch on the live radio cartridge

The watch uses a 2048-byte scene shadow at $0800-$0FFF and scene state at
$1540-$1549. These addresses overlap layer scratch during inference. The
game copies the clue and filing choice to $7E3300-$7E3303 before starting
the job, then restores the watch state and repaints the scene on return.
The job control block at $0300-$031B stays live across that transition.
Its final word is the generated-token count. Channel 1 reads the live
28-word caption directly from $7E3336-$7E336D. This DMA source includes
the label and up to 23 generated tiles, ending at safe column 29. The cursor writes go directly to
VRAM inside VBlank. The sixteen-byte output ID list at $7E33D0-$7E33DF
and the request, epoch and sampler words through $7E33E7 stay outside
the caption and the KV window. The assembly checks these bounds on each
live build.

Run `console-bench --suite radio-stack --core <libretro.so>` with the
pinned model and tokenizer. Repeat with `--fastrom`. The diagnostic uses
the shipping game and model. Only its bank-15 scene and the ROM checksum
change. Two cold boots fill $0100-$01FF with $A5 and $5A before the
first push. Both runs must leave the same contiguous written suffix
above complementary guards. This catches a saved byte that happens to
equal one fill value. The first controller route plays the flash challenge
through all eight generated tokens. It checks the layer traces, every
live KV record, 512 final logits and CRC F8AC. The second route switches
the filing choice while inference is active, cancels and verifies the raw
entry on screen and in battery SRAM. The CLI reports all three cartridge
hashes with each pair of routes.

| Board | Core | Eight-token relay and flash challenge | Cancel and raw filing |
| --- | --- | --- | --- |
| SlowROM | Snes9x 1.63 | 30 bytes, $01E2, frame 6009 | 28 bytes, $01E4, frame 125 |
| SlowROM | Mesen-S | 30 bytes, $01E2, frame 6009 | 28 bytes, $01E4, frame 125 |
| FastROM | Snes9x 1.63 | 30 bytes, $01E2, frame 5011 | 29 bytes, $01E3, frame 125 |
| FastROM | Mesen-S | 30 bytes, $01E2, frame 5011 | 28 bytes, $01E4, frame 125 |

Each address is the lowest written byte. The deepest observed route left
226 bytes untouched in the stack page. This gives a measured bound for
these controller replays with the shipping stock ABI. Changes to the NMI,
kernel call tree or queue placement require another run.

## D20. Keep the 512 KiB compact layout for stock stories260K

Ship the compact, counted byte-weight layout with one tied embedding and classifier. The LoROM map byte at $FFD5 is $20 or $30 and its capacity byte at $FFD7 is $09. Each matrix occupies one window. Its row scales can live in a different bank. The production projection sets D=$2100 and uses the latch-chain kernel under D19. Battery SRAM is a per-game choice. The model needs no cartridge RAM for computation.

The alternative uses 64 windows and capacity $0B. Both packings recover the same 288,067 canonical bytes. The alternative links 63 specialized signed textbook kernels totaling 206,622 bytes. Its row interleave makes one body serve up to 64 data banks. On both emulators its isolated Wq and W2 rows measured exactly the same as the compact control when both used counted code, and again when both used unrolled code. The row speedup came from unrolling. The compact unrolled control specializes only the row under test. The sliced image has a body for every slot, but has no full-token driver. It therefore supplies no measured game latency advantage for the extra 1,572,864 ROM bytes. The compact game already has a five-layer replay and a controller-interruptible live receiver.

The row harness sets D and DBR before the timer. D19 measures the separate cost of changing and restoring them around full projections. If revisiting the sliced board, measure the latch-chain dispatcher, scale fetches, register restoration and controller service over complete tokens. [Measured comparison](65816-optimization.md#compact-and-bank-sliced-checkpoint-rows)

## D21. Custom console-optimized models are the expected default

**Call (Dec 11, 2026, owner):** Custom models designed for the console are the expected default for the features they serve, alongside the stock `stories260K` reference. This answers the D4 question: the ternary and custom track belongs in this repository. It amends D8 for training backends only.

- `stories260K` stays the unmodified, verified reference and the baseline for every comparison. A custom model is separately named, identified by digest, and replaces the stock model in a feature only after it beats the named baseline on a sealed evaluation and passes byte-for-byte parity on both cores.
- Host tools stay Rust only.
- GPU training is vendor-neutral through Burn and CubeCL, behind optional cargo features: CUDA, ROCm, Metal, Vulkan or WebGPU, plus a CPU path. The owner approved these dependencies. The default build keeps its current crates, and CI compile-checks every feature.
- The work runs as a make, eval, refine, repeat loop. Training runs of two days or more per model on the owner's RTX 4090 are acceptable.
- Data preference is project-made, then CC0 or public domain, then CC BY. No non-commercial, no-derivatives, share-alike or GPL material goes in the ROM.
- Teachers are Apache-2.0 open-weight models (Olmo 3, Qwen3.5 small). No Llama, Gemma or paid APIs.
- Commercial game screenshots are local reference only.
- Teachers run locally through a Rust inference path (Burn or another permissively licensed Rust crate, stated need recorded). No hosted or paid APIs.
- Synthetic datasets are not stored or published. Each run regenerates them deterministically from the committed recipe and seed, and records SHA-256 fingerprints in the run manifest. Publishing a dataset anywhere is a later opt-in by the owner.

**Why:** The stock model is too slow and too general for most game jobs, and the console rewards models designed backwards from its budgets. Roster, order, loop and open decisions: [Custom models: start here](models/README.md).

## D22. The optional GPU trainer is a separate crate with its own parity gates

**Call (Dec 11, 2026):** The Burn and CubeCL training path approved in D21 lives in its own crate, `tools/tokens4snes-train`, never in `tools/tokens4snes-cli`. The CLI keeps its two crates (D4), and nothing in the trainer is linked into a ROM.

- **Output.** The trainer writes the same llama2.c v0 float checkpoint the CLI already reads, keeping the parent's header and legacy RoPE block. `convert`, `eval`, the packers and both emulator replays apply unchanged, so every native parity gate still decides what ships.
- **Backends.** CPU (`flex`, the default) and, behind cargo features, `cuda`, `rocm`, `vulkan` and `metal`. CI tests the CPU path and runs clippy with `-D warnings` on every GPU feature. It does not execute GPU kernels.
- **Parity gates.** `check` compares one forward and backward pass on a fixed fixture against the CLI's CPU reference: mean completion loss 0.88755338 nats and four named gradients. Tolerances are 3e-5 for loss on CPU and 5e-4 on CUDA, because CubeCL stages f32 matmuls through TF32 on tensor cores, plus 0.002 for gradients. Comparisons are written so NaN fails. `smoke` repeats the CLI's eight-row receipt (100 SGD updates, loss 0.22628237 within 0.001, 8 of 8 correct). Both pass on the CPU and CUDA backends on the owner's RTX 4090. These gates need the local `models/stories260K.bin`, as the CLI's pinned-checkpoint tests do.
- **Training.** AdamW (betas 0.9 and 0.95, decay on matrices only, clip 1.0), 5% warmup then cosine to a 10% floor, document-aligned windows and a seeded shuffle. Exact resume: a run paused and resumed reproduces the same checkpoints byte for byte. Every evaluation logs development nats and bits per byte.
- **Corpus provenance.** `corpus` refuses to build without `--source`, `--revision`, `--license`, `--teacher`, `--teacher-license` and `--role`, and writes them into the corpus manifest. Splits are by content hash. Generated documents split by family instead, so the two halves of a paired fact family never straddle train and test. `--exclude` removes texts by SHA-256 before splitting, for example evaluation excerpts that appear verbatim in a public corpus. TinyStories and other GPT-generated sets carry the role `research` and never feed a shipped model.
- **Teacher data.** `teach` asks a teacher for documents from deterministic, project-authored scene specs: stories, game dialogue that must state given facts, picture captions, station logs and paired fact families. The teacher runs locally behind a loopback OpenAI-compatible server, and the tool refuses any other address. Per D21 that server is a pinned Rust binary (mistral.rs, MIT), built from source and run as external tooling like ca65. No crate is added for it. Each run's manifest records teacher, revision, license, runtime, quantization, sampling settings and a digest of the spec grammar, and the tool refuses to resume a run under different settings. The specs regenerate exactly from the committed recipe and seed. Teacher text regenerates only as far as the runtime is deterministic, so the manifest's SHA-256 fingerprints identify the exact corpus a model saw.
- **Dependencies and stated need.** `burn` 0.22 with `autodiff` (D21). `sha2` for digests. `parquet` (no default features; Snappy and Zstd only) and `bytes` to read Hugging Face dataset shards without a Python step.

**Why:** Training at GPU speed is only useful if its output is the same artifact the verified CPU and console paths already judge. A separate crate keeps the CLI's dependency rule intact. Gating every backend on the CLI's own fixture catches silent numeric drift, as it did when a TF32 matmul shifted the CUDA loss by 1.5e-4. Recording provenance at corpus-build time keeps every model card answerable.

## D23. Local teachers may use any open-source runner, and hosted teachers are capped

**Call (Dec 12, 2026, owner):** This amends D21 and D22 for the teacher runtime and spend only.

- **Runner.** The local teacher no longer has to run on a Rust inference path. Any open-source runner on the owner's machine is allowed, served on loopback. The first is llama.cpp (MIT) at a pinned release, running pre-quantized GGUF weights. The `teach` and `judge` manifests record runner, release, weights repository, revision, file and quantization, so every corpus stays traceable.
- **Teachers.** Apache-2.0 open weights, checked at the exact revision, run by the Rust `teach` and `judge` verbs against a loopback server, never vendored and never in CI or the ROM: Qwen4-35B-A3B, Inkling-2-Mini and Qwen3.8-27B. Pilot runs on the same seeded specs and the same judge pick the bulk teacher.
- **Hosted teachers.** No hosted or paid teacher calls for now. If the owner later approves one, the total spend cap is 50 US dollars, held by a capped key outside the repository.
- **Judge.** `judge` scores each kept document against its own spec on coherence, adherence, consistency and craft (rubric `t4s-judge-1`), with its own manifest. It refuses a run whose recorded spec digests differ from the specs its build makes. Scores compare teachers and prompt revisions; they never replace the sealed evaluation or the parity gates.

**Why:** The best open teachers that fit one RTX 4090 ship as GGUF quantizations for llama.cpp, and a Rust-only runner left them out of reach. Recorded provenance, not the runner's language, is what keeps a generated corpus answerable.

## D24. ExHiROM up to 6 MiB is a period board

**Call (Dec 12, 2026, owner):** This answers the decision asked in #105. ExHiROM (map `$25`, FastROM `$35`) counts as plain period hardware, up to 6 MiB of ROM. It is a ROM mapping with no coprocessor, and commercial cartridges shipped on it: Tales of Phantasia at 6 MB and Dai Kaiju Monogatari 2 at 5 MB ([research.md](research.md) section 2.3). The ceiling is the largest commercial board, not the 7.94 MiB the map could address.

- **Speed.** Banks `$80` to `$FF` map the first 4 MiB and can run as FastROM through `$420D`. The space past 4 MiB is reached only through banks `$00` to `$7D`, which the CPU always reads at SlowROM speed ([SNESdev: Memory map](https://snes.nesdev.org/wiki/Memory_map)). Hot weights and code belong in the first 4 MiB; tables read a few times per token, such as hashed n-gram memory, expert rows or fact cards, can live past it. Any speed figure for a model that reads the upper area names that layout beside its parity tier.
- **Builds.** A 4 MiB HiROM build stays the fallback for every custom model, so a model that needs ExHiROM must say why.
- **Scope.** This changes no stock build. The stock model keeps its 512 KiB LoROM layout (D20). The ExHiROM linker configuration, header checks and two-emulator replay are tracked in #105.

**Why:** The largest custom models are capped by ROM, and 6 MiB gives the Elite tier (#90) half again the stored weights of 4 MiB with no hardware a commercial board lacked.

## D25. A general assistant cartridge is the flagship text product

**Call (Dec 12, 2026, owner):** The flagship custom text model is a general assistant: typed conversation with a system line, tools, memory and facts from ROM, built to the limit of a plain cartridge at both board sizes, 4 MiB HiROM and 6 MiB ExHiROM (D24). Each model type in the program also gets a cartridge that shows it off at both sizes. The plan is [models/model-program.md](models/model-program.md); the design is [models/agentic-system.md](models/agentic-system.md).

- **Claims.** [PRINCIPLES.md](../PRINCIPLES.md) still rules out claims of general conversational competence without a held-out dialogue evaluation. The sealed agent benchmark in [models/agentic-system.md](models/agentic-system.md) section 7.2 is that evaluation. No claim about the assistant is made before it has run on the integer model, with rules-only and model-off controls beside it.
- **Agentic by design.** Native code owns everything that can be exact: tools, arithmetic, facts, memory and formatting. The model chooses, arranges and phrases.
- **Scope of knowledge.** The assistant's training text is general knowledge and is not filtered by topic. Cartridges aimed at families choose their own closed vocabularies and curated lines.
- **Time.** Slow, ambient and overnight use are supported ways to use a cartridge. A wait is designed for and shown honestly, never faked.
- **Naming.** The product is described as an assistant and is not named after any commercial one.
- **Earlier text.** #6 ("it is a character, not a general assistant") and the scope notes in #14 and #27 describe those cartridges and stay true for them. They do not limit this one.
- **Other uses of "flagship".** D18 records the proposal in #23 of `tinyqwen2m` as a flagship int8 model on the stock kernels. That model stays a research candidate under D18. In this decision, flagship means the assistant product built on custom models (#90).

**Why:** A cartridge that stores far more weights than it runs per token, routes them by program state and one emitted mode token, and keeps exact work in native code is a design this console makes possible and nothing else requires. It is also the hardest honest test of the project's method: every token verified, every claim gated.

## D26. Keep Mode 7 during Comet Dispatch flight and run radio sign-off exclusively in Mode 1

**Call:** Super Comet Dispatch keeps the Mode 7 orbital chart (with HDMA survey magnification and zero sprites or slivers) during flight, enforces a software video-mode guard around `$211B/$211C`, and switches to an exclusive Mode 1 listening card only after the shift finishes. Background inference during a Mode 1 flight is rejected.

**Measured evidence (Snes9x 1.63 and Mesen-S, T0 controller and H/V parity):**
- **Identical control and scoring:** Both the Mode 7 cartridge (`234b1aee86473196b59f34e3a1dbc5f1b759feb47a55c4c52b8aeaec9a107050`) and the Mode 1 comparison build (`COMET_MODE1=1`) accept all 180 consecutive one-frame steering edges with zero drops and produce the exact same three-save warm-up score (138 active fields, 5 edges) on both cores.
- **VBlank paint cost:** On active frame 44 (beacons, sound-off ready cue and comet advance), the H/V latch spans **3,076 master clocks in Mode 7** against **3,356 master clocks in Mode 1** on both Snes9x and Mesen-S. Mode 7 is 280 master clocks cheaper per paint because its tilemap writes one low byte per cell rather than a 16-bit tile word.
- **Multiplier isolation:** Under `COMET_M7_PROBE=1`, the guarded multiply routine blocks `$211B/$211C` while `VIDEO_MODE == 7` (`MATH_BLOCKED=1`, survey RGB5 digest unchanged) and executes `7 * 3 = 21` safely in Mode 1 (`VIDEO_MODE == 1`, `MATH_COUNT=1`). Under `COMET_M7_VIOLATION=1`, a planted unguarded write to `$211B/$211C` during Mode 7 skews `M7B` and is caught by the survey framebuffer check on both cores.
- **Latency mismatch against shift length:** A full warm-up shift lasts 138 active fields (2.30 s at 60.0988 Hz) and a three-wave competing-convoy shift lasts roughly 350 fields (5.8 s), whereas the stock five-layer two-word radio sign-off takes **2,321 to 2,878 fields** (38.6 to 47.9 s, identical across both cores) and conditions on the shift's final rescue result, which is unknown until the last contact resolves. Running background inference during Mode 1 flight would complete less than 15 percent of an outcome-blind speculative pass before the shift ended while giving up Mode 7 survey magnification and adding VBlank FIFO overhead to a 60 Hz action loop.

**Why:** Keeping Mode 7 during flight and isolating `$211B/$211C` to the post-shift Mode 1 card preserves faster VBlank tile updates, zero sprite-sliver pressure, hardware-verified Mode 7 survey zoom and zero multiplier contention, with no latency penalty because the sign-off cannot finish during flight or know the shift result ahead of time. Revisit only if a future custom radio model finishes inside a single wave (< 3 seconds) on stock hardware.
