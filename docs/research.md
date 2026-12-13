# Platform research

Every fact below was verified from the linked primary source or direct inspection of the pinned toolchain unless tagged **[unverified]** or **[reported]**. Every number carries one of these tags:

- **[source]** read from a primary or reference source, linked.
- **[reported]** a third party's own measurement, not reproduced by this repo.
- **[measured]** measured by this repo's committed tooling. *Nothing is tagged this yet.*
- **[derived]** follows by arithmetic from other tagged numbers on this page.
- **[estimate]** arithmetic on stated assumptions, not a measurement.
- **[unverified]** a claim we could not confirm from a primary source.

Region is NTSC throughout. Nothing here is extrapolated to PAL.

## 1. Clocks and bus cycles

| Fact | Value | Tag and source |
| --- | --- | --- |
| Master clock (NTSC) | 945/44 MHz, about 21.4773 MHz | [source] [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing) |
| CPU | Ricoh 5A22 (a 65C816 core plus joypad I/O, multiplier, divider, DMA) | [source] [SNESdev: Main Page](https://snes.nesdev.org/wiki/Main_Page), [fullsnes](https://problemkaputt.de/fullsnes.htm) (CPU 5A22, pinout section) |
| One CPU cycle | 6, 8 or 12 master clocks depending on the region accessed | [source] [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing) |
| FastROM access | 6 clocks (3.58 MHz), banks `$80` and up, enabled by `MEMSEL` (`$420D` bit 0) | [source] [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing), [fullsnes](https://problemkaputt.de/fullsnes.htm) (Memory Control) |
| SlowROM access | 8 clocks (2.68 MHz) | [source] same |
| WRAM access | 8 clocks (2.68 MHz), whatever `MEMSEL` says | [source] same; [fullsnes](https://problemkaputt.de/fullsnes.htm) ("The SNES doesn't include any fast RAM") |
| Most I/O registers (`$21xx`, `$42xx`) | 6 clocks | [source] [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing) |
| Joypad serial registers | 12 clocks | [source] same |
| Internal cycles (no memory access) | 6 clocks | [source] same |
| FastROM needs | ROM of 120 ns or faster, declared in header `$FFD5` bit 4 | [source] [fullsnes](https://problemkaputt.de/fullsnes.htm) (MEMSEL), [SNESdev: ROM header](https://snes.nesdev.org/wiki/ROM_header) |
| Scanline | 1,364 master clocks, 40 of them lost to DRAM refresh (1,324 usable) | [source] [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing) |
| Short scanline | NTSC, interlace off, field 1, V=240, 1,360 master clocks. A normal line stays 1,364 | [source] same |
| Long scanline | PAL, interlace on, field 1, V=311, 1,368 master clocks | [source] same |
| Frame (NTSC, approximation) | 262 lines, 357,368 clocks, 346,888 available to the CPU | [source] same |
| Fraction of wall time the CPU can use | 346,888 / 357,368 = 97.07% | [derived] |
| Vertical blank | 37 lines (224-line mode), 48,988 clocks | [source] same |

`$213F` is STAT78. SNESdev PPU registers calls bit 7 the interlace field, bit 6 the counter latch value, bit 5 PPU2 open bus, bit 4 the 50 Hz flag, and bits 0-3 the PPU2 version. That read clears the counter latch and the counter byte selectors ([source] [SNESdev: PPU registers](https://snes.nesdev.org/wiki/PPU_registers), oldid 1507).

The 65816 has no multiply instruction ([SNESdev: Multiplication](https://snes.nesdev.org/wiki/Multiplication)).

Instruction cycle counts used in this repo come from the [W65C816S datasheet, Table 5-4](https://www.westerndesigncenter.com/wdc/documentation/w65c816s.pdf) (cycle counts assume M and X are 8-bit; add a cycle for 16-bit M or X, and one for direct-page low byte not zero). Examples we rely on: `LDA al,x` 5 cycles, `STA abs` 4, `LDA abs` 4, `ADC dp` 3, `MVN` 7 per byte moved. Each cycle costs 6, 8 or 12 master clocks as above, so one instruction's wall time depends on where its opcode, operand and data live.

## 2. Memory

### 2.1 Work RAM

- 128 KiB WRAM at `$7E:0000-$7F:FFFF`; the first 8 KiB is also mirrored into the low half of banks `$00-$3F` and `$80-$BF` ([source] [SNESdev: Memory map](https://snes.nesdev.org/wiki/Memory_map)).
- Accessed at 8 clocks per byte ([source] [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing)). Direct-page and stack accesses are therefore not faster than other WRAM accesses.
- WRAM-to-WRAM DMA is not possible ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), Work RAM Access).

### 2.2 ROM maps and the largest ROM

| Map | Bank size | Practical ROM limit | Notes | Source |
| --- | --- | --- | --- | --- |
| LoROM | 32 KiB (upper half of each bank) | 2 MiB in banks `$00-$3F`/`$80-$BF`; the wiki quotes up to 4 MiB with banks `$40-$7D` | System area (I/O, WRAM mirror) is in the same bank, so no bank register changes are needed to reach I/O. About 1,500 games. | [SNESdev: Memory map](https://snes.nesdev.org/wiki/Memory_map), [fullsnes](https://problemkaputt.de/fullsnes.htm) |
| HiROM | 64 KiB | 4 MiB | Linear view of the whole ROM at `$C0-$FF`. About 500 games. | same |
| ExHiROM | 64 KiB | up to 4 MiB more, minus 64 KiB for the RAM banks (about 7.94 MiB in total) | Only two commercial games use it, 5 MB and 6 MB (Dai Kaiju Monogatari 2, Tales of Phantasia). | [SNESdev: Memory map](https://snes.nesdev.org/wiki/Memory_map), [fullsnes](https://problemkaputt.de/fullsnes.htm) |
| SA-1 cartridge | 1 MiB mappable blocks (8 of them) | "Addressable ROM up to 8MByte (64MBits)" | SA-1 adds its own bank registers; the largest commercial SA-1 ROM listed is 3 MB. | [fullsnes](https://problemkaputt.de/fullsnes.htm) (SA-1 sections) |

**Largest commercial SNES ROM found: 6 MB** (48 Mbit). Two titles reach it: Tales of Phantasia (ExHiROM) and Star Ocean (LoROM with the S-DD1 decompressor chip). fullsnes lists them both at 6 MB ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), cartridge size table and S-DD1 section). This is the commercial maximum the sources show, and the baseline stays far below it (under 1 MiB). A flash cart can hold more (the FXPAK Pro advertises up to 128 Mbit, 96 Mbit implemented, [vendor page](https://krikzz.com/our-products/cartridges/fxpak-pro.html)), but that is not a commercial board, so it does not change the commercial ceiling.

The sources disagree slightly on the LoROM ceiling (2 MiB plain, 4 MiB with the high banks mapped twice). It does not matter for this project: the baseline ROM is well under 1 MiB.

Header: title and map mode at `$FFC0-$FFD5`, chipset at `$FFD6`, ROM size at `$FFD7` as `1 << n` KiB, RAM size at `$FFD8` as `1 << n` KiB, checksum and complement at `$FFDC-$FFDF`. In the ROM file it sits at `$7FC0` (LoROM), `$FFC0` (HiROM) or `$40FFC0` (ExHiROM) ([source] [SNESdev: ROM header](https://snes.nesdev.org/wiki/ROM_header), [fullsnes](https://problemkaputt.de/fullsnes.htm) cartridge header). Byte `$FFD5` is `001smmmm`: bits 7-5 are `001`, bit 4 is the speed, and bits 3-0 are the map. Stock LoROM is `$20` or `$30`. A low nibble of 0 is not that byte ([source] same SNESdev page). Stock chipset bytes at `$FFD6` are `$00` (ROM), `$01` (ROM and RAM), and `$02` (ROM, RAM, and battery). A byte above `$02` names a coprocessor ([source] same page). Byte `$FFD9` is the destination. SNESdev says `$00` and `$01` are always NTSC, and that most other codes are treated as PAL, with the discrepancies never settled ([source] same page). The stock profile accepts only those two.

### 2.3 Cartridge SRAM

- Most boards carry 0, 2, 8 or 32 KiB of SRAM; a few games carry 64 or 128 KiB, mapped in 32 KiB chunks at banks `$70`, `$71` and so on ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), LoROM Mapping).
- LoROM boards with SRAM map it at `$70-$7D:0000-$7FFF` on newer boards (lower 32 KiB of each bank), or the whole 64 KiB on older boards ([source] same).
- HiROM boards map SRAM through `$6000-$7FFF` windows, 8 KiB at a time ([source] same).
- Header `$FFD8` declares the size.

- SA-1 cartridges add up to 256 KiB of shared BW-RAM ("Entire 256Kbyte BW-RAM" in banks `$40-$4F`, mappable in 8 KiB blocks) and 2 KiB of on-chip I-RAM ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), SA-1 memory map). fullsnes also writes "Optional external backup/work BW-RAM up to 2MByte (or rather only 2Mbit?)", so a larger BW-RAM is **[unverified]**; this repo uses 256 KiB.

### 2.4 DMA and HDMA

- General-purpose DMA moves one byte per 8 master clocks, and the cartridge must answer within normal memory access time ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), External DMA; [SNESdev: Timing](https://snes.nesdev.org/wiki/Timing)).
- Compare `MVN` at 7 CPU cycles per byte, which is at least 42 master clocks per byte ([derived] from the datasheet cycle count and the 6-clock minimum). DMA is therefore at most about 5 times faster than a CPU block move for bulk copies ([derived]).
- Bulk copy costs [derived]: 32 KiB is 262,144 clocks, about 12.2 ms; 160 KiB is 1,310,720 clocks, about 61 ms.
- DMA reaches WRAM through the `$2180` port, and can move data between cartridge SRAM and WRAM ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), Work RAM Access).
- HDMA transfers one unit (at most 4 bytes) per scanline ([source] [fullsnes](https://problemkaputt.de/fullsnes.htm), DMA section). Not needed for inference. See the PPU multiplier hazard below.

## 3. Multiply and divide

| Unit | Operation | Wait | Notes | Source |
| --- | --- | --- | --- | --- |
| 5A22 multiplier (`$4202` x `$4203` to `$4216/$4217`) | unsigned 8 x 8 to 16 bit | 8 CPU cycles; the reading instruction's own fetch cycles count toward the wait | writing `$4203` again before it finishes corrupts the result; shares result registers with the divider | [source] [SNESdev: Multiplication](https://snes.nesdev.org/wiki/Multiplication), [fullsnes](https://problemkaputt.de/fullsnes.htm) (Maths) |
| 5A22 divider (`$4204-$4206`) | unsigned 16 / 8 to 16-bit quotient and remainder | 16 CPU cycles | divide by zero returns `$FFFF` | [source] [fullsnes](https://problemkaputt.de/fullsnes.htm) |
| PPU multiplier (`$211B` x `$211C` to `$2134-$2136`) | **signed 16 x 8 to 24 bit** | none: readable immediately | shares hardware with Mode 7; writing `$211B` twice (low byte then high byte) uses a latch shared with the BG1 scroll registers and the Mode 7 registers, so an interrupt or HDMA write to those in between corrupts the product; unusable while Mode 7 is rendering | [source] [SNESdev: Multiplication](https://snes.nesdev.org/wiki/Multiplication), [fullsnes](https://problemkaputt.de/fullsnes.htm) |

`Tokens4NES` needs an offset-binary correction and sign-splitting to use MMC5's unsigned multiplier. The PPU multiplier is signed, takes one 16-bit operand and one 8-bit operand, and costs no wait, so the signed `[-127, 127]` int8 rule can be used directly ([derived]).

### Reported cost per multiply-accumulate (third party, not reproduced)

[elya-snes](https://github.com/Scottcjn/elya-snes) reports wall master clocks per multiply-accumulate for its own test kernels, measured under the `ares` emulator, calibrated by its author against hand-derived 65816 timings (reported agreement within 0.06%). Same numbers appear in its README under "int8 does not beat ternary on the SNES".

| Primitive | SlowROM | FastROM |
| --- | ---: | ---: |
| software 8 x 8 shift-add | 1503.9 | 1327.2 |
| quarter-square tables | 570.9 | 467.6 |
| PPU multiplier, textbook form | 333.8 | 274.1 |
| 5A22 `$4202/$4203` | 317.3 | 261.8 |
| **PPU multiplier, tuned** | **220.5** | **179.2** |
| ternary sign-separated gather (different model) | 109.2 | 86.5 |

[reported] These are not our numbers and they were measured on a different model's matrix shapes. Reproducing this table on our own kernels is Wave 1 in the [roadmap](../ROADMAP.md). They are used below only to bound an estimate.

## 4. Coprocessor options

| Option | What it is | Fits baseline? | Source |
| --- | --- | --- | --- |
| **SA-1** | a second 65C816 on the cartridge at 10.74 MHz (4 times the S-CPU's 2.68 MHz), 2 KiB on-chip I-RAM, up to 256 KiB shared BW-RAM, its own signed 16 x 16 multiplier with a 40-bit multiply-sum mode; cannot see the SNES's WRAM or PPU registers (so no PPU multiplier); 35 games | No (separate track). Code stays 65816 assembly. | [SA-1, Super Famicom wiki](https://wiki.superfamicom.org/sa-1), [fullsnes](https://problemkaputt.de/fullsnes.htm) (SA-1 sections) |
| **Super FX (GSU)** | a RISC-like processor with 16-bit registers and its own instruction set, 10.7 or 21.4 MHz, 10 games | No. It is not 65816 code. | [SNESdev: Super FX](https://snes.nesdev.org/wiki/Super_FX), [fullsnes](https://problemkaputt.de/fullsnes.htm) (GSU), [cycle times](https://wiki.superfamicom.org/super-fx-cycle-times) |
| DSP-1 and other fixed-firmware chips | fixed-function math | No. [reported] by elya-snes to be slower than the PPU multiplier on bus transfer alone. | [elya-snes](https://github.com/Scottcjn/elya-snes) |

SA-1 multiply-sum timing: 6 SA-1 cycles per operation ([source] fullsnes, SA-1 Arithmetic Maths). The arithmetic unit alone would allow 10.74 MHz / 6 = 1.79 million MAC/s, or 0.16 s per token at position 50, but that ignores operand loads and ROM timing. Assuming 12 to 24 SA-1 cycles per MAC overall gives 0.33 to 0.65 s per token (1.5 to 3 tokens/s) ([estimate] on the stated assumption, not a measurement). SA-1 ROM and BW-RAM access timing and the SA-1 flash cart behavior are [unverified] here; confirm in the SNES Development Manual, Book II, before relying on any SA-1 number.

## 5. Tools and carts (all [source] unless noted)

- Assemblers: **ca65/ld65** support the 65816 ([cc65 ca65 docs](https://cc65.github.io/doc/ca65.html), Zlib license); **asar** assembles 65816, SPC700 and Super FX ([asar](https://github.com/RPGHacker/asar)); **WLA-DX** supports 65816 ([WLA-DX](https://github.com/vhelin/wla-dx)). The [SNESdev tools page](https://snes.nesdev.org/wiki/Tools) says only ca65 currently has full debugging support in Mesen.
- Emulators: **MesenCE** (GPL-3.0, supports SNES) ([MesenCE](https://github.com/nesdev-org/MesenCE)); **ares** and **bsnes** (accuracy-focused, bsnes lineage) ([ares](https://github.com/ares-emulator/ares), [bsnes](https://github.com/bsnes-emu/bsnes)). `sim65` simulates only 6502 and 65C02, so it cannot test 65816 code ([sim65 docs](https://github.com/cc65/cc65/blob/master/doc/sim65.sgml)).
- Flash carts: **FXPAK Pro** advertises ROM sizes up to 128 Mbit (96 Mbit implemented) and supports SA-1 and Super FX ([vendor page](https://krikzz.com/our-products/cartridges/fxpak-pro.html), [sd2snes](https://sd2snes.de/blog/about)). elya-snes reports building for a Kaico Super DSP flash cart ([reported]).
- Whether MesenCE's headless Lua test runner works for SNES ROMs is [unverified]; `Tokens4NES` uses it for NES.


## 6. Sources
Primary or reference sources first. "Used for" says which claims in this repo rest on each.

### SNES hardware

| Source | Used for |
| --- | --- |
| [SNESdev Wiki: Timing](https://snes.nesdev.org/wiki/Timing) | master clock, 6/8/12-clock cycles, DRAM refresh, frame and vblank clock counts, DMA clocks per byte |
| [SNESdev Wiki: Memory map](https://snes.nesdev.org/wiki/Memory_map) | LoROM, HiROM, ExHiROM maps, WRAM banks and mirror |
| [SNESdev Wiki: Multiplication](https://snes.nesdev.org/wiki/Multiplication) | 5A22 unsigned 8x8, PPU signed 16x8, wait states, latch hazard, no multiply instruction |
| [SNESdev Wiki: ROM header](https://snes.nesdev.org/wiki/ROM_header) | header layout, ROM and RAM size bytes, checksum |
| [SNESdev Wiki: Tools](https://snes.nesdev.org/wiki/Tools) | assembler and emulator landscape, Mesen debugging with ca65 |
| [SNESdev Wiki: Super FX](https://snes.nesdev.org/wiki/Super_FX) | Super FX summary |
| [fullsnes (nocash SNES specs)](https://problemkaputt.de/fullsnes.htm) | memory map speeds, MEMSEL, multiply and divide registers, SA-1 and GSU register-level facts, SRAM mapping, game counts, header details |
| [WDC W65C816S datasheet](https://www.westerndesigncenter.com/wdc/documentation/w65c816s.pdf) | instruction cycle counts and the absence of a multiply instruction |
| [SA-1, Super Famicom Development Wiki](https://wiki.superfamicom.org/sa-1) | SA-1 speed, I-RAM, BW-RAM, what the SA-1 can and cannot see |
| [Super FX cycle times, Super Famicom Development Wiki](https://wiki.superfamicom.org/super-fx-cycle-times) | GSU instruction timing |

### Toolchain, emulators, carts

| Source | Used for |
| --- | --- |
| [cc65 / ca65 docs](https://cc65.github.io/doc/ca65.html), [cc65 repository](https://github.com/cc65/cc65) | 65816 support, Zlib license, `sim65` limited to 6502 and 65C02 |
| [asar](https://github.com/RPGHacker/asar), [WLA-DX](https://github.com/vhelin/wla-dx) | alternative assemblers |
| [MesenCE](https://github.com/nesdev-org/MesenCE) (GPL-3.0) | SNES-capable emulator, release 2.2.1 of Jun 5 2026 |
| [ares](https://github.com/ares-emulator/ares), [bsnes](https://github.com/bsnes-emu/bsnes) | accuracy-focused emulators |
| [FXPAK Pro](https://krikzz.com/our-products/cartridges/fxpak-pro.html), [sd2snes project](https://sd2snes.de/blog/about) | flash cart ROM size and coprocessor support (vendor claims) |

### Model and tokenizer

| Source | Used for |
| --- | --- |
| [karpathy/tinyllamas](https://huggingface.co/karpathy/tinyllamas) (MIT) | `stories260K`, `tok512.bin`, `stories15M` and larger, file sizes |
| [karpathy/llama2.c](https://github.com/karpathy/llama2.c) (MIT) | checkpoint format, config table, tokenizer size for the 32,000 vocabulary |

### Related projects

| Source | Used for |
| --- | --- |
| [pueo-labs/Tokens4NES](https://github.com/pueo-labs/Tokens4NES) | the NES project: quantization rule, parity ladder, budgets, measured NES speeds |
| [Scottcjn/elya-snes](https://github.com/Scottcjn/elya-snes), [project page](https://elyanlabs.ai/snes-llm.html) | reported per-MAC costs and SNES token rates |
| [vabruzzo/snes-gpt](https://github.com/vabruzzo/snes-gpt) | SNES name-generator prior art |
| [ErikPelli/nes-ai](https://github.com/ErikPelli/nes-ai), [sadovsky/mNESt](https://github.com/sadovsky/mNESt) | NES neural-net prior art |

### Not reachable this session

The NESdev Wiki returned an access error to automated fetches, so no NES-side clock fact is taken from it. The SA-1 game-pak access rule was subsequently checked against Book II, section 2.2.1. The throughput estimates still require measurements.

## 7. Unverified list

1. Real-hardware behavior of every number on this page.
2. The reported per-MAC costs on our own matrix shapes.
3. Both non-MAC overheads in [math.md](math.md), the 5% assumption and Tokens4NES's 15%, and the 16 KiB WRAM reserve. The two overheads are shown until a measurement replaces them.
4. SA-1 throughput, board-specific contention and larger BW-RAM configurations remain unmeasured here. For S-CPU ROM fetches D5 follows the Nintendo board specification. [SNES Development Manual, Book II, SA-1 section 2.2.1, printed page 1-2-3](https://www.backoldgaming.com/data/medias/files/documents/book2.pdf#page=15).
5. Whether MesenCE's test runner, or `ares`, can drive headless SNES parity runs. A local libretro harness has run mesen-s, bsnes, and snes9x. That is not MesenCE and not ares.
6. Quality cost of int4 and post-training ternary quantization for these particular small checkpoints (see [math.md](math.md) section 5.5).
7. An intermediate open llama2.c checkpoint exists. The MIT-licensed tiny1m release has width 128, FFN width 352, four layers, two full KV heads, a separate output matrix and 256 trained positions. Its published tokenizer matches the stock tokenizer byte for byte. The paired Rust evaluation and device memory budget are in [the sizing study](math.md#paired-tiny1m-candidate-study). [Published checkpoint](https://huggingface.co/shibatch/tiny1m/tree/fdacad8ff9dc27bd72c77d3684075a494be1ba11).
8. The PPU multiplier's latch behavior on a console or an independent emulator when NMI or HDMA writes interleave. The small Rust 65816 core in `mac-check` follows the documented rule and shows that a latch write changes the dot product. That core is not the second lineage. The result rows of the same bench, with no NMI, matched on mesen-s and snes9x. The interleaved write was not run there.

## 8. Optimization rules, rechecked Dec 9, 2026

The kernel and cartridge rules are in [optimization.md](optimization.md). They restate the timing and multiply pages above as instructions: FastROM code, weights streamed from ROM, hot state in the low WRAM mirror, 16-bit accumulator with 8-bit index, no self-modifying stub, NMI limited to a cancel flag. The SNESdev Timing page was last edited May 14, 2026. The Multiplication page's current revision is 3 September 2025. A re-read on Dec 9, 2026 changes neither the clocks in section 1 nor the multiply behavior in section 3. The init page, last edited 17 February 2024, is optimization rule 16. A cross-check of the same bus and register facts against Anomie's register doc and memory map is in [65816-optimization.md](65816-optimization.md) section 9. The copies opened on Dec 10, 2026 name `MEMSEL` bit 0: Anomie timing rev 1160, memory map rev 1160 note 2, and register doc rev 1157 (`-------f`). fullsnes and SNESdev call it bit 0, and this repo keeps bit 0. The same timing doc gives a 40-cycle pause per scanline. The WDC absolute entry 1a puts the low byte on the lower address. Notes 1, 2, 4, 5, 6, and 8 in the same 13 Mar 2024 datasheet were read against Table 5-7. They match the opcode-cycle claims, except that entry 19a implied transfers stay 2 cycles and do not take the 16-bit extra cycle. The subsequent Eyes and Lichty cross-check found one indexed-read timing discrepancy, tracked in #54. The assembler pin is cc65 V2.19, commit `555282497c3ecf8b313d87d5973093af19c35bd5` (decision D16). Its version string reads `V2.18 - Git 5552824`.

## Drawing a frame while the model runs

For the first Mode 1 scene (#44), prototype the status line on the 2bpp layer and the scene on a 4bpp layer. Give the cursor a distinct silhouette as well as its highlight. Inspect the actual 256 by 224 frame at normal speed. Place the brightest scene tile next to the text, then cycle its palette while moving the cursor. Record whether text, focus and the clue remain readable through every phase. The 2bpp palette groups have four entries, so a tile artist and a palette animator can unintentionally claim the same color. [SNESdev palettes](https://snes.nesdev.org/wiki/Palettes)

Publish a completed WRAM transfer list to the VBlank handler. Finish the destination address, length and data before publishing the ready flag. Have the handler leave an incomplete list alone. For a replay, change a menu label and its highlight together while deliberately delaying the last tile. Count partial menus, missed pad edges, transfer bytes and the worst input-to-visible frame delay. Derive the transfer budget from this scene with its real OAM, palette and audio work. [SNESdev VBlank routine](https://snes.nesdev.org/wiki/VBlank_routine) and [PPU memory access](https://snes.nesdev.org/wiki/Reading_and_writing_PPU_memory)

A crowd can fit in OAM and still lose objects along one horizontal band. Stage the cursor, actors and effects on the same scanline. Test the limits of 32 objects and 34 eight-pixel sprite slivers separately. Capture the crowded line and replay the ordinary scene with input acknowledgement visible. This qualifies the scene art and its sprite ordering in addition to the host packing algorithm. [SNESdev sprites](https://snes.nesdev.org/wiki/OAM)

During a projection, the PPU multiplier and the shared Mode 7 latch belong to the kernel. Include the VBlank handler and its DMA destinations in the ownership check. Test one allowed display update and one deliberately clobbered product, then compare the projection outputs and the rendered frame. The clean screen and the exact dot product are separate observations.


### Verifying the joypad read during a visible frame

The automatic controller poll can begin after VBlank starts. Reading JOY1
when the busy bit first looks idle can return the preceding frame's buttons.
The `pad-live` ROM enables auto-read at $4200 and waits for a new VBlank,
then observes $4212 bit 0 become set and clear in that same blank. If the
blank ends first it retries at the next edge. It reads the word at $4218
only after completion. The rendered keyboard stays on screen throughout.
[SNESdev VBlank routine](https://snes.nesdev.org/wiki/VBlank_routine)
and [ares CPU timing](https://github.com/ares-emulator/ares/blob/master/ares/sfc/cpu/timing.cpp).

Mesen-S and Snes9x both returned all 16 expected port-one words, including
presses, releases and a simultaneous shoulder and face button. The callback
changes buttons once per emulator frame. A second build reads JOY1 during
the preceding active display. Both cores rejected that build on its sample
sequence. This receipt covers input timing on the displayed keyboard.
Applying the input to the composer and budgeting it during model work are
the next integration steps. The original 38-event scripted screen remains
the composer and pixel regression.

The playable editor waits for the automatic JOY1 read to begin and finish. It derives new presses from successive samples. The map transfer selects channel 0, mode 1 and B-bus address $18, which alternates writes to the low and high VRAM data ports. For a 2048-byte map the documented eight master clocks per DMA byte account for 16,384 transfer clocks before startup and synchronization. This is a transfer budget. The framebuffer checks in verification.md establish the resulting pixels. [Controller and DMA timing](https://wiki.superfamicom.org/timing), [DMA mode 1](https://wiki.superfamicom.org/grog%27s-guide-to-dma-and-hdma-on-the-snes).

## Electronic performance on the sound CPU

The July 2025 [Super MIDI Pak Collab](https://supermidipak.bandcamp.com/album/super-midi-pak-collab) took MIDI compositions through SPC conversion and rendered the compilation on SNES. That makes the sound CPU itself an interesting target for finished arrangements. [Night Bus](night-bus.md) publishes whole emulator takes so the transition back to the hook is audible in context.

The [Terrific Audio Driver instruction reference](https://github.com/undisbeliever/terrific-audio-driver/blob/main/docs/bytecode-assembly-syntax.md) treats delay before vibrato and pitch slides without another key-on as explicit musical decisions. Night Bus applies the first idea in original SPC700 code. Fast notes stay straight and long ones bend. The final voice plays the tune three sixteenths late, then trades that role for a rising and falling line. A follow-up listening test could compare the same bass phrase with tied slides and fresh attacks. No external code, songs or samples enter the cartridge.
