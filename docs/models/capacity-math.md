# The mathematics of the assistant cartridge

Status: design study, not a receipt. The question it answers: can a flagship assistant cartridge hold about 27M stored ternary weights with about 2M active per token on a 6 MiB ExHiROM board (D24), and about 17M on a 4 MiB HiROM sibling, and what does each token cost? The shape studied is a sparse routed mixture of experts over a recurrent core, with hashed n-gram memory and fact data in ROM. The short answer is in section 1: a byte can index at most four ternary weights directly, so the default format holds about 22M and 13.6M, and 27M and 17M need a five-per-byte format that has not been trained yet. The plan that uses this study is [model-program.md](model-program.md). The companion studies are [agentic-system.md](agentic-system.md) and [quantization-and-cores.md](quantization-and-cores.md).

Nothing here has run on a console or an emulator. Every speed below is an estimate with no parity tier unless it is marked [receipt], in which case it is quoted from the repository with the tier stated there.

Contents: 0 conventions, 1 ternary storage, 2 lookup kernel, 3 overflow and precision, 4 recurrent numerics, 5 sparse routing and budgets, 6 n-gram memory, 7 facts in ROM, 8 time, 9 on-console learning, 10 sampling and determinism, 11 decision numbers, 12 additions to docs/math.md, 13 open questions, 14 references.

## 0. Conventions, constants and sources

### 0.1 Tags

- [receipt]: quoted from repository documents, with the parity tier given there.
- [cycle table]: computed here from published instruction cycle counts and the bus model. An estimate. No parity tier.
- [estimate]: modelled. No parity tier.
- [derived]: exact arithmetic from stated definitions (counts, bounds).
- [sample]: measured on the host on the small text sample of 0.5. Not a console measurement.

The repository's own history is that cycle-table estimates landed 2.3 to 2.5 times optimistic once built (Design B: 134 clocks per MAC estimated, 313 to 331 measured; docs/models/language-models.md). Every [cycle table] figure here should be read with that factor in mind. Section 8 carries it explicitly.

### 0.2 Constants

| Symbol | Value | Source |
|---|---|---|
| F | 21,477,273 master clocks per second (NTSC) | docs/research.md |
| fast cycle | 6 clocks: FastROM fetch or read in banks $80-$FF, internal cycles | SNESdev wiki, Timing |
| slow cycle | 8 clocks: WRAM, SRAM, any ROM access through banks $00-$7D | SNESdev wiki, Timing |
| refresh | 40 clocks per 1,364-clock line, so wall time = CPU time x 1.030 | docs/research.md |
| field | 357,368 clocks (262 x 1,364) | [derived] |
| live factor | 1.25 for display, NMI and audio service during inference | repository planning factor |
| V, context | 512 tokens, 256 positions | task statement |

Repository receipts used as anchors: the stock int8 model costs 7.21 s per token at position 1 and 27.75 s at position 255 [receipt, T1/T2 parity, FastROM bus model]; the useful int8 loop fits 1,115 + 313.3 x cols clocks per row and each classifier row pays 5,466 clocks outside the loop [receipt, docs/models/language-models.md]. The group-of-three ternary kernel figure of 58 clocks per group in that document is itself a cycle-table estimate, not a receipt.

### 0.3 Instruction timings used

Cycle counts are from the WDC W65C816S datasheet opcode and operation tables (the same source the repository uses) cross-checked against the 6502.org tutorial "65C816 Opcodes" (http://www.6502.org/tutorials/65c816opcodes.html), whose formulas are quoted in the third column (m = 1 for an 8-bit accumulator, x = 1 for 8-bit index registers, p = 1 on a page cross, w = 1 when the low byte of D is nonzero). Clocks assume code in FastROM. Each fetch or internal cycle is 6 clocks. Each data cycle is 6 (FastROM), or 8 (WRAM, SlowROM, SRAM).

| Instruction | Cycles | Formula | Clocks |
|---|---|---|---|
| `ldx abs,y`, 8-bit index, no page cross | 4 | 6-2x+xp | 18 + 6 = 24 FastROM data, 26 SlowROM data |
| `adc abs,x`, 16-bit A, table in WRAM | 5 | 6-m-x+xp | 18 + 16 = 34 |
| `adc long,x`, 16-bit A, table in WRAM | 6 | 6-m | 24 + 16 = 40 |
| `adc abs,x`, 8-bit A | 4 | 6-m-x+xp | 18 + 8 = 26 |
| `adc long,x`, 8-bit A | 5 | 6-m | 24 + 8 = 32 |
| `lda dp`, `adc dp`, `and dp`, `sta dp`, 16-bit A | 4 | 4-m+w | 12 + 16 = 28 |
| `lda abs`, `sta abs`, 16-bit A, WRAM | 5 | 5-m | 18 + 16 = 34 |
| `sta long,x`, 16-bit A, WRAM | 6 | 6-m | 24 + 16 = 40 |
| `ldx dp`, `ldy dp`, 8-bit index | 3 | 4-x+w | 12 + 8 = 20 |
| `ldy abs,x`, 8-bit index, ROM data | 4 | 6-2x+xp | 24 |
| `inc dp`, 8-bit | 5 | read, modify, write | 6+6+8+6+8 = 34 |
| `pha`, 16-bit A | 4 | 4-m | 6+6+16 = 28 |
| `lda #imm16`, `eor #imm16` | 3 | 3-m | 18 |
| `dey`, `clc`, `sec`, `tax`, `asl a` | 2 | | 12 |
| branch not taken / taken | 2 / 3 | | 12 / 18 |
| `jmp abs` | 3 | | 18 |
| `mvn`, per byte, RAM to RAM or SRAM | 7 | | 18 + 8 + 8 + 12 = 46 |

### 0.4 Memory map facts used

- HiROM: banks $C0-$FF are full 64 KiB ROM banks, FastROM capable. Banks $80-$BF show the low 8 KiB of WRAM at $0000-$1FFF and the upper half of the matching ROM bank at $8000-$FFFF.
- ExHiROM (decision D24): banks $80-$FF map the first 4 MiB and can run FastROM. Everything past 4 MiB is reachable only through banks $00-$7D, which are always SlowROM. The header sits at ROM offset $40FFC0 (SNESdev wiki, Memory map).
- WRAM is 128 KiB at $7E:0000-$7F:FFFF. Only the low 8 KiB is visible inside other banks, and only in $00-$3F and $80-$BF.

Two consequences recur below. An `abs,x` table read uses the data bank register, so a table in the 8 KiB mirror forces the weight codes into the $8000-$FFFF half of a bank in $80-$BF: only 2 MiB of the fast 4 MiB. A `long,x` table read carries its own bank, so tables can sit anywhere in WRAM and codes anywhere in ROM, at 6 extra clocks per group.

### 0.5 Text sample

Token statistics marked [sample] come from 959 KB of English Wikipedia sentences (20 articles, 588,719 tokens) encoded with the pinned 512-piece vocabulary by a host script. It is a small, narrow sample. It understates distinct n-gram counts at corpus scale and is used only for orders of magnitude.

| Quantity [sample] | Value |
|---|---|
| bytes per token, general English | 1.629 (a TinyStories-style sentence gave 2.91) |
| distinct tokens used | 233 of 512 |
| entropy, held out, order 0 / 1 / 2 | 6.526 / 4.735 / 3.577 bits per token |
| unigram collision number N2 = 1 / sum p^2 | 60.7 (max p = 0.0463) |
| bigram contexts: distinct, N2, max p | 12,335; 933.6; 0.0090 |
| trigram contexts: distinct, N2, max p, singletons | 81,775; 5,191; 0.0037; 46% |

## 1. Ternary storage

### 1.1 The information bound and the candidate formats

A trit carries log2(3) = 1.585 bits. Absmean ternary quantization (BitNet b1.58, arXiv 2402.17764) of Gaussian weights sets a weight to zero when |w| < 0.5 mean|w| = 0.399 sigma, so p(0) = 0.310 and p(+1) = p(-1) = 0.345. The entropy of that source is 1.583 bits [derived]. A fixed radix-3 code at 1.6 bits per weight is within 1.1% of the entropy, so no entropy coder is worth a decode loop on this CPU.

The useful formats are those whose stored byte is directly a table index. Table 1 lists them. Kernel cost is the inner loop only, with `long,x` tables and FastROM data (section 2). "Entries" is the table size per group.

Table 1. Packing formats [derived] and inner-loop cost [cycle table, estimate, no parity tier].

| Format | Weights per byte | Bits per weight | Share of log2(3) used | Entries | Inner loop, clocks per weight | Constraint |
|---|---|---|---|---|---|---|
| T3: 3 trits per byte | 3 | 2.667 | 59.4% | 27 | 21.3 (19.3 with mirror tables) | none |
| T4: 4 trits per byte | 4 | 2.000 | 79.2% | 81 | 16.0 (14.5 with mirror tables) | none |
| N2: 2 bits per trit, 4 per byte | 4 | 2.000 | 79.2% | n/a | over 30 (shift and mask) | dominated by T4 |
| TL2 style: 3 trits in 5 bits | 4.8 | 1.667 | 95.1% | 27 | over 35 (unaligned bit fields) | dominated by T5D |
| T5D: 5 trits per byte, decoded | 5 | 1.600 | 99.1% | 27 + 9 | 34.4 | none |
| T5N: 5 trits per byte, narrow | 5 | 1.600 | 99.1% | 243 one-byte | 15.5 to 17.5 | group L1 of activations <= 127 |
| S5: 5 ternary, at least 2 zeros | 5 | 1.600 | n/a | 128 | 12.8 | weights constrained |
| T3B2: 3 ternary + 2 binary | 5 | 1.600 | n/a | 108 | 12.8 | 2 of 5 weights lack a zero |
| B7: 7 binary | 7 | 1.143 | n/a | 128 | 9.1 | no zeros |

T-MAC (arXiv 2407.00088) and bitnet.cpp (arXiv 2410.16144, 2502.11880) are the source of the lookup idea. bitnet.cpp's TL1 packs 2 weights in 4 bits (2.0 bits per weight) and TL2 packs 3 weights in 5 bits (1.67 bits per weight) using one sign bit and a 4-bit index. Those layouts suit SIMD shuffles. On the 65816 the right unit is the byte, because a byte loads straight into an index register.

### 1.2 The direct-index limit

Claim. In the kernel `ldx CODES,y` / `adc TABLE,x` with a 16-bit accumulator, one code byte can select among at most 128 table entries. So at most 4 trits (81 patterns) fit one directly indexed byte, and 2.0 bits per weight is the density limit of direct indexing for unconstrained ternary weights.

Proof. The code must be loaded with 8-bit index registers, since a 16-bit `ldx` would fetch two code bytes. X then ranges over 0..255 and addresses the bytes TABLE+X and TABLE+X+1. Two entries are independent only if their byte pairs are disjoint, so usable X values differ by at least 2, and at most 128 exist. 3^4 = 81 <= 128 < 243 = 3^5. End of proof.

The stored T4 byte is therefore the pattern rank times two. Three routes reach 5 weights per byte anyway:

(a) Decode (T5D). Split the byte c = 9a + b and look up both halves through two ROM tables of pre-doubled indexes:

```
    ldx ROW            ; 3 cyc  20 clk   row index
    ldy CODES_g,x      ; 4 cyc  24 clk   code byte, 0..242
    ldx D3,y           ; 4 cyc  24 clk   2a
    adc f:T3_g,x       ; 6 cyc  40 clk   27-entry table
    ldx D2,y           ; 4 cyc  24 clk   2b
    adc f:T2_g,x       ; 6 cyc  40 clk   9-entry table
```

172 clocks per byte, 34.4 clocks per weight [cycle table], 178 when the codes and decode tables sit in SlowROM. That is 2.15 times the T4 loop.

(b) Narrow accumulate (T5N). Use an 8-bit accumulator and one-byte entries, so X can step by 1 and all 243 patterns are reachable. Let the carry flag run from one add into the next and count carry-outs:

```
    ldx CODES_g,y      ; 4 cyc  24 clk
    adc f:T_g,x        ; 5 cyc  32 clk   8-bit entry in 0..255
    bcc :+             ; 3 cyc  18 clk taken, 12 not taken
    inc K              ; 5 cyc  34 clk   carry count
:
```

Each step satisfies A' + 256 c' = A + e + c, where c is the carry in and c' the carry out. Summing over the row with A = 0 and c = 0 at the start gives the exact identity [derived]

    sum of entries = A_final + 255 K + c_final,

so the carry never needs clearing. The cost is 74 + 28 p clocks per byte, where p is the probability of a carry-out. Entries are biased to be non-negative with the per-group bias B_g = sum |x_i| (section 2.2), so p is about B_g / 256: 15.5 clocks per weight at p = 0.125 and 17.5 at p = 0.49 [cycle table]. The price is precision: every entry must fit a byte, so 2 B_g <= 255, which holds when |x_i| <= 25 for all five inputs (about 5.7 bits of activation) or under a group saturation rule. BitNet a4.8 (arXiv 2411.04965) is evidence that ternary models tolerate low-bit activations in large models. Whether a 2M-active model does is unmeasured.

(c) Constrained codes. Fill the 128 slots with 5-weight patterns. S5 keeps the ternary 5-groups that have at least 2 zeros: C(5,2) 8 + C(5,3) 4 + C(5,4) 2 + 1 = 131 patterns, trimmed to 128. T3B2 gives three weights the full ternary alphabet and two weights only {-1, +1}: 27 x 4 = 108 patterns. Both use the plain two-instruction kernel on 5 weights at once: 64 clocks per byte, 12.8 clocks per weight [cycle table]. The constraint is real: at p(0) = 0.31 only 49% of unconstrained 5-groups already have two zeros [derived], so the quantizer must project during training.

### 1.3 Exact stored-weight counts

"Reserve" means every ROM byte that is not a weight code: program, embeddings, lookup tables, n-gram memory, facts, snapshots, header.

Table 2. Stored ternary weights after a reserve [derived].

| ROM, reserve | T3 (2.667) | T4 (2.0) | 24 trits per 5 bytes (1.667) | 5 per byte (1.6) |
|---|---|---|---|---|
| 4 MiB, 256 KiB | 11,796,480 | 15,728,640 | 18,874,368 | 19,660,800 |
| 4 MiB, 512 KiB | 11,010,048 | 14,680,064 | 17,616,072 | 18,350,080 |
| 4 MiB, 768 KiB | 10,223,616 | 13,631,488 | 16,357,776 | 17,039,360 |
| 4 MiB, 1,024 KiB | 9,437,184 | 12,582,912 | 15,099,480 | 15,728,640 |
| 6 MiB, 256 KiB | 18,087,936 | 24,117,248 | 28,940,688 | 30,146,560 |
| 6 MiB, 512 KiB | 17,301,504 | 23,068,672 | 27,682,392 | 28,835,840 |
| 6 MiB, 768 KiB | 16,515,072 | 22,020,096 | 26,424,096 | 27,525,120 |
| 6 MiB, 1,024 KiB | 15,728,640 | 20,971,520 | 25,165,824 | 26,214,400 |

The headline figures of 27M and 17M are exactly the 5-per-byte column at a 768 KiB reserve (27,525,120 and 17,039,360). At T4 the same boards hold 22.0M and 13.6M.

### 1.4 Which packing maximizes quality per clock

Active weights are bounded by clocks. Stored weights are bounded by bytes. The two limits bind different matrices.

- Core matrices (mixer, router, head) run on every token. They are 0.85M to 0.96M weights, about 0.22 MiB at T4. Bytes do not matter here, clocks do. T4 is the fastest unconstrained format, so the core is T4. T3 with mirror tables is within about 3 clocks per weight of T4 on every matrix here, ahead of it on the 192-row matrices when builds are slow (Table 5), and is the fallback where tables must stay small.
- Expert matrices are stored many times over and read rarely. Bytes bind. Going from T4 to a 5-per-byte format buys 25% more experts in the same ROM. T5D pays 18.4 more clocks on every active expert weight, which is 13% to 25% of a token at the planning costs of section 5: too much. T5N pays about 5 clocks per active expert weight once its larger tables are counted (Table 5), about 4% to 7% of a token, plus the activation limit. S5 and T3B2 are faster than T4 but change what the weights can express.
- Recommendation: T4 everywhere as the default, because it is unconstrained, fastest per weight among unconstrained formats, and closest to the kernel the repository has already costed. Treat T5N (pure ternary, 1.6 bits per weight, activation L1 limit) and S5 (1.6 bits per weight, weight constraint, 20% faster) as two quantization-aware training experiments on the expert matrices only. The 27M and 17M figures need one of them to pass. Without that, plan on 22M and 13.6M minus data.

## 2. The lookup matvec kernel

### 2.1 Kernel

Weights are stored group-major: for each group g of the input, a 256-byte column page holds one code byte per output row. The row loop is straight-line over groups (a ca65 `.repeat`, operands are addresses, no weights appear as immediates):

```
row:                       ; A 16-bit, X and Y 8-bit, Y = row index in the page
    lda #0                 ; 3 cyc  18 clk
    ldx CODES+0*256,y      ; 4 cyc  24 clk   code byte = 2 x pattern rank
    adc f:TAB+0*256,x      ; 6 cyc  40 clk   biased 16-bit entry
    ldx CODES+1*256,y
    adc f:TAB+1*256,x
    ...                    ; G groups, 64 clk each
    pha                    ; 4 cyc  28 clk   biased sum to the output buffer
    dey                    ; 2 cyc  12 clk
    beq done               ; 2 cyc  12 clk
    jmp row                ; 3 cyc  18 clk
```

Per group: 64 clocks with `long,x` tables, 58 with `abs,x` tables in the mirror, plus 2 when the code byte comes from SlowROM, plus 14 when the code itself runs from SlowROM (seven fetched bytes). Per row: c_row = 88 clocks. The stack pointer is the output pointer. An interrupt during the loop pushes below S, into slots the loop has not written yet, so it cannot corrupt finished rows. The repository's planning figure for per-row cost is about 130 clocks.

Table 3. Inner-loop clocks per weight [cycle table, estimate, no parity tier].

| Group size | Mirror tables, fast data | Long tables, fast data | Long tables, slow data | Slow data surcharge |
|---|---|---|---|---|
| g = 2 | 29.0 | 32.0 | 33.0 | +1.00 |
| g = 3 | 19.3 | 21.3 | 22.0 | +0.67 |
| g = 4 | 14.5 | 16.0 | 16.5 | +0.50 |

### 2.2 Tables: definition, bytes and build cost

For a group with activations x_1..x_g and pattern trits t_i(c) in {-1, 0, +1}:

    e(c) = B_g + sum_i t_i(c) x_i,   B_g = sum_i |x_i|,   0 <= e(c) <= 2 B_g.

The bias makes every entry non-negative so the carry flag stays clear across the whole row (section 3.1). The row result is acc - B with B = sum_g B_g = ||x||_1, which the build accumulates as it goes.

Bytes per group are 2 x 3^g: 18 (g = 2), 54 (g = 3), 162 (g = 4), or 256 when each group gets its own page. With M table bytes available, the widest input is n_max = g floor(M / (2 x 3^g)).

Table 4. Widest input that fits [derived].

| Table space M | g = 2 | g = 3 | g = 4, packed | g = 4, page per group |
|---|---|---|---|---|
| 8,192 B (whole mirror) | 910 | 453 | 200 | 128 |
| 6,144 B (mirror less direct page, stack and shadows) | 682 | 339 | 148 | 96 |
| any WRAM through `long,x` | no practical limit | | | |

So at d = 192 the mirror kernel works at g = 3 (3,456 B) and not at g = 4 (7,776 B packed). The g = 4 kernel at this width needs `long,x`. A per-expert hidden table (64 inputs, 2,592 B at g = 4) does fit the mirror.

Build. Walk the 3^g patterns in reflected ternary Gray order, so each entry is the previous entry plus or minus one activation: one `adc` or `sbc` and one store, with the running value kept in A. The packer numbers patterns by Gray rank, which is free on the host. With direct-page stores (table page under D) an entry costs 56 to 62 clocks, with `abs` or `long` stores 68 to 80, plus a `sec` or `clc` on about half the steps when the direction flips. Including a per-group prologue (absolute values, negations, bias sum):

- b_2 = 330, b_3 = 680, b_4 = 1,400 clocks per input element [cycle table], with b_4 between 1,300 and 1,700 depending on where the tables live.
- The repository's planning figures are 1,200 (g = 3) and 2,470 (g = 4) [estimate, docs/models/language-models.md]. Both sets are carried below.
- T5N builds 243 one-byte entries per 5 inputs as the outer sum of a 27-entry and a 9-entry table: about 2,750 clocks per input [cycle table], 4,000 for planning.

A table is built once per distinct input vector and shared by every row that reads it. In a pre-norm block the gate and candidate projections share one input, and all active experts plus the router share another.

### 2.3 Cost model

For a matrix with n inputs and R rows sharing one table:

    c(g, n, R) = c_grp / g + c_row / n + b_g / R      clocks per weight,

with c_grp = 64 (long tables) or 58 (mirror tables), c_row = 88, and 2 / g more for SlowROM codes.

Table 5. Clocks per weight for the matrices of section 5 (d = 192, f = 64), cycle-table build / planning build [estimate, no parity tier]. T4 uses the mirror at width 64 and long addressing at width 192.

| Matrix | n | R | T3, mirror | T4, placement above | T5N, long |
|---|---|---|---|---|---|
| mixer gate and candidate | 192 | 384 | 21.6 / 22.9 | 20.1 / 22.9 | 23.8 / 28.3 |
| mixer output | 192 | 192 | 23.3 / 26.0 | 23.8 / 29.3 | 31.0 / 38.7 |
| expert up-projections and router | 192 | 628 | 20.9 / 21.7 | 18.7 / 20.4 | 21.0 / 24.2 |
| expert down-projection | 64 | 192 | 24.2 / 27.0 | 23.2 / 28.7 | 33.0 / 40.8 |
| head | 192 | 512 | 21.1 / 22.1 | 19.2 / 21.3 | 22.0 / 25.7 |

Break-even depends on placement [derived from the model]. For T3 in the mirror and T4 in long WRAM at width 192, the crossover is `R = (b_4 - b_3) / (58/3 - 64/4)`. This gives 216 rows by the cycle table and 381 with planning builds. At width 64 both tables fit the mirror. The continuous estimate there is about 149 and 263 rows. For a packed row, replace `n/g` by `ceil(n/g)` and charge the actual partial-group table build. T3 needs 22 groups at width 64 and T4 needs 16. Measure table builds and rows by width and placement before selecting the format.

Break-even against a multiplier. A lookup beats a multiply chain costing c_mul clocks per MAC when R > b_g / (c_mul - c_grp / g).

Table 6. Rows sharing a table beyond which the lookup wins, g = 3 / g = 4 [estimate].

| Multiply cost per MAC | Cycle-table builds | Planning builds |
|---|---|---|
| 313.3, stock useful loop [receipt] | 2.3 / 4.7 | 4.1 / 8.3 |
| 134, Design B cycle estimate | 6.0 / 11.9 | 10.6 / 20.9 |
| 86.5, ternary gather [reported, docs/research.md] | 10.4 / 19.9 | 18.4 / 35.0 |

Every matrix in this design has R >= 192, so the hardware multiplier is not competitive for matrix products. It keeps its job in the elementwise steps (norm scale, gate blend).

### 2.4 FastROM against SlowROM for weight reads

A code byte from SlowROM costs exactly 2 more clocks. The repository has the matching receipt: moving only the weights between speeds changed a 64-byte row by 128 clocks (docs/65816-optimization.md). At T4 that is 0.5 clocks per weight, 3.1% of the inner loop. For the 6 MiB budgets of section 5 the whole surcharge is 0.005 to 0.02 s per token. Decision D24's caveat is real and negligible, provided the program itself stays in $80-$FF. Cold data (n-gram rows, facts, snapshots) should fill the slow region first, then the least-used experts.

### 2.5 Nibble codes, sign folding and incremental builds

- A byte holding two 2-trit nibbles is just a T4 code under a worse numbering: 81 of 256 values used, and as a 16-bit index it breaks the 128-entry limit. Radix-3 rank times two is the right encoding.
- Sign folding (store half the table, e(-c) = 2 B_g - e(c)) halves the build. It needs a data-dependent add-or-subtract per group, which is a branch of at least 15 clocks, 3.75 clocks per weight at g = 4. The build saving is b_4 / (2R) = 3.6 clocks per weight at R = 192 and less for larger R. No gain for any matrix here.
- Gray-code building is the incremental build that pays: it is already in b_g.
- Table reuse across tokens does not apply: every activation changes each token.

### 2.6 Column pages and shared code

A matrix with R rows uses R bytes of each 256-byte column page. With d = 192 and f = 64 an expert has 48 up columns of 64 rows and 16 down columns of 192 rows, 6,144 B in all. Pairing each down column with one up column in a page (192 + 64 rows), and packing the remaining 32 up columns four experts to a page, tiles exactly: 24 pages per expert, no padding [derived]. Ten experts fill 240 of the 256 pages of a 64 KiB bank. Every bank uses the same layout, so ten slot variants of the unrolled routine (about 450 B each) serve all experts, and the data bank register selects the expert group. Experts past 4 MiB use the same code with a bank in $40-$7D.

## 3. Overflow and precision bounds

### 3.1 Exactness of the biased 16-bit accumulator

Claim. With the biased tables of 2.2, a row sum is exact for every ternary weight row if and only if B = ||x||_1 <= 32,767.

Proof. After the last group the accumulator holds U = B + S, where S = sum w_i x_i is the true dot product and |S| <= B. Every entry is non-negative, so partial sums are monotone and bounded by sum_g 2 B_g = 2B. If 2B <= 65,535 no partial sum wraps, the carry flag stays clear, and `adc` never adds a stray carry. Then S = U - B and |S| <= B <= 32,767 fits a signed word. Conversely, if B >= 32,768 the row whose weights equal the signs of the activations gives U = 2B >= 65,536, which wraps. End of proof.

For activations clipped to the symmetric range [-A, A] (so -128 is excluded) the bound is B <= nA, and the largest safe clip is A_max(n) = floor(32,767 / n).

Table 7. Largest symmetric clip for a single-chunk row [derived].

| n | 128 | 160 | 192 | 256 | 258 | 259 | 320 | 384 | 512 | 768 | 1,024 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| A_max | 255 | 204 | 170 | 127 | 127 | 126 | 102 | 85 | 63 | 42 | 31 |

A natural first case, 128 groups of 3 at |a| <= 127, has B up to 48,768 and fails. The choices, with costs:

1. Clip to A_max(384) = 85, about 6.4 bits of activation. Free in time, costs precision.
2. Chunk the row. Split it into chunks of at most 258 inputs, keep an exact 16-bit sum per chunk, and fold each into a 24-bit total. One fold costs about 100 clocks per row, so 0.26 clocks per weight at n = 384 [cycle estimate]. Chunks needed at |a| <= 127: ceil(n / 258), so 1 up to 258 inputs, 2 up to 516, 3 up to 774, 4 up to 1,032.
3. Carry a 24-bit accumulator through the loop (a carry test per group): 18 more clocks per group, 4.5 clocks per weight at g = 4. Never better than chunking.
4. Prove a smaller B from the normalization (3.3), and keep the full clip.

For the design of section 5 none of this is needed in the main path. At d = 192, B <= 192 x 127 = 24,384. A per-expert hidden vector has B <= 64 x 127 = 8,128. The combined 512-wide hidden layer of eight experts would reach 65,024, so each expert's down-projection is its own exact row pass with its own requantization, and the eight results are added in the residual domain. That is a format decision, and the reference must mirror it.

T5N has two conditions: 2 B_g <= 255 for every group (each entry fits a byte), and at most 255 carry-outs per row so the 8-bit carry count cannot wrap. The second holds when the sum of entries is at most 255 x 255 = 65,025, which B <= 32,512 guarantees.

### 3.2 Requantization and rounding (#94, #104)

Each row output is y = round(P / 2^s) with P = S m, where the scale is an integer numerator m (unsigned 8-bit) and a shift s, as #104 requires. Single rounding (#94) means P is formed exactly and rounded once, ties away from zero:

    y = sgn(P) floor((|P| + 2^(s-1)) / 2^s) = floor((P + 2^(s-1) - [P < 0]) / 2^s).

Check at s = 8: P = 128 gives 1, P = -128 gives -1, P = -127 gives 0, P = -384 gives -2. The product P fits signed 24 bits for |S| <= 32,767 and m <= 255. The rounding intermediate needs its own bound. At the maximum positive product, adding half for s >= 17 can exceed signed 24 bits. Use a wider intermediate or a quotient and remainder implementation, or prove the encoded shift and scale exclude this case.

- A matrix whose output feeds a norm needs no numerator, since the norm is scale invariant up to rounding. Use m = 1 and a fixed s. With s = 8 the result is the high byte after adding 127 + [S >= 0]: about 40 to 50 clocks per row, 0.2 clocks per weight at n = 192 [cycle estimate].
- A matrix that writes into the residual stream (mixer output, expert down-projection, memory projection) carries one (m, s) per matrix. A signed 16 x 8 PPU multiply costs about 170 clocks, 0.9 clocks per weight at n = 192 [cycle estimate], and directly covers m <= 127. Numerators 128 to 255 require a tested unsigned correction or a different encoding and cost bound.
- Biased rounding could fold into the table bias, but differs from ties-away on exact negative ties. Retain the explicit rounding step in this estimate pending the #94 contract.
- Two-stage rounding (to 16 bits, then to 8) can differ from single rounding by one LSB and is excluded.

### 3.3 Normalization in integers

RMSNorm gives a provable L1 bound. For any real vector with root mean square rho, Cauchy-Schwarz gives ||x||_1 <= sqrt(n) ||x||_2 = n rho, with equality when all magnitudes are equal. After rounding, B <= n rho + n / 2. So the exactness condition holds for every input when rho <= rho_max(n) = (32,767 - n/2) / n.

| n | 128 | 192 | 256 | 384 | 512 |
|---|---|---|---|---|---|
| rho_max | 255.5 | 170.2 | 127.5 | 84.8 | 63.5 |

With learned gains g the bound becomes rho sqrt(n) ||g||_2, a constant the packer computes per layer. The weakness is that an integer RMSNorm (square table, reciprocal-square-root table) only approximates rho, so the table's worst relative error must be added to the proof.

A mean-absolute norm gives the bound by construction. Define, for a residual vector r,

    s = sum_i |r_i|,   x_i = round(r_i T / s).

Then B = sum |x_i| <= T + n / 2 for every input, including when the reciprocal of s is truncated downward. It needs no squares and no square root: one sum of absolute values, one reciprocal per layer, one multiply per element. For Gaussian-like vectors mean |v| = 0.798 rms, so T = 0.8 n rho reproduces the RMSNorm scale. L1-norm batch normalization (arXiv 1802.09769) is precedent for L1 statistics in normalization, not proof that a mean-absolute layer norm matches RMSNorm in a small language model. That needs a training comparison.

Whichever norm is used, the table build computes B exactly as a by-product (it sums the B_g). The console therefore knows before the first row whether the exactness condition holds, at the price of one compare per table.

### 3.4 The residual stream

Keep the residual as signed 16-bit words and clip every sublayer output to |y| <= Y. With 2L sublayers, the embedding and one memory injection, |r| <= (2L + 2) Y. For L = 6 and Y = 2,047 that is 28,658 <= 32,767 [derived]. For L = 8 the same proof needs Y <= floor(32,767 / 18) = 1,820. Count additional memory injections in the bound. The stock model reaches safety with a measured clamp: docs/math.md records 13 clamped RMSNorm outputs on the receipt prompts [receipt].

### 3.5 What the Rust reference must assert

1. At every table build: B <= B_decl(layer, matrix) <= 32,767 (T4) or 32,512 (T5N), and for T5N every B_g <= 127. B_decl is the per-layer accumulator bound #104 asks the package to declare.
2. Every activation lies in [-A, A] for the declared clip A, and -128 never occurs.
3. For T3 and T4 the unsigned row accumulator cannot carry out: U <= 65,535 after every group. T5N deliberately accumulates low-byte carries. Assert each entry fits a byte, the carry count stays in range and the recovered sum is exact.
4. Requantization is the single-rounding formula of 3.2, and the count of outputs that hit the clip Y is reported per matrix. Rows declared clip-free must count zero on the gate corpus.
5. |r| <= (sublayers so far + 2) Y after every residual add.
6. In the recurrent update, 0 <= Z <= 2^q and the new state lies between the old state and the candidate (4.1).
7. Ties in top-k routing and in the sampler resolve to the lowest index.
8. Results do not depend on group order: the test evaluates rows in two different group orders and compares. This holds exactly when 1 to 3 hold, because integer addition without overflow is associative.
9. Where a bound is static (mean-absolute norm: T + n/2 <= B_decl; residual: (2L + 2) Y <= 32,767) the converter proves it at pack time and refuses the package otherwise.

## 4. Recurrent core numerics

### 4.1 Update, formats and error bound

The core follows minGRU (Were RNNs All We Needed?, arXiv 2410.01201): z_t = sigmoid(W_z x_t), c_t = W_c x_t, h_t = (1 - z_t) h_{t-1} + z_t c_t. Gate and candidate depend only on the input, so both are plain lookup matvecs on one shared table, and state errors do not feed back into later gates of the same layer.

Fixed point. The state h is a signed 16-bit word with F fractional bits below the activation LSB (F = 8). The gate is an integer Z in [0, 2^q] with z = Z / 2^q. The candidate c is in state units. The update is

    h' = round(((2^q - Z) h + Z c) / 2^q),   ties away from zero.

Properties [derived]:

1. Convexity. h' lies between min(h, c) and max(h, c), because rounding a convex combination of two integers cannot leave their interval. So |h_t| <= max(|h_0|, max_s |c_s|) for all t. The state is bounded by the candidate clip forever. No saturation logic, no overflow at any length.
2. Exact hold and exact overwrite. Z = 0 gives h' = h and Z = 2^q gives h' = c with no rounding.
3. Error recursion. Let h*_t be the same recursion in exact arithmetic with the same Z and c. The error eps_t = h_t - h*_t obeys eps_t = (1 - z_t) eps_{t-1} + delta_t with |delta_t| <= 1/2 state LSB, so

       |eps_T| <= (1/2) sum_{t=1..T} prod_{s=t+1..T} (1 - z_s).

   The worst case is every gate at the smallest nonzero value 2^-q: |eps_T| <= 2^(q-1) (1 - (1 - 2^-q)^T) <= 2^(q-1) state LSB. In activation units that is 2^(q-1-F).
4. Dead zone. The increment round(Z (c - h) / 2^q) is zero whenever |c - h| < 2^(q-1) / Z state LSB. At Z = 1 the state stalls within 2^(q-1) state LSB of its target, which is the bound of item 3, so that bound is tight.
5. Typical size. If the per-step rounding errors are independent and uniform, the stationary RMS error is 1 / sqrt(12 z (2 - z)) state LSB.

Rule: F >= q. With the same quantized gates, candidate and initial state, eight fractional bits with q <= 8 keep the stated recurrence rounding bound at or below half an activation LSB. Sub-LSB stalls can remain. Measure additional drift from quantized gates, candidates and changes between layers against the float network.

Table 8. Worst-case accumulated rounding error in state LSB [derived].

| Smallest gate | T = 256 | T = 1,024 | T = 4,096 | Any T | Stationary RMS |
|---|---|---|---|---|---|
| 1/16 (q = 4) | 8.0 | 8.0 | 8.0 | 8 | 0.83 |
| 1/64 (q = 6) | 31.4 | 32.0 | 32.0 | 32 | 1.64 |
| 1/128 (q = 7) | 55.4 | 64.0 | 64.0 | 64 | 2.31 |
| 1/256 (q = 8) | 81.0 | 125.7 | 128.0 | 128 | 3.27 |

With F = 8, divide by 256: at most 0.5 activation LSB at q = 8 and 0.25 at q = 7, and about 0.01 activation LSB RMS. With an 8-bit state (F = 0) the q = 8 bound is 128 activation LSB and the dead zone swallows every slow update. A 16-bit state is required, not a refinement.

The error does not grow between 256 and 4,096 steps. It saturates, because the recursion is a contraction in h. The long-context risk in a quantized minGRU is the dead zone, not drift, and F >= q removes it.

### 4.2 The gate multiply

The PPU multiplier takes a signed 16-bit and a signed 8-bit operand and returns 24 bits. A signed 8-bit gate holds 0..127, so q = 7: Z and 128 - Z both lie in 1..127 for interior gates, and Z = 0 (hold) and Z = 128 (overwrite) are taken by a branch. Each product is below 2^22 in magnitude and the sum below 2^23, so 24 bits suffice [derived]. Per channel: sigmoid lookup, two multiplies at about 170 clocks each, a 24-bit add, round, shift, store. That is 600 to 1,000 clocks per channel [cycle estimate], against the repository's 300 to 900 planning range. At d = 192 it is 0.12M to 0.19M clocks per layer, about 2.5% of a layer.

The interrupt handler must not write $211B or $211C while a multiply is in flight. Those registers are write-twice latches shared with the Mode 7 matrix.

### 4.3 State bytes, saves and snapshots

Per layer the state is h (2d bytes), plus 2d more if the block keeps a token-shift or second state, which matches the 4d bytes per layer counted in docs/models/arch-experiments.md. The whole model state is 4 d L bytes plus about 140 bytes of bookkeeping (n-gram key history, random state, repetition window, position).

Table 9. State size and what fits [derived]; copy time [cycle table, estimate, no parity tier].

| d, L | State with 140 B bookkeeping | ROM snapshots per 32 / 64 KiB | Raw slots in 32 KiB SRAM (2 KiB kept back) | Payload copy estimate |
|---|---|---|---|---|
| 160, 6 | 3,980 | 8 / 16 | 7 | 0.18M clocks, 8.2 ms |
| 192, 6 | 4,748 | 6 / 13 | 6 | 0.21M clocks, 9.9 ms |
| 256, 6 | 6,284 | 5 / 10 | 4 | 0.28M clocks, 13.2 ms |

A ROM "system prompt" snapshot stores the reference's integer state after the prompt. Test parity by loading it, continuing, and comparing against a console-run prefill. At d = 192 and L = 6 the complete snapshot is about 4,748 B, so up to 220 fit per MiB before alignment and catalog entries. A 200-token system prompt would take 12 to 25 minutes to prefill on the console at 40 to 80 clocks per weight [estimate]. The payload copy is about 10 ms [estimate]. Each ordered prompt combination needs its own snapshot.

The raw slot counts exclude journals, headers and redundant copies. A full snapshot save also needs a CRC, sequence handling and commit stores. Journal committed tokens separately from state snapshots. With snapshots every 16 tokens and 30 to 90 seconds per token [estimate, no parity tier], replaying 15 tokens could take 7.5 to 22.5 minutes. Measure worst resume time and test power cuts at each write boundary separately from how much committed text survives.

## 5. Sparse routing

### 5.1 Shape and counts

Per layer: a recurrent mixer with 3 d^2 ternary weights (gate and candidate 2d x d, output d x d), a learned router of E rows, E routed experts plus one shared expert, each a plain two-matrix MLP of hidden width f (2 d f weights), with k routed experts active. The head is V x d. With L layers:

    stored = L (3 d^2 + E d + (E + 1) 2 d f) + V d
    active = L (3 d^2 + E d + (k + 1) 2 d f) + V d

The reference point is the Qwen4-35B-A3B model card on Hugging Face as read on 2026-12-12: 35B parameters with 3B activated, 40 layers, hidden size 2,048, 256 experts with 8 routed and 1 shared active, plus a 20B n-gram embedding table (bigrams and trigrams, injected at layer 2). The same card family lists Qwen3-30B-A3B at 30.5B total, 3.3B active, 128 experts, 8 active. Scaled by about 1,300, that is 27M stored and 2.3M active, the shape this study started from.

Two structural choices follow from costs on this CPU:

- The experts are one block-sparse hidden layer. All active up-projections and the router read the same normalized input, so they share one table build. Each expert's down-projection has its own 64-input table.
- Experts are plain MLPs, not gated ones. The capacity study in 5.4 found gated MLPs store less at low exposure counts, and a gate would add a third matrix per expert.

### 5.2 Router cost and load balance

A learned linear router is E more rows on a table that is already built: E (48 x 64 + 88) = 3,160 E clocks at d = 192, g = 4, plus a top-k scan of about 40 clocks per expert. At E = 116 that is 0.37M clocks, 4.9% of a layer. Counted as active weights it is E d per layer (133,632 over six layers), about 0.25 s per token at 40 clocks per weight [estimate].

A state-routed table costs no matvec. Hash Layers (arXiv 2106.04426) studies routing by a hash of the tokens, with balanced, bigram, previous-token and multi-hash variants. Here it would be a ROM table from a token key to k expert indexes: 512 x 7 B per layer for a unigram key, or 4,096 x 7 B for a hashed bigram key.

Load imbalance of hashed routing [derived]. Let keys have probabilities p_i and be hashed uniformly to E experts. Expert load X_e = sum_i p_i [h(i) = e] has mean 1/E and variance sum_i p_i^2 (1/E)(1 - 1/E), so

    CV^2 = (E - 1) / N2,   N2 = 1 / sum_i p_i^2.

The effective number of experts (the exponential of the load entropy) is about E exp(-CV^2 / 2) for small CV. One minus that ratio is the share of expert ROM that is underused.

Table 10. Hashed routing load [sample; simulation matches the formula].

| Key | E | CV | Effective experts / E | Largest load / mean | Best static balance, largest load / mean |
|---|---|---|---|---|---|
| current token (N2 = 61) | 16 | 0.49 | 0.89 | 2.1 | 1.00 |
| current token | 64 | 1.01 | 0.63 | 4.6 | 2.96 |
| current token | 128 | 1.44 | 0.44 | 7.2 | 5.93 |
| token bigram (N2 = 934) | 16 | 0.12 | 0.99 | 1.2 | 1.00 |
| token bigram | 64 | 0.26 | 0.97 | 1.8 | 1.00 |
| token bigram | 128 | 0.37 | 0.94 | 2.4 | 1.15 |

A key with probability above 1/E cannot be balanced by any assignment: the commonest token alone is 4.6% of the stream, which is three times a 1/64 share. So routing on the current token wastes a third to a half of the expert ROM beyond about 32 experts, while routing on a token bigram stays within 6% up to 128 experts. A learned router with a balance term (as in arXiv 1701.06538 and Switch Transformers, arXiv 2101.03961) should reach CV of 0.1 to 0.3 [assumption], a waste of 0.5% to 4.5%.

Recommendation: a learned router for quality, since its cost is 5% of a layer, with the bigram-keyed table as the fallback if #87 measures the kernel near the top of its range. The router is where 0.25 s per token can be bought back.

### 5.3 Six budgets

All use L = 6, f = 64, k = 7 routed plus 1 shared, a T4 core, int8 embeddings (V d bytes), and 256 KiB of program, fonts, tokenizer, lookup tables and audio. "Free" is unallocated ROM. Seconds per token are active x k_c / F with k_c the all-in cost in clocks per active ternary weight, plus the SlowROM surcharge for expert bytes past 4 MiB (30% of expert bytes in A6, 16% in B6, none in C6, where the cold data fills the slow region). Live time is 1.25 times these.

Table 11. Budgets: bytes and weights [derived].

| Budget | ROM | d | Experts | Expert format | Stored weights | Active weights | Active share | n-gram KiB | Facts KiB | Snapshots KiB | Free B |
|---|---|---|---|---|---|---|---|---|---|---|---|
| A6 weights first | 6 MiB | 192 | 174 + 1 | 5 per byte | 26,767,104 | 2,141,952 | 8.0% | 256 | 192 | 40 | 24,768 |
| B6 balanced | 6 MiB | 192 | 116 + 1 | T4 | 18,147,840 | 2,075,136 | 11.4% | 768 | 512 | 64 | 12,800 |
| C6 memory first | 6 MiB | 160 | 99 + 1 | T4 | 12,925,760 | 1,620,800 | 12.5% | 1,792 | 768 | 64 | 24,816 |
| A4 weights first | 4 MiB | 192 | 105 + 1 | 5 per byte | 16,513,152 | 2,062,464 | 12.5% | 256 | 160 | 30 | 25,388 |
| B4 balanced | 4 MiB | 192 | 74 + 1 | T4 | 11,906,304 | 2,026,752 | 17.0% | 512 | 256 | 32 | 33,088 |
| C4 memory first | 4 MiB | 160 | 62 + 1 | T4 | 8,343,680 | 1,585,280 | 19.0% | 1,152 | 512 | 32 | 23,456 |

Table 12. Seconds per token at 40 / 60 / 80 clocks per active ternary weight [estimate, no parity tier]. Live time is 1.25 times each figure.

| Budget | Expert kernel | 40 | 60 | 80 | SlowROM surcharge included |
|---|---|---|---|---|---|
| A6 | T5N, +5.3 clocks per active expert weight | 4.29 | 6.28 | 8.28 | 0.007 s |
| A6 | T5D, +18.4 | 5.02 | 7.01 | 9.01 | 0.020 s |
| B6 | T4 | 3.87 | 5.80 | 7.73 | 0.005 s |
| C6 | T4 | 3.02 | 4.53 | 6.04 | none |
| A4 | T5N, +5.3 | 4.13 | 6.05 | 7.97 | none |
| A4 | T5D, +18.4 | 4.85 | 6.77 | 8.69 | none |
| B4 | T4 | 3.77 | 5.66 | 7.55 | none |
| C4 | T4 | 2.95 | 4.43 | 5.90 | none |

Readings:

- The 27M and 17M targets are A6 and A4. They exist only with a 5-per-byte expert format, and they leave 0.5 MiB or less for memory and facts.
- B6 is the budget that needs no unproven format: 18.1M stored, 2.08M active, 0.75 MiB of n-gram memory and 0.5 MiB of facts.
- The 6 MiB board buys 52% to 62% more stored weights than the 4 MiB board at the same active count and the same speed. The SlowROM penalty is at most 0.02 s per token.
- With T4 or T5N experts all six sit between 3.0 and 8.3 s per token, 3.7 to 10.4 s live, when the all-in cost is 40 to 80. That is the 4 to 10 s band #90 names for the Elite tier. Above about 83 clocks per weight the 2M-active budgets leave it.

### 5.4 Why stored but inactive weights are worth their bytes

Knowledge Capacity Scaling Laws (Allen-Zhu and Li, arXiv 2404.05405) measures stored knowledge in bits per parameter on synthetic biography data. The results relevant here, as stated in the paper:

- About 2 bits of knowledge per parameter across GPT-2 style models, including when quantized to int8. Post-training quantization to int4 drops this to about 0.7 bits per parameter, and the authors suggest quantization-aware training.
- A mixture of experts with 32 experts keeps the capacity ratio, counted against all parameters, within 1.3 times of dense (1.5 times at 100 exposures) while using 8.8% of the parameters per token.
- Gated MLPs lose capacity at 100 exposures.
- Junk data is costly: at one useful token in eight, capacity fell by about 20 times, and a domain prefix token repaired much of it.

How Much Do Language Models Memorize? (Morris et al., arXiv 2505.24832) reports about 3.6 bits per parameter for GPT-style models under a different definition.

Consequences for this cartridge [derived from those figures, not measured here]:

- Capacity follows stored weights, not active weights, at a discount of 1.3 to 1.5. A 10 to 1 stored-to-active ratio is therefore about a 7 times knowledge gain at equal clocks (6.7 to 7.7). This is the whole case for the routed design.
- A ternary weight cannot hold more than 1.585 bits. The ceilings are 0.40 MB of knowledge for 2.0M weights, 2.7 MB for 13.6M, 4.4 MB for 22.0M and 5.5 MB for 27.5M. Realistic values are lower. If ternary QAT lands near the int4 figure, expect 0.5 to 0.8 bits per weight, so 1.4 to 2.2 MB for 22M weights, less the mixture discount.
- By the same measure, a ROM byte of T4 weights (4 weights) holds at most 6.3 bits and plausibly 2 to 3 bits of recallable knowledge. A ROM byte of order-1 coded card text (section 7) is 8 bits of exactly recallable content and expands to about 2.8 bytes of text. Cards are denser for facts that can be looked up by key. Weights are for what must generalize. That is the argument for budgets B and C keeping real space for data.
- The exposure counts matter for the training plan: 100 to 1,000 exposures per fact, clean data, and a domain tag.

## 6. Hashed n-gram memory

### 6.1 Rows against ROM

The two most recent tokens give 512^2 = 262,144 bigram contexts, which can be indexed directly. The three most recent give 512^3 = 134,217,728 trigram contexts, which must be hashed. A table of M rows of r bytes costs M r bytes.

| Direct bigram table, row bytes | 1 | 2 | 4 | 8 | 16 |
|---|---|---|---|---|---|
| ROM | 256 KiB | 512 KiB | 1 MiB | 2 MiB | 4 MiB |

Direct indexing spends 256 KiB per row byte on rows that are mostly dead. In the sample only 12,335 of the 262,144 bigram contexts occur at all, and the top 4,096 carry 94.5% of the mass [sample]. Hashing bigram contexts into 2^14 to 2^16 rows keeps nearly all the mass at a sixteenth to a quarter of the bytes. Direct indexing is right only for one-byte rows, for example a top-1 next-token table.

Row layouts used in the budgets: 8-byte rows (eight int8 memory channels, or four token and bias pairs). A at 256 KiB: 16,384 bigram and 16,384 trigram rows. B6 at 768 KiB: 32,768 bigram and 65,536 trigram rows. C6 at 1,792 KiB: 65,536 bigram and 131,072 trigram rows plus a 256 KiB exact tier (6.3).

### 6.2 Collisions under Zipf

Two measures. Purity P(M) is the expected share of a looked-up row's training mass that belongs to the querying context, weighted by query mass. A mean-field lower bound is P(M) >= sum_i p_i^2 / (p_i + (1 - p_i) / M). Dominated mass D(M) is the mass of contexts that are the heaviest in their own bucket. A context with r heavier contexts above it is the heaviest in its bucket with probability (1 - 1/M)^r, about exp(-r / M), so

    D(M) = sum_i p_i exp(-r_i / M).

For a Zipf law p_r = 1 / (r H_K) over K contexts this sums to D(M) = -ln(1 - exp(-1/M)) / H_K, which for 1 << M << K is [derived]

    D(M) = ln M / H_K,   H_K = ln K + 0.577.

Every doubling of the row count adds ln 2 / H_K of the mass: 4.6% at K = 2M contexts, 4.2% at K = 8M. Returns are logarithmic in rows. Engram (Conditional Memory via Scalable Lookup, arXiv 2601.07372) reports the same shape empirically: loss is log-linear in the number of embedding slots.

Table 13. Collision measures against rows [sample for the first two columns; simulation and formula for the Zipf model with K = 2,000,000, exponent 1].

| Rows M | Bigram purity, sample | Trigram purity, sample | Zipf purity | Zipf dominated mass, simulated | ln M / H_K |
|---|---|---|---|---|---|
| 4,096 | 0.734 | 0.314 | 0.443 | 0.553 | 0.551 |
| 16,384 | 0.916 | 0.576 | 0.544 | 0.642 | 0.643 |
| 65,536 | 0.975 | 0.821 | 0.652 | 0.734 | 0.735 |
| 262,144 | 0.993 | 0.946 | 0.767 | 0.827 | 0.827 |
| 1,048,576 | n/a | n/a | 0.884 | 0.915 | 0.919 |

The sample has only 81,775 distinct trigram contexts and is optimistic. A training corpus of 10^8 tokens will sit between the sample columns and the Zipf columns. Planning values: bigram purity above 0.9 from 16,384 rows; trigram purity 0.65 to 0.8 at 65,536 rows and 0.75 to 0.9 at 262,144.

### 6.3 Multi-hash, signed hashing and exact retrieval

Multi-hash. Split the same bytes into K heads of M / K rows. A context of rank r is clean in one head with probability exp(-K r / M) and in at least one head with probability 1 - (1 - exp(-K r / M))^K [derived]. At r / M = 0.05, one table fails 4.9% of the time and two heads fail 0.9%. At r / M = 0.5 the two are equal (0.61 against 0.60), and beyond that multi-hash is worse. So at equal bytes two heads help contexts ranked below about M / 2 and hurt the tail, and only if the model can tell which head is clean. Engram uses several hash heads per order with context-aware gating, following Hash Embeddings (arXiv 1709.03933). A stored 8-bit fingerprint per row does the same job explicitly for one byte per row.

Signed hashing. Feature Hashing for Large Scale Multitask Learning (arXiv 0902.2206) multiplies each contribution by a second hash in {-1, +1}. Colliding contexts then interfere with zero mean, since E[s(i) s(j)] = 0 for i != j, instead of with a bias. On the console it is one conditional negate of the row.

Hash function. Simple tabulation (The Power of Simple Tabulation Hashing, arXiv 1011.5200): h = T0[x_t] xor T1[x_{t-1}] xor T2[x_{t-2}] with three 512-entry tables of 16-bit words, 3 KiB of ROM per function. It is 3-independent, needs no multiply, and costs three indexed loads and two exclusive-ors, about 175 clocks [cycle table]. The tables are part of the model package.

Exact static retrieval. The ROM is static, so the host can compile a retrieval structure in the style of Xor Filters (arXiv 1912.08258) and Binary Fuse Filters (arXiv 2201.01174): value(i) = R[h1(i)] xor R[h2(i)] xor R[h3(i)], exactly right for every stored key, with 1.23 n rows (xor) or about 1.13 n rows (binary fuse) for n keys. A non-key returns noise, caught by an f-bit fingerprint with false-positive rate 2^-f. With 24-bit rows (9-bit top token, 7-bit confidence, 8-bit fingerprint):

| Stored trigram contexts | 50,000 | 100,000 | 200,000 | 400,000 |
|---|---|---|---|---|
| xor, KiB | 180 | 360 | 721 | 1,441 |
| binary fuse, KiB | 166 | 331 | 662 | 1,324 |

This is a collision-free top-1 continuation tier for the commonest contexts, at about 1,000 clocks per lookup [cycle estimate].

### 6.4 Lookup cost and allocation

Per order and head: hash 175, mask and address 120, fetch an 8-byte row and add it 800, fingerprint 60, about 1,150 clocks. Two orders and two heads plus the exact tier: 6K to 8K clocks per token [cycle estimate], inside the repository's 5K to 10K planning range. With a learned ternary projection from 32 memory channels to d = 192 it is 45K for the table and 115K for 192 rows, 0.16M clocks. Either way it is under 0.4% of a token. The n-gram memory is free in time. Its only cost is ROM.

docs/models/arch-experiments.md ranks ternary recurrent plus ROM n-gram memory as the best family on the host benchmark and records the n-gram-only model at 1.389 bits per byte and 0.12 s per token [as recorded there]. Engram reports a U-shaped trade with the optimum at about 20% to 25% of the sparse parameter budget given to memory. In bytes, memory is 15% of experts plus memory in B6 and 37% in C6. If the Engram optimum transfers, the 6 MiB split is about 1.0 to 1.2 MiB of memory against 3.65 to 3.9 MiB of experts, between B6 and C6. Whether an optimum measured at billions of parameters holds at 20M is open.

## 7. Facts in ROM

### 7.1 Membership filters

A Bloom filter (Bloom 1970) needs log2(1/eps) / ln 2 = 1.443 log2(1/eps) bits per key for false-positive rate eps, with log2(1/eps) probes.

Table 14. Filter sizing [derived; xor and fuse figures from the cited papers].

| Filter | False positives | Bits per fact | Probes | Facts in 256 KiB | 512 KiB | 1 MiB |
|---|---|---|---|---|---|---|
| Bloom | 10% | 4.79 | 3 to 4 | 437,586 | 875,172 | 1,750,344 |
| Bloom | 1% | 9.59 | 7 | 218,793 | 437,586 | 875,172 |
| Bloom | 0.1% | 14.38 | 10 | 145,862 | 291,724 | 583,448 |
| Bloom | 0.01% | 19.17 | 13 to 14 | 109,396 | 218,793 | 437,586 |
| xor, 8-bit | 0.39% | 9.84 | 3 | 213,125 | 426,250 | 852,500 |
| binary fuse, 8-bit | 0.39% | 9.04 | 3 | 231,985 | 463,971 | 927,943 |
| xor, 16-bit | 0.0015% | 19.68 | 3 | 106,562 | 213,125 | 426,250 |

In ROM the fuse filter wins: 9.04 bits against Bloom's 11.5 bits at the same 0.39% rate, and 3 probes against 8. Bloom's one advantage is insertion, which matters only in SRAM: 8 KiB of SRAM holds 6,837 facts at 1% and 2 KiB holds 1,709. A probe is a hash and a bit or byte test, about 300 clocks, so a lookup is 1,000 to 2,100 clocks [cycle estimate].

Uses: a guard before retrieval (is there a card for this key); a claim check (hash each entity, attribute, value triple the cards assert; a generated triple is tested in under a millisecond, and 16-bit fingerprints keep false acceptance at 0.0015%); open-vocabulary spelling. A filter never supplies the right answer. Only the cards do.

### 7.2 Lexical retrieval

BM25 (Robertson and Zaragoza 2009) scores a card D for query q as

    score(q, D) = sum_{t in q} idf(t) tf(t, D) (k1 + 1) / (tf(t, D) + k1 (1 - b + b |D| / avgdl)).

Every factor except the set of query terms is static. So the host precomputes each term weight as a one-byte impact, I(t, D) = round(255 w(t, D) / w_max), and the console only adds bytes.

- Bounds. A query of at most 16 terms scores at most 16 x 255 = 4,080, which is 12 bits, so 16-bit accumulators have 4 bits to spare [derived]. A q-term score has error at most `q * w_max / 510`. Two cards' errors can point in opposite directions, so quantization can change their rank or tie when their exact scores differ by at most `q * w_max / 255`.
- Layout. A hashed keyword directory (4 bytes per bucket: pointer and an 8-bit fingerprint) and postings of 2 bytes (12-bit card number, 4-bit impact, up to 4,096 cards) or 3 bytes (16-bit card number, 8-bit impact). With 12 indexed terms per card the index is 24 to 36 bytes per card.
- Cost. About 180 clocks per posting. Lists are stored in decreasing impact and cut at 64, so a 4-term query touches at most 256 postings, 46K clocks. The top-1 scan over N cards at 40 clocks each dominates: 0.32M clocks at N = 8,000. The whole query is under 0.5M clocks, 0.02 s [cycle estimate].

Retrieval, like the n-gram memory, is free in time and costs only ROM.

### 7.3 Answer cards per MiB

Take a card of two sentences, 200 bytes of text, 123 tokens at 1.63 bytes per token [sample].

Table 15. Card storage [sample-based estimate].

| Storage | Bytes per card | Cards per MiB | Cards per MiB with a 24 B index share |
|---|---|---|---|
| ASCII text | 200.0 | 5,242 | 4,681 |
| 16-bit token numbers | 245.5 | 4,270 | 3,890 |
| 9-bit packed token numbers | 138.1 | 7,591 | 6,467 |
| order-0 static code, 6.53 bits per token | 100.2 | 10,469 | 8,445 |
| order-1 static code, 4.74 bits per token | 72.7 | 14,429 | 10,847 |
| order-2 static code, 3.58 bits per token | 54.9 | 19,101 | 13,290 |
| coded against the n-gram memory, 1.39 bits per byte | 34.7 | 30,196 | 17,855 |

Check the card count against the actual postings. At 40,000 cards and 12 three-byte postings per card, postings alone consume 1,440,000 bytes. A 1.5 MiB allowance then leaves about 3.3 bytes per card for text and directory entries. Start by measuring 10,000 to 20,000 deduplicated cards and report the full packed image, touched score storage and query latency before raising the target (#146).

- Plain 16-bit token numbers are worse than ASCII. A 512-piece vocabulary averages 1.63 bytes per token on general English and each number takes 2 bytes.
- Nine-bit packing saves 31% over ASCII with a trivial decoder. A static order-0 code saves 50%, and order-1 saves 64% with a pruned table of about 16 KiB (top successors per previous token plus an escape).
- The entropies are held-out estimates on a small sample. Integer code lengths add 0.03 to 0.1 bits per token. Decoding a static code is under 1,000 clocks per token.
- The last row uses the idea of LLMZip (arXiv 2306.04050), coding text by its rank under a language model, with the cheap n-gram-only predictor as the model. The 1.389 bits per byte is that model's recorded rate on its own benchmark. Fact text will code worse. A card would take about 15 s to decode at 0.12 s per token [estimate].

The economics decide the product shape. Showing a retrieved card costs its decode, milliseconds to seconds. Reading the same 123-token card through the model as context costs 123 prefill steps: 7.5 minutes at 40 clocks per weight in B6 [estimate]. Retrieval-augmented generation in the usual sense is not affordable here. The cartridge should retrieve and show: the model writes a short frame, the card supplies the facts verbatim, and the card's tokens can be favoured during generation by a logit bonus that costs nothing per token.

## 8. Time

### 8.1 One token from the bottom up

Table 16 costs one layer of B6 (d = 192, E = 116, f = 64, 8 active experts) from the cycle table: 64 clocks per group, 88 per row, 1,400 per input for table builds, 350 per element for a norm, 300 for an activation and requantization, 1,000 per recurrent channel.

Table 16. One layer of B6 [cycle table, estimate, no parity tier].

| Step | Clocks | Share |
|---|---|---|
| two norms | 134,400 | 1.7% |
| token shift | 28,800 | 0.4% |
| table build, mixer input | 268,800 | 3.5% |
| gate and candidate, 384 rows | 1,213,440 | 15.8% |
| recurrent update | 192,000 | 2.5% |
| table build, mixer output input | 268,800 | 3.5% |
| mixer output, 192 rows | 606,720 | 7.9% |
| two residual adds | 57,600 | 0.7% |
| table build, expert input | 268,800 | 3.5% |
| router, 116 rows, and top-k | 375,840 | 4.9% |
| expert up-projections, 512 rows | 1,620,320 | 21.1% |
| hidden activation and requantization | 153,600 | 2.0% |
| eight hidden tables | 716,800 | 9.3% |
| expert down-projections, 8 x 192 rows of 16 groups | 1,708,032 | 22.2% |
| sum of expert outputs | 70,656 | 0.9% |
| layer total | 7,684,608 | 100% |

Kernels are 71.9% of the layer, table builds 19.8%, elementwise work 8.3%. The head adds 2,004,400 clocks and embedding plus memory about 60,000. One token is 6 x 7,684,608 + 2,064,400 = 48,172,048 clocks: 2.24 s, or 23.2 clocks per active weight all-in. With the repository's planning constants instead (build 2,470, row 130, elementwise doubled) it is 2.75 s and 28.5 clocks per active weight.

Table 17. B6 under an optimism factor on the cycle table [estimate, no parity tier].

| Factor | Clocks per active weight | Seconds per token | Live seconds per token |
|---|---|---|---|
| 1.0 | 23.2 | 2.24 | 2.80 |
| 1.5 | 34.8 | 3.36 | 4.21 |
| 1.72 | 40 | 3.87 | 4.84 |
| 2.0 | 46.4 | 4.49 | 5.61 |
| 2.4 | 55.7 | 5.38 | 6.73 |
| 3.0 | 69.6 | 6.73 | 8.41 |
| 3.45 | 80 | 7.73 | 9.67 |

The go line of #87, 40 clocks per weight, needs the built code to land within 1.72 times of this cycle table. The project's historic factor of 2.3 to 2.5 predicts 53 to 58, inside the "smaller budgets" band. For scale: the stock model runs about 36K int8 weights per second [receipt]. At 40 to 80 clocks per weight this design runs 537K to 268K ternary weights per second [estimate].

### 8.2 Per-token table

Table 18. Seconds per token = active x cost / F [estimate, no parity tier].

| Active weights | 25 | 40 | 60 | 80 | 100 clocks per weight |
|---|---|---|---|---|---|
| 1.5M | 1.75 | 2.79 | 4.19 | 5.59 | 6.98 |
| 2.0M | 2.33 | 3.72 | 5.59 | 7.45 | 9.31 |
| 2.5M | 2.91 | 4.66 | 6.98 | 9.31 | 11.64 |

At 1.63 bytes per token [sample], 2.0M active weights give 0.44 characters per second at 40 and 0.22 at 80. A 100-token reply is 163 characters and takes 6.2 minutes at 40 and 12.4 at 80, times 1.25 live. On story-like text the same vocabulary gives about 2.9 bytes per token and reads 1.8 times faster. General English is the hard case for a 512-piece vocabulary, and section 13 lists the vocabulary size as an open question.

### 8.3 Slow mail

In dense mode every expert runs. One more expert per layer costs 64 x 3,160 + 192 x 1,112 + 89,600 + 19,200 = 524,544 clocks for 24,576 weights, 21.3 clocks per weight [cycle table], essentially the all-in average. So dense time is stored x cost / F, and

    hours per 100 tokens = stored x cost / (36 F).

Table 19. Hours per 100-token letter with every expert active [estimate, no parity tier]. Times are with the display idle. Multiply by 1.25 if it keeps animating.

| Budget | Stored | 40 | 60 | 80 clocks per weight |
|---|---|---|---|---|
| A6, T5N experts | 26.8M | 1.56 | 2.25 | 2.95 |
| A6, T5D experts | 26.8M | 2.00 | 2.69 | 3.38 |
| B6 | 18.1M | 0.94 | 1.41 | 1.88 |
| C6 | 12.9M | 0.67 | 1.00 | 1.34 |
| A4, T5N experts | 16.5M | 0.96 | 1.39 | 1.82 |
| A4, T5D experts | 16.5M | 1.23 | 1.65 | 2.08 |
| B4 | 11.9M | 0.62 | 0.92 | 1.23 |
| C4 | 8.3M | 0.43 | 0.65 | 0.86 |

As a rule of thumb, 27M stored weights cost 1.4 hours per 100 tokens at 40 and 2.8 hours at 80. For 17M it is 0.9 and 1.8 hours.

Two cautions. First, a router trained with 7 active experts has never seen all experts summed. Dense evaluation is out of distribution and can be worse, and the possible gain is bounded by the gate mass outside the top 7. Slow mail is real only if training samples the active count (7, 16, 32, all). Second, a wider top-k is a cheaper form of the same idea: 32 routed plus 1 shared in B6 is 5.76M active weights, 10.7 s per token and 0.30 hours per 100 tokens at 40, 0.60 at 80 [estimate]. That is the version to train for first. Saving state to SRAM after each token (4.3) makes either form safe to leave running.

### 8.4 Precomputation while the player types

A recurrent core can consume each prompt token as soon as it is final. A prefill step skips the head and the sampler: (active - 98,304) x cost x 1.25 / F = 4.60, 6.90 and 9.20 live seconds per token at 40, 60 and 80 for B6 [estimate].

Typing speed is an assumption. The related-work review in Castellucci and MacKenzie (UniGest, CHI 2008) quotes about 7 words per minute for novice dual-stick gamepad entry (7.1 and 6.8 in two earlier studies) and 4.3 rising to 14.9 words per minute with practice for the TwoStick method. The planning value here is 0.5 characters per second (6 words per minute), bracketed by 0.33 and 1.0.

Table 20. Wait after pressing send for a 40-character prompt, 24.5 tokens [estimate, no parity tier]. Without precomputation the wait is 113, 169 and 226 s.

| Typing speed | 40 | 60 | 80 clocks per weight |
|---|---|---|---|
| 0.33 characters per second (121 s of typing) | 0 s | 48 s | 105 s |
| 0.5 characters per second (80 s) | 33 s | 89 s | 146 s |
| 1.0 characters per second (40 s) | 73 s | 129 s | 186 s |

The model keeps pace with the player when the typing rate is at most 1.63 / T characters per second for a prefill time T: 0.35 at 40 clocks per weight, 0.24 at 60, 0.18 at 80.

Details that matter: a token is final only when no merge can extend it, so prefill runs one or two characters behind the cursor. Deleting past a final token restores a checkpoint, so keep a ring of states at word boundaries (8 states are 36.9 KiB of WRAM at d = 192). The final state depends only on the token sequence, never on how much was precomputed, so replay stays exact. Prompts picked from a menu use ROM snapshots and wait zero. While the player reads there is nothing to precompute, because reading is faster than generation.

### 8.5 A logic-gate network in a quarter field

One 16-bit operation evaluates 16 two-input gates, one per bit lane: `lda a` / `and b` / `sta c` in direct page is 3 x 28 = 84 clocks, 5.25 clocks per gate. A quarter of a 60 Hz field is 89,342 clocks, 86,722 after refresh.

Table 21. Gates per quarter field [cycle table, estimate, no parity tier].

| Operation form | Clocks per word operation | Word operations | Gates |
|---|---|---|---|
| three direct-page operands | 84 | 1,032 | 16,512 |
| two direct-page, one absolute | 90 | 963 | 15,408 |
| three direct-page with an inversion (`eor #$FFFF`), or three absolute | 102 | 850 | 13,600 |
| two direct-page, one absolute, with an inversion | 108 | 802 | 12,832 |
| free choice of function per lane, four mask words | about 288 | 301 | 4,816 |

The last row evaluates any two-input function per lane from its algebraic normal form, c = m4 xor (a and m2) xor (b and (m3 xor (a and m1))), with the masks as ROM operands.

Limits. "Sixteen gates per operation" holds only when the 16 gates of a word share one function and are wired lane to lane. Deep Differentiable Logic Gate Networks (arXiv 2210.08277) use fixed random connections between arbitrary neurons, which is not that structure. Two honest uses of the word operation: bit-slice one circuit of about 1,000 gates across 16 instances at once (16 candidates, 16 positions), or train with lane-local wiring and fixed rotations between layers (a rotate is about 50 clocks per word). Direct page reaches 128 words per value of D, so larger networks pay absolute operands or a D reload of about 70 clocks per window.

At a 25% duty this is about 1.0M gate evaluations per second, against 0.27M to 0.54M ternary weights per second at full duty. A gate is 3 to 15 times cheaper than a weight in clocks and does less. There is no quality comparison at this scale. The fitting use is a per-field reactive classifier (input gestures, animation choice, a display driven by live state bits), not the language model.

## 9. On-console learning

### 9.1 What can be updated and what it costs

Logits are taken as signed Q9, 512 units per nat, as in the stock sampler (docs/math.md: half a nat is 256).

- Bias table. One 16-bit word per token, 1,024 B of SRAM, added to the logits (about 58K clocks, 2.7 ms). A gradient step on cross-entropy after seeing token y is b_j += eta ([j = y] - p_j). It needs the softmax: 512 exponent lookups and 512 normalizing multiplies, about 184K clocks, then 512 updates. About 0.24M clocks, 11 ms per step [cycle estimate].
- Decaying counts. Increment a counter for the seen token and halve all counters now and then. This is the continuous cache of arXiv 1612.04426 reduced to unigrams. About 100 clocks per observation.
- Rank-1 output adapter. logits += u (v . h) with u in int8^512 and v in int8^d: 704 B at d = 192, or 1,408 B with 16-bit shadow accumulators. Inference is d multiplies for the scalar and 512 to scale u, about 0.21M clocks, 9.8 ms per token. An update is the softmax plus 512 + 512 + d multiplies, about 0.26M clocks, 12 ms [cycle estimate at 300 clocks per multiply-accumulate]. Start with u = 0 so the adapter begins as a no-op.
- Router bias. One byte per expert per layer, 696 B for 6 x 116, nudged up or down by feedback.

Every one of these is under 1% of token time. Compute is not the constraint.

### 9.2 Stability and step size in fixed point

Bias table. The loss is convex in b, and its Hessian diag(p) - p p^T has largest eigenvalue at most 1/2, so full-gradient descent is stable for eta < 4 and single-sample steps want eta well below 1. With eta = 2^-s the update in Q9 units is round(512 ([j = y] - p_j) / 2^s).

- Dead zone: the update rounds to zero when p_j < 2^(s-10). At s = 4, tokens under 1.6% probability get no downward step. That blocks slow drift of rare tokens, and it also limits what can be unlearned.
- The seen token moves up by at most 32 units, a sixteenth of a nat, so about sixteen sightings shift a logit by a nat before the opposing term grows.
- Stationary noise: for single-sample steps the bias fluctuates with variance about eta / 2 nat^2 (gradient variance and curvature are both p (1 - p)), so 0.18 nat at eta = 1/16 [derived, standard approximation].
- Clip |b_j| <= 2,048 units, 4 nats, so no SRAM state can overrule the model outright.

Rank-1 adapter. The problem is bilinear, not convex. Use a normalized step: divide by ||h||^2 rounded up to a power of two, so the divide is a shift. The classical normalized-LMS range is 0 < mu < 2, and mu = 1/8 or less is prudent. With int8 parameters an update below half an LSB vanishes, which is most updates, so the parameters need 16-bit shadow words and the adapter reads their high bytes.

### 9.3 How many bytes buy a measurable change

Data is the constraint. A player typing at 0.5 characters per second produces about 1,100 tokens per hour [sample rate]. The model's own output must not be learned from, or it reinforces itself.

- Estimating a token's frequency to 30% relative error takes about 11 / p observations. Tokens above 1% need about 1,100 tokens, one hour. After an hour only the twenty or so commonest tokens have moved.
- A rank-1 adapter has 704 parameters. At 10 to 100 observations per parameter it needs 7K to 70K tokens, 6 to 64 hours of typing. Dynamic evaluation (arXiv 1709.07432) shows that gradient adaptation pays on long test streams. Pad typing does not produce one.
- Literal memory changes behaviour after one exposure. A notebook of facts in SRAM (name, favourites, 16 to 32 B each) retrieved by key and shown through the card mechanism of 7.3 gives exact recall on those queries.

Table 22. Personalization per byte [estimate].

| Mechanism | SRAM bytes | Data before a measurable effect | Compute per step |
|---|---|---|---|
| notebook of literal facts | 16 to 32 per fact | one exposure | a retrieval, under 0.5M clocks |
| recency cache of the last 256 player tokens with a logit bonus | 512 | one exposure | about 20K clocks |
| decaying counts or bias table | 1,024 | about 1,000 tokens, one hour | 0.1K to 0.24M clocks |
| sampler dials and router bias from a good or bad button | 16 to 712 | tens of presses, one bit each | negligible |
| rank-1 output adapter | 704 to 1,408 | 7K to 70K tokens | 0.26M clocks |

The first two rows are the ones to build. About 4 KiB of a 32 KiB SRAM covers all of the first four and leaves room for five or six state slots.

## 10. Sampling and determinism

### 10.1 Integer sampling without a divide per logit

- Top-k. One scan with a running threshold: 512 compares at about 40 clocks and about k (1 + ln(512 / k)) insertions at about 300 (41 insertions for k = 8, 142 for k = 40). That is 33K clocks at k = 8 and 63K at k = 40 [cycle estimate]. Ties go to the lowest index.
- Temperature. Weights are w_j = EXP[(l_max - l_j) / T] from a table of exp(-gap). Powers of two in T are shifts of the index. The stock sampler already does this, with indexes (g + 2) >> 2, (g + 4) >> 3 and (g + 8) >> 4 for T = 0.5, 1 and 2 [receipt, docs/math.md]. Other temperatures use one table each (768 two-byte entries, 1.5 KiB) or one multiply per surviving candidate, k multiplies and not 512.
- Draw. With W the sum of the k weights, take u = floor(R W / 2^16) for a 16-bit random R and walk the cumulative sum. That is a multiply and a shift, with no modulo and no divide. Each outcome's probability is off by at most 2^-16.
- Gumbel-max (the trick is reviewed in A* Sampling, arXiv 1411.0030). Choose argmax_j (l_j + T G_j) with G_j = -ln(-ln U_j). Temperature scales the noise table instead of the logits, so one 256-entry table of T G in Q9 per temperature replaces the exponent table, the cumulative sum and the multiply. Over k = 8 candidates it is about 2,400 clocks. An 8-bit U truncates the noise to [-1.83, 6.24] nats and misses the upper tail once in 512 draws, a total-variation error of at most about k / 512, 1.6% at k = 8.
- Repetition control. CTRL (arXiv 1909.05858) divides the logit of an already generated token by a penalty. On signed integer logits a divide is costly and its effect flips with the sign. The additive form, subtract a constant for tokens in the recent window, is one subtract per window entry (about 4K clocks for 64 entries) and multiplies the token's probability by exp(-c / 512) whatever the sign. The repository's signed penalty and its match-length schedule (420, 840, 1,680, 3,360, 6,720 units [receipt, docs/math.md]) are already of this kind and carry over unchanged.

### 10.2 Random numbers

- The stock 16-bit maximal LFSR has period 65,535. For one draw per token that is ample. Step it 16 times per 16-bit draw. Since gcd(16, 65,535) = 1 the draws keep the full period. Consecutive single-step states are shifts of one another and are not independent draws.
- Its limits: 65,535 seeds, so at most 65,535 distinct replies to one prompt at one setting, and consecutive pairs cover only 65,535 of the 2^32 possible values.
- Full-vocabulary Gumbel sampling uses 512 draws per token and would exhaust the period in 127 tokens. For that mode, or for long sessions, combine a 16-bit and a 15-bit LFSR by exclusive-or (periods 65,535 = 3 x 5 x 17 x 257 and 32,767 = 7 x 31 x 151 are coprime, joint period 2.1 x 10^9), or use a 32-bit shift-register generator with four bytes of state.
- The seed may come from input timing for variety, but it is stored. It belongs to the saved state and to any replay record.

### 10.3 What must be fixed for bit-exact replay

1. The package hash covers the weights, every lookup table (exponent, noise, sigmoid, hash tables, filters, snapshots) and the declared bounds.
2. Arithmetic: the rounding rule of 3.2 everywhere, and the exactness guards of 3.5. The guards are what make results independent of group order, unrolling and chunking. Saturation happens only at declared points, after exact sums.
3. Tie-breaks: lowest index in routing, in top-k and in argmax.
4. Random state: generator, seed, and a draw count per token that depends only on the sampler setting. Cosmetic effects use a separate generator.
5. Sampler setting: temperature table, k, penalty constants, window length.
6. Initial state: every WRAM and SRAM byte the math reads is written first, since power-on RAM is undefined on hardware. Snapshots are identified by hash.
7. Personalization: any learned bias, notebook or cache changes outputs. A replay carries the SRAM image or runs with personalization off.
8. Timing independence: prefill progress, interrupts, the interrupt key and display work never change the math. Interrupt code does not touch the multiplier or divider registers, a hardware product or quotient is read only after its completion time, and an aborted token leaves the state at the last completed token.
9. Tokenizer: the merge rule and its tie-breaks, as docs/math.md records for the stock encoder.
10. Speculative work never commits. A checkpoint restore is a byte copy.

A replay record is then: package hash, SRAM image or its hash, seed, sampler setting, and the input token sequence.

## 11. The ten numbers that decide the design

Each row gives the working value, its basis, the measurement in #87 that would replace it, and what moves if it changes. All values are estimates with no parity tier.

| # | Number | Working value | What #87 should measure | What it changes |
|---|---|---|---|---|
| 1 | All-in clocks per active ternary weight | 23.2 by cycle table, 28.5 with planning constants, 53 to 58 with the historic factor | one full layer and one full token on the bus model, divided by active weights | The active budget. At 5 s live per token, active = 85.9M / cost: 2.15M at 40, 1.43M at 60, 1.07M at 80. Above 80, #87 says stop. |
| 2 | Inner loop per group of 4 | 64 clocks with long tables, 58 with mirror tables (16.0 and 14.5 per weight) | the counted loop on both emulators | If long tables cost 80 or more, T3 in the mirror wins and stored weights fall by a quarter. |
| 3 | Table build per input | 1,400 by cycle table, 2,470 planning | the Gray-order build for g = 3 and g = 4, in and out of the mirror | Group size for matrices with 192 rows, and whether builds are 20% or 30% of a token. Compare the placement-specific crossovers in section 2.3. |
| 4 | Per-row overhead | 88 clocks (planning 130; the stock path pays 5,466 [receipt]) | row prologue and epilogue with the push-to-buffer form | The narrowest sensible row. A 64-input expert row pays 1.4 clocks per weight at 88 and 4.7 at 300, which would argue for wider experts. |
| 5 | SlowROM surcharge | 2 clocks per code byte, 0.005 to 0.02 s per token | the same kernel with codes in a bank past 4 MiB | Confirms that the 6 MiB board is free in speed. Only a result several times larger would change placement. |
| 6 | Five-per-byte expert formats | T5N 15.5 to 17.5 inner and +5.3 all-in, T5D +18.4, S5 12.8 inner | the T5N loop with real carry rates and its 243-entry build | Whether 27M and 17M stored are reachable, or the plan is 22M and 13.6M at T4. Needs the training result as well. |
| 7 | Accumulator bound | L1 norm of the input at most 32,767, one chunk up to 258 inputs at full int8 range | the largest L1 norm seen per layer on the gate corpus | Whether any matrix needs chunking (0.26 clocks per weight) or a lower clip, and the bound each layer declares. |
| 8 | Recurrent update per channel | 600 to 1,000 clocks, state 4,608 B | the two-multiply blend with rounding | Its share of a layer (2.5% now). At 3,000 it is 7.5% and a single-multiply form is worth designing. |
| 9 | Elementwise share of a layer | 8.3% (norm 350 and activation 300 clocks per element). The stock model spends 45% outside its useful loops [receipt] | norm, requantization, activation and residual add per element | At 30% the cost per weight rises by a third, and the answer is fewer and wider matrices. |
| 10 | Live factor and prefill step | 1.25 and 4.6 s per prompt token at 40 | inference with display, interrupts and audio running | Whether typing-time prefill hides the prompt cost (it keeps pace below 0.35 characters per second at 40). |

Host-side numbers that matter as much and that #87 does not measure: 1.63 bytes per token on general English with the 512-piece vocabulary; trigram purity of 0.65 to 0.8 at 65,536 rows; 10K to 14K coded cards per MiB; the unmeasured loss cost of the T5N and S5 constraints.

Assumptions that are not measurements: pad typing at 0.5 characters per second; live factor 1.25; 256 KiB for program and tables; L = 6 and f = 64; the elementwise constants of 8.1; a learned router reaching a load CV of 0.1 to 0.3; Zipf exponent 1 for the collision model; the small text sample of 0.5.

## 12. Proposed additions to docs/math.md

Formats.

1. Packed ternary codes. T4: one byte per four weights, value = 2 x Gray rank of the pattern, 81 patterns. Column pages: one byte per output row, 256 rows per page, and the tiling rule of 2.6. T3 likewise with 27 patterns. T5N or S5 only if adopted, with their constraints stated as format rules.
2. Lookup tables. Entry e(c) = B_g + sum t_i x_i as an unsigned 16-bit word, bias B_g = sum |x_i|, Gray order, and the per-table total B.
3. Activations. Signed values in [-A, A] stored as 16-bit words, A declared per layer, -128 never produced.
4. Requantization. Integer numerator m and shift s per matrix, m = 1 where the consumer is a norm, and the single-rounding formula with ties away from zero.
5. Normalization. The integer definition (mean-absolute, or RMS with its tables), its reciprocal precision, and its output scale.
6. Residual stream. Signed 16-bit, per-sublayer clip Y.
7. Recurrent state. Signed 16-bit with 8 fractional bits, 7-bit gate, the two-product update, the special cases Z = 0 and Z = 128.
8. Router. Logit format, top-k tie-break, the always-on shared expert, per-expert requantization before the sum.
9. Memory. Tabulation hash tables, row layout, fingerprint and sign bits, and the exact tier's construction parameters, so the host build is reproducible.
10. Facts. Filter parameters, postings layout, impact quantization.
11. Sampler. Logit scale, exponent and noise tables, penalty schedule, generator and seed handling.
12. Snapshots and saves. State byte order, length 4 d L plus bookkeeping, hash and CRC.

Bounds.

1. Exactness theorem of 3.1 and Table 7, with the per-layer declared bound B_decl and the T5N variants.
2. Chunk rule: ceil(n A / 32,767) chunks, 24-bit fold.
3. Norm bound: B <= T + n / 2 for the mean-absolute norm, or n rho + n / 2 plus table error for RMS.
4. Residual bound: (2L + 2) Y <= 32,767.
5. Recurrent bounds: convexity, accumulated rounding error at most 2^(q-1-F) activation LSB, and the rule F >= q.
6. Retrieval bound: at most 16 query terms of 8-bit impact in a 16-bit accumulator.
7. Sampler bounds: table index ranges, the 24-bit weight sum, draw count per token.
8. Memory budgets: the ROM map for 4 and 6 MiB with fast and slow regions, the WRAM map (tables, output buffers, checkpoints), the SRAM map.
9. Cost table: clocks per group, per row and per input build, each with its status (cycle table or measured) beside it, following the rule that no speed appears without its tier.

## 13. Open mathematical questions

1. Loss per byte per clock across T4, T5N, S5, T3B2 and B7. At fixed ROM and fixed clocks, which alphabet constraint and weight count are best? One conjecture to test: the S5 constraint is nearly free if training pushes the zero fraction toward one half, since 81% of 5-groups then already have two zeros, against 49% at the natural 31%.
2. Knowledge capacity of quantization-aware ternary weights in bits per weight, against the 1.585 ceiling and the 0.7 measured for post-training int4, and the mixture discount at 116 to 174 experts with 7 active. The published result used 32 experts.
3. Whether the capacity laws survive a recurrent mixer. They were measured on attention models.
4. T5N: the distribution of the five-input L1 sum after the norm, the saturation rate at 127, and the loss from 5.7-bit activations.
5. Mean-absolute norm against RMSNorm in a ternary recurrent model.
6. Wide or dense inference: can a router trained with a random active count give gains that are monotone in the count? The gain is bounded by the gate mass outside the trained top k. Is there a sharper bound?
7. The best split of ROM among experts, n-gram rows and cards as a function of ROM size. Rows return ln M / H_K of the context mass. The return on expert count is not known in closed form. Is the 20% to 25% memory optimum scale-free?
8. Routing balance under Zipf contexts. Any key with probability above 1 / E defeats static balance. For a learned router, is there a provable trade between load balance and specialisation?
9. Vocabulary size. Time per character is proportional to active(V) divided by bytes per token (V). The head is 4.7% of active weights at V = 512. At V = 2,048 it is about 17%, while bytes per token on general English should rise well above 1.63. The optimum V for an assistant on this machine is unmeasured.
10. Error sensitivity. A Lipschitz bound for the integer network would say how far a one-LSB difference can travel through six layers. Parity does not need it, but robustness of a snapshot format does.
11. Multi-hash against a single table with fingerprints under Zipf: the optimal number of heads as a function of the rank distribution, in closed form.
12. Lane-local logic-gate networks: the loss in expressiveness against random wiring at equal gate count.

## 14. References

Repository documents read: docs/math.md, docs/research.md, docs/65816-optimization.md, docs/optimization.md, docs/decisions.md (D20 to D24), docs/models/language-models.md, docs/models/model-design-spec.md, docs/models/arch-experiments.md, docs/models/assistant.md, and issues #87, #90, #94, #104, #105.

Timing and platform.

- WDC W65C816S datasheet, opcode matrix and instruction operation tables.
- 6502.org tutorial, "65C816 Opcodes", http://www.6502.org/tutorials/65c816opcodes.html (cycle formulas checked there).
- SNESdev wiki, "Timing" and "Memory map" (6, 8 and 12 clock cycles; ExHiROM mapping and header offset).

Papers. Each arXiv identifier was resolved through the arXiv API and its title matched.

- arXiv 2402.17764, The Era of 1-bit LLMs: All Large Language Models are in 1.58 Bits.
- arXiv 2407.00088, T-MAC: CPU Renaissance via Table Lookup for Low-Bit LLM Deployment on Edge.
- arXiv 2410.16144, 1-bit AI Infra: Part 1.1, Fast and Lossless BitNet b1.58 Inference on CPUs.
- arXiv 2502.11880, Bitnet.cpp: Efficient Edge Inference for Ternary LLMs.
- arXiv 2411.04965, BitNet a4.8: 4-bit Activations for 1-bit LLMs.
- arXiv 2410.01201, Were RNNs All We Needed?
- arXiv 2404.05405, Physics of Language Models: Part 3.3, Knowledge Capacity Scaling Laws.
- arXiv 2505.24832, How much do language models memorize?
- arXiv 1701.06538, Outrageously Large Neural Networks: The Sparsely-Gated Mixture-of-Experts Layer.
- arXiv 2101.03961, Switch Transformers: Scaling to Trillion Parameter Models with Simple and Efficient Sparsity.
- arXiv 2106.04426, Hash Layers For Large Sparse Models.
- arXiv 2601.07372, Conditional Memory via Scalable Lookup: A New Axis of Sparsity for Large Language Models.
- arXiv 1709.03933, Hash Embeddings for Efficient Word Representations.
- arXiv 0902.2206, Feature Hashing for Large Scale Multitask Learning.
- arXiv 1011.5200, The Power of Simple Tabulation Hashing.
- arXiv 1912.08258, Xor Filters: Faster and Smaller Than Bloom and Cuckoo Filters.
- arXiv 2201.01174, Binary Fuse Filters: Fast and Smaller Than Xor Filters.
- arXiv 2306.04050, LLMZip: Lossless Text Compression using Large Language Models.
- arXiv 2210.08277, Deep Differentiable Logic Gate Networks.
- arXiv 1802.09769, L1-Norm Batch Normalization for Efficient Training of Deep Neural Networks.
- arXiv 1612.04426, Improving Neural Language Models with a Continuous Cache.
- arXiv 1709.07432, Dynamic Evaluation of Neural Sequence Models.
- arXiv 1909.05858, CTRL: A Conditional Transformer Language Model for Controllable Generation.
- arXiv 1411.0030, A* Sampling.
- Bloom, B. H. (1970). Space/time trade-offs in hash coding with allowable errors. Communications of the ACM 13(7), 422-426. DOI 10.1145/362686.362692.
- Robertson, S. and Zaragoza, H. (2009). The Probabilistic Relevance Framework: BM25 and Beyond. Foundations and Trends in Information Retrieval 3(4), 333-389. DOI 10.1561/1500000019.
- Castellucci, S. J. and MacKenzie, I. S. (2008). UniGest: Text Entry Using Three Degrees of Motion. CHI 2008 extended abstracts. https://www.yorku.ca/mack/chi2008-castellucci.html. Used only for the gamepad typing speeds it quotes from earlier studies.

Model cards. Hugging Face, Qwen/Qwen4-35B-A3B and Qwen/Qwen3-30B-A3B, read on 2026-12-12.
