# Math on a 65816

Number formats, bounds, multiply cost, memory budgets, speed estimates and model sizing. Every number carries one of the tags defined in [research.md](research.md).

## 1. The model

`stories260K` ([source] [karpathy/tinyllamas](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K), header values restated in `Tokens4NES`'s [math doc](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/math.md)): dim 64, hidden 172, 5 layers, 8 heads, 4 KV heads, vocab 512 (tied classifier), trained context 512, 260,032 parameters of which 259,328 are matrix weights.

Multiply-accumulates per token at position `t` ([derived], same derivation as `Tokens4NES`):

    MACs(t) = 259,328 + 640 * (t + 1)

| Position | MACs per token |
| ---: | ---: |
| 0 | 259,968 |
| 50 | 291,968 |
| 255 | 423,168 |
| 511 | 587,008 |

## 2. ROM budget

`Tokens4NES` measured the converted checkpoint: 266,352 bytes of int8 weights plus 2-byte per-row scales, and 1,408 bytes of norm gains ([source] [Tokens4NES math.md](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/math.md), section 2.1). Its extra 7,024-byte row-sum table exists only for the MMC5 offset-binary correction, so the SNES needs none of it.

| Item | Bytes | Tag |
| --- | ---: | --- |
| int8 weights and per-row scales | 266,352 | [source] Tokens4NES |
| RMSNorm gains | 1,408 | [source] Tokens4NES |
| `tok512.bin` tokenizer | 6,227 | [source] [Hugging Face file listing](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K) |
| **Data total** | **273,987 (267.6 KiB)** | [derived] |

A 512 KiB (4 Mbit) LoROM holds the data with about 240 KiB left over for code, tables and a font. Storing weights sign-extended to 16 bits (a possible kernel layout) doubles the weights to about 520 KB and still fits in 1 MiB ([derived]). **ROM size is not the constraint on the SNES; operand movement is.**

### 2.1 Canonical tables

`tokens4snes-cli convert` writes canonical-v1, the logical tensors. It does not choose a cartridge bank (D18). The compact 512 KiB layout runs the stock checkpoint. Decision D19 selects direct page at `$2100` for the terminal and radio matrix kernels. Decision D20 keeps the compact layout after a two-core comparison with the 2 MiB bank-sliced candidate. [Measured layout decision](decisions.md#d20-keep-the-512-kib-compact-layout-for-stock-stories260k)

The quantizer matches Tokens4NES math.md section 2.1, and the bytes on disk do not. For each output row, `s = max|w| / 127`. A weight is `round_ties_even(w / s_eff)` clamped to [-127, 127]. The stored byte is that signed value. `-128` is never produced. An all-zero row stores scale mantissa 0 and exponent 0. Otherwise the scale is a block float: exponent `e = clamp(floor(8 - log2(s)), 0, 31)`, mantissa `m = round_ties_even(s * 2^e)` adjusted into [128, 255], and `s_eff = m * 2^(-e)`.

When loading a table directory, both the integer reference and the cartridge packer check every matrix row exponent against 0 through 31 and compare `luts.bin` byte for byte with the converter's fixed lookup tables. The exponent check covers embedding lookup and matrix rescaling before either performs a shift. These checks apply to the arithmetic inputs of canonical-v1. The host still accepts byte mantissas, signed byte weights including the diagnostic value -128, and signed Q4.11 norm gains. Internal kernel tests can supply synthetic data directly.

On disk, little-endian except the raw int8 and u8 files:

| File | Bytes | Contents |
| --- | ---: | --- |
| `weights.i8` | 259,328 | Signed row-major int8. Order: embedding `(512, 64)`, then each layer `wq (64, 64)`, `wk (32, 64)`, `wv (32, 64)`, `wo (64, 64)`, `w1 (172, 64)`, `w3 (172, 64)`, `w2 (64, 172)`. |
| `scales.u8` | 7,024 | For each matrix, every row's mantissa, then every row's exponent. |
| `norms.i16` | 1,408 | `round_ties_even(gain * 2048)` as i16. Per layer, RMSNorm attention (64) then FFN (64), then the final RMSNorm (64). |
| `tokenizer.bin` | 6,227 | Exact copy of `tok512.bin`. |
| `luts.bin` | 14,080 | `sq256` (256 u16), `rsqrt` (768 u16), `exp` (768 u16), sigmoid (8 x 256 u8), RoPE cos and sin (512 positions x 4 pairs, Q14 i16), then 128 pairs of recip u8 and scale mantissa u8. |

There is no MMC5 row-sum table and no quarter-square table. RoPE uses `freq = 1/10000^((2p)/8)` for pair `p` in 0..4, the same formula as the float reference, extended to 512 positions. `manifest.txt` is ASCII, written last, and two runs into empty directories match byte for byte, including the manifest. The relative Frobenius error on the pinned checkpoint is the band Tokens4NES published: mean about 0.61% and max about 0.71% ([source] Tokens4NES math.md section 2.1). The host check expects mean in 0.005..0.008 and max under 0.008.

The integer reference dequantizes with the combined mantissa `(m_x * m_w + 128) >> 8` and shift `e_x + e_w - 8 - out_q`, round-half-up on the magnitude. `Q_RES` is 11 and `Q_QK` is 9. The KV cache in the integer reference is packed int8 and stops at 256 positions (D6). The float reference cache stays 512 so the first positions can match the trained length. The T3 gate is teacher-forced on five prompts for 48 steps: top-1 at least 92%, mean KL at most 0.050, max KL at most 0.500, residual saturation 0 and every other clamp 0. Clamp counts are summed over all five prompts and both the teacher-forced and free-running passes (#95). Before #95 the counters were reset per prompt, so the gate saw only the last prompt's free run. One clamp is a named row rather than a gate: the RMSNorm output, `(norm * gain) >> 11` clamped to int16 before quantization. The cartridge applies the same clamp, so T2 parity holds. T3 reports the count on its own line. Under the original double-rounding activation quantizer, the 240-position run gave top-1 232/240 (96.67%), mean KL 0.004820, max KL 0.039468 and 13 RMSNorm output clamps (all negative, from -32,898 to -35,610). Under the current single-rounding rule (#94, [measured] host integer reference with T1/T2 cartridge parity on Snes9x and Mesen-S), the same 240-position run gives top-1 235/240 (97.92%, Wilson 95% [95.22%, 99.11%]), mean KL 0.003737 (prompt bootstrap 95% [0.003143, 0.004414] across 5 prompts), max KL 0.030759, residual saturation 0, other saturation 0 and 12 RMSNorm output clamps. It is not part of `all`, and CI skips it when `models/stories260K.bin` is absent.

**Single-rounding activation quantization (#94).** Given a signed `i16` vector `x` with nonzero peak `P = max(|x_i|)` in `1..=32768`, let `sh = floor(log2(P)) - 7` in `-7..=8` and `shift_left = 8 - sh` in `0..=15`. Form `norm = (P << shift_left) >> 8` in `128..=255`, load the stored block scale mantissa `m = scale_m128[norm - 128]` in `129..=255` from `luts.bin` (unchanged), and set exponent `e = q_bits + 7 - sh`. The represented scale is `t = m * 2^-(q_bits + 7 - sh)`. For every lane `v`, form `n = |v| << shift_left`; because `|v| <= P < 2^(sh + 8)`, `n` lies in `0..=65535` (including `v = -32768`, where `sh = 8`, `shift_left = 0`, `n = 32768`), fitting the 5A22 unsigned 16-bit dividend `WRDIVL/H` (`$00:4204-$00:4205`). Dividing by `m` (`WRDIVB`, `$00:4206`) yields `q = floor(n / m)` in 16 CPU cycles. Single-rounding `round(v / t)` with ties away from zero has exact magnitude `min(127, floor((n + m) / (2 * m))) = min(127, ((q + 1) >> 1))` for all integers `n >= 0` and `m >= 1`. At `norm = 255` and `|v| = 32767`, `q = 65534 / 255 = 256`, so the 65816 kernel (`src/rms64.inc` and `src/bench_math.s`) reads the full 16-bit quotient from `RDDIV` (`$00:4214-$00:4215`) before incrementing, halving, clamping to 127 and restoring sign. No NMI handler writes `$4202-$4206`. T0 (`math-check`) verifies 149 kernel rows including direct boundary, exact halfway tie and `i16::MIN` vectors, and Rust checks all 128 `scale_m128` entries exhaustively against the exact rational formula.

The math bench inside `t0` loads these LUT bytes and checks unsigned 32-bit division, a signed 16-by-16 shift-add, round-half-up shifts, softmax, SwiGLU, RoPE, RMSNorm, and the sampler against that integer reference. RMSNorm uses the square table and the rsqrt table, then `quantize_vec_i16` at `Q_RES` 11. Each quantized byte is stored zero-extended in -127..127, then the block-float mantissa and exponent. The sampler rows are at most 8 logits. They cover greedy ties, the repetition penalty, and an LFSR top-k draw that reads the exp table. The shift-add is the parity path for those scalar kernels. The production matrix product remains the PPU multiplier in `mac-check`. A separate tokenizer bench encodes eight short strings on a 12-piece vocabulary and matches `bpe_encode`. Scores in that bench are non-negative finite values, compared from the high byte as an unsigned bit pattern, which matches `f32` ordering for those values. Lookup keeps the highest index. An equal score keeps the earlier pair. That ROM does not hold `tok512.bin`. A third bench scans nine rows of 512 logits and matches `sample_next`. The fill and the greedy walk every logit. The kept top-k list is at most 8, so this is not a 512-way draw. Greedy rows lock a tie past the first 256 logits, a max at the last index, one repetition penalty, a duplicate recent id, a high-id flip, and a negative-logit flip. The two stochastic rows follow the exp table and the LFSR. A fourth bench takes rows of at most 4 int8 values, forms the dot with the textbook PPU multiply, and matches `rescale_acc`. A zero mantissa, a zero dot, a left shift, a round-half-up shift, a shift of zero, both saturation ends, and a dot that leaves signed 16 bits are in that bench. It does not choose among the three multiply forms. Nothing in these benches is a measured seconds-per-token figure.

One attention head in the same `t0` run matches `attend_head`. The length-8 dot is the textbook PPU product. The Q6 score is zero when either mantissa is zero. Otherwise `m_qk = (m_q * m_k + 128) >> 8`, `m_sc = (m_qk * 181 + 128) >> 8`, the shift is `e_q + e_k - 13`, and the result is round-half-up then clamped to i16. The value weight is zero when the probability or the V mantissa is zero. Otherwise `ediff = e_v - min_e`, and when `ediff` is below 16 the weight is `(p * m_v + (1 << (ediff + 7))) >> (ediff + 8)`. The bench walks positions 1, 50, and 255, which are 2, 51, and 256 keys, from one LFSR stream per head. Packed int8 stays the cache: 340 bytes per position and 337 positions in the 112 KiB budget, so 256 fits. Word KV is 660 bytes and holds 173 positions, so it is not chosen. The printed clocks are the host bus model for that run. They are not a seconds-per-token figure, and the bench does not choose the packed-ROM multiply form.

**Wide attention shifts.** The 65816 shifts the unsigned magnitude in four bytes. Carry after the last right shift is exactly the highest discarded bit. Add it to the shifted value, propagate through both words, then restore the sign. Halfway values round away from zero. This avoids constructing a rounding constant in a 16-bit temporary, which previously lost the bit at shifts of 17 and above. Even allowing signed byte magnitude 128, the QK dot has magnitude at most `8 * 128 * 128 = 131,072`. The combined mantissa is at most 254, so the score multiplier is at most 180 and the product at most 23,592,960. The AV path shares the shift routine and has magnitude at most `256 * 255 * 128 = 8,355,840`. Both fit the four-byte magnitude with room for rounding. A right shift of 33 produces zero. Native replay tests read signed scores below, at and above the half boundary for shifts 16 through 19 and check zero at shift 33.

### 2.2 Packed ternary row diagnostic

The model-free `t0` and emulator kernel checks compare 96 native rows with direct Rust signed dot products. There are 24 rows for each combination of width 60 or 64 and three or four ternary weights per code byte. The fixtures cover all 27 T3 and 81 T4 codes, zero and signed extrema for each input vector, and the last real lane of the partial T3 group at width 64. The tail is zero-padded in the activation vector.

Each code is twice the reflected ternary Gray rank, so it directly indexes a word in the group's table. The highest code is 52 for T3 and 160 for T4. The table entry is `B_g + sum(w_i * x_i)`, where `B_g = sum(abs(x_i))` for the group. The entries are unsigned and at most `2 * B_g`. The host widens the magnitude of `-128` to 128. The declared vector bias `B = sum(B_g)` must be at most 32,767, so every partial sum is at most `2 * B <= 65,534`. The native row clears carry once before the additions, then removes `B` to recover the signed dot in the range `[-B, B]`. The bench checks both sides of the declared-bias guard at 32,767 and 32,768.

The original fixture builds the tables in Rust. Its 96 rows and bias guard remain an independent control. The [native benchmark](verification.md#native-ternary-projections) starts from signed bytes already in WRAM. It widens each lane, accumulates the absolute bias, checks the bound and starts at `B_g - sum(x_i)`. The all-negative pattern has Gray rank zero. Consecutive ranks change exactly one trit by one, so the 65816 adds or subtracts one signed lane with fresh carry and stores the resulting word. The host provides the instruction sequence and packed codes, never the table values. Width 192 has `B <= 24,576` even with every activation at -128. For width 64, padding with two zeros in the three-lane case leaves `B <= 8,192`. All intermediate Gray entries and all unsigned partial sums satisfy the bound above. A new signed dot product oracle checks every row before any timing is reported.

**Table space and codes.** The compact tables use 54 bytes per three lanes or 162 per four. Strides of 64 and 256 put each group within one page when starting at `$0800`. The width-192 mixed layout uses 27 four-lane groups followed by 28 three-lane groups. The 55 bytes per row and 5,886 table bytes are independent of the weights. Within a 6,144-byte table budget this is the minimum code count using these two formats, even allowing a padded tail. For `n` groups with `a` four-lane groups, require `3n+a >= 192` and `54n+108a <= 6144`. For `n <= 54` the table needs at least `20736-270n >= 6156` bytes. This is a bound on this layout family only.

The tight four-lane stress case occupies `$01A0..$1FFF` inclusive, leaving 416 mirror bytes. The 192 activations plus guard occupy `$00A0..$0160`, the stack starts at `$019F` with a sentinel at `$018F`, and long stores put the results at `$7E:2000`. The other cases use tables at `$0800`, inputs at `$0300`, results at `$0400` and the stack at `$01FF`. A shared build requires identical integer input bytes and group layout. Each projection can apply its own scale during requantization. Distinct quantized expert activations need separate down-projection tables.

**Why the H/V spans fit.** The display is blank, IRQ, NMI and HDMA are off, direct page is zero and interlace is off. Use the [instruction and bus bounds](research.md) and [NTSC field timing](https://wiki.superfamicom.org/timing). Allow 12 CPU cycles per Gray edge, 50 per lane and 100 additional per group. A build tile takes at most `16*(80*12+4*50+100) = 20160` CPU cycles for four lanes or `22*(26*12+3*50+100) = 12364` for three. A group read plus add takes at most 11 cycles. With 64 additional cycles per output row, the longest tile is bounded by `max(64*(22*11+64),32*(64*11+64)) = 24576`. Allow another 256 cycles for latches and transitions. Even charging 12 master clocks per cycle and 40 refresh clocks on 263 overlapping scanlines gives `(24576+256)*12+263*40 = 308504`, below the shortest field's 357,364 clocks. Thus a pair of latches can cover at most one wrap. The harness also rejects a nominal span above 315,000 clocks and verifies the field transition using STAT78 before and after the latch. Those two reads are less than one line apart. A change requires V=261 (earlier field) or V=0 (later field).

**Four activation levels with ROM tables.** The Q2 diagnostic starts with the same signed bytes in WRAM as the native T4 diagnostic. For each byte x use the digit d = floor((x + 128) / 64) and reconstruct 32(2d - 3). The four levels are -96, -32, 32 and 96. Ties go up, including zero to +32. The maximum absolute error is 32. For a ternary weight row w the dot error is at most 32 times its number of nonzero entries. This bound says nothing about downstream accuracy. These widths need no padding. A padded lane would require a zero weight.

Four aligned 256-byte digit maps convert raw bytes to disjoint contributions at bit offsets 0, 2, 4 and 6. The sum forms key k in 0..255 without carry. Three more 256-byte maps select the pointer for k. Let b = 1 + floor(k / 128) and a = $8000 + 162(k mod 128). Bank b or its FastROM mirror b + $80 stores 81 little-endian words from a. The greatest address read is $D0FF. The two 20,736-byte banks of values and seven maps take 43,264 bytes, excluding code, weights, alignment and spare space. The test image rounds up to 128 KiB. The 16 or 48 three-byte pointers use 48 or 144 WRAM bytes starting at $0100. Direct page D = $0100 stays aligned. Its end at most $018F is below the stack guard at $01EF.

For each of the 81 Gray patterns, the word equals 12 plus the dot of four ternary weights with the four unscaled levels (2d - 3). Each word lies in 0..24. The 8-bit Y index holds twice the pattern rank, at most 160. Accumulate with one initial carry clear. The maximum sum is 48 times 24 = 1,152. Subtract 12 per group once per row and shift left five times. The reconstructed dot lies in -18,432..18,432, exact in signed 16 bits. All 256 keys and 81 ranks are included in the extra six matrices per mapping. Each emulator checks every selected pointer and final dot against Rust. The traced host core also checks the code and both ROM bytes for every lookup.

For H/V timing the setup tiles select at most 16 pointers apiece. Allow 80 cycles per pointer and 256 per tile for latches and transitions. For a row allow 12 cycles per group for the indexed code read and indirect addition, plus 80 cycles for debiasing, rescaling, storing and looping. The longest row tile is bounded by max(64(16 times 12 + 80), 32(48 times 12 + 80)) = 20,992 cycles before latches. Both tiles fit the same conservative field bound above. See the [measurements](verification.md#four-level-activation-lookup).

`prefill` skips final RMSNorm and the tied classifier on every prompt token except the last. Generated tokens still run both. On `stories260K` the classifier is 32,768 MACs, 11.2% of a position-50 token (291,968 MACs). Tokens4NES's figure for the same skip is about 7.5% of steady-state cycles, a different base ([source] Tokens4NES math.md section 3.3). The five receipt prompts and one 132-token held-out paragraph, 148 skipped tokens in all, keep the same KV CRC-16 and the same 8 greedy token ids with the skip on and off. Three release runs of that prefill on the host integer reference stayed near 29.7 ms with the classifier and 27.2 ms with the skip. The held-out paragraph alone stayed near 26.1 ms and 23.9 ms. Those times are [measured] on the host reference. They are not a console time, and the seconds in section 4 stay on the MAC formula. The packed-ROM multiply form is not chosen, so this skip is not a 65816 kernel yet.

The lineage context budget stays 256 positions (D6). `keep_indexes` leaves the first 4 tokens and the most recent window in place, and those indexes are the RoPE positions. A session is the prefix, then a state card of 16 to 24 tokens, then the turns that fit in the remaining budget. A turn that crosses the boundary keeps its tail. The host save stores token ids, the scene id, the card, and the sampler state, with version 2, the model SHA-256, the tokenizer SHA-256, and a CRC-16. Two slots mean a torn write leaves the previous record. The record has no KV snapshot. A mismatched hash is rejected. Reloading it and running the same prefix again repeats the next 16 greedy tokens on the host integer reference. This is not a console power cycle. The flagship budget is not in this check. `stories260K` stays the baseline.

`tools` scores five phrases on that same integer reference. tok512 has no whole-word token for heard, wrote, went, or slept, and " wrote" and " went" share the piece " w", so those station phrases fail the distinct-token check. The phrases that pass are " saw the end.", " said the end.", " had the end.", " play the end.", and " want the end." The dispatch token is the verb, after the encoder's leading space. Observations are the tokens added after the phrase, and each one is 1 to 6. A gap of half a nat is 256 at Q6.9, which is the classifier scale. The issue's example of 32 is that same half nat written in Q6. On 200 scripted prefixes the first token alone matches the full-phrase score on 47. At half a nat the two methods agree on 100, with 66 fallbacks. The smallest gap that reaches 95 percent is 1129. It still trusts 11 first-token decisions, with 1 matching, so 189 of the 200 points fall back to the phrase. The gap that trusts no miss is 2388, and at that gap every point scores the phrase. Phrase winners are SEE 0, SAY 59, HOLD 111, PLAY 0, WANT 30. The scripted cue matches the phrase winner on 34 of 200. That cue is the prefix group, not a graded label. Three release runs on this machine stayed near 4.38 ms per decision for the phrase score and 4.14 ms per decision for first-token scoring at the 95 percent gap (0.00438 s and 0.00414 s). Those times are [measured] on the host integer reference. They are not a console time, and the seconds in section 4 stay on the MAC formula. The flagship mode and MODEL ON versus MODEL OFF are not in this receipt. Wave 17B (`#27`, `#144`, PR `#237`) adds calibrated first-token margin abstention and closed tool kernels in [verification.md](verification.md). The [held-out station experiment](verification.md#held-out-station-orders-on-the-host) freezes that threshold and also compares 5 or 6 indexed classifier rows, including abstention, with the full 512-row head. Each row still uses the original 64 signed products, per-row scale and signed Q9 clamp. The [native station receipt](verification.md#indexed-station-classifier-on-the-65816) verifies the indexed Q9 values and the five layer boundaries on two emulators. A validated vocabulary ID in 0 through 511 addresses bytes `64 * id` through `64 * id + 63` within a single 32 KiB embedding bank, with mantissa at `id` and exponent at `512 + id` in the scale table. The [playable Station Shift replay](verification.md#playable-station-shift) measures the same closed semantics from a controller submission through the visible proposal, including the inventory change after a filing.

`prefix` stores the packed int8 KV for a finished prefix and resumes it on that same integer reference. The lineage record is 340 bytes per position: five layers of 32 K bytes, a K scale, a K exponent, 32 V bytes, a V scale, and a V exponent. The blob is little-endian. Its header is magic `RKV1`, version 1, 5 layers, 340 bytes per position, the prefix length, the CRC-16 of the prefix token ids, and the 32-byte model SHA-256. A CRC-16/CCITT of everything before those two bytes closes the blob. The header plus that CRC is 46 bytes. This is not Tokens4NES's 8-byte full-cache dump, and the two files are not interchangeable. The flagship 544 bytes per position is not in this record. Resume clears the cache, copies positions `0..len`, and runs the last prefix token once. That token rewrites its own slot before attention reads it, so the blob does not store logits. The next 32 greedy tokens use top-k 1, inverse temperature 16, and LFSR `0xACE1`, the same draw as the context reload. Three prefixes from the receipt prompts ("Once upon a time", "One day, a little", "Lily had a") are 15 positions in all. The three blobs are 5238 bytes. Token ids and the KV CRC matched a cold skip-prefill on each prefix. Three release runs on this machine stayed near 0.75 ms per prefix for the cold prefill and 0.17 ms per prefix for the copy plus the last token (0.00075 s and 0.00017 s). Those times are [measured] on the host integer reference. They are not a console time, and the seconds in section 4 stay on the MAC formula. The fixed-scene diagnostic now reads the same blob format from LoROM bank 14. See the [DMA replay](verification.md#fixed-scene-prefix-replay) and Wave 18B context-policy / 512-position receipts (`#25`, `#26`, PR `#240`) for independent emulator frame counts.

`stress` compares the float reference and the integer reference, teacher-forced, for 256 positions on "Once upon a time". The float model's top-1 token is the next forced id after the prompt ends. The first 48 positions match top-1 on 47, with mean KL 0.002860. The last 48 match top-1 on 45, with mean KL 0.005221. The maximum KL is 0.060738. Residual saturation is 0. Those figures sit inside the T3 thresholds on this one prompt. They are not the five-prompt T3 gate, and the seconds in section 4 stay on the MAC formula. The same run then takes that prompt's 5 token ids down three paths. Cold fill and token-id replay each run all 5 forwards. The resident path copies the prefix blob and runs the last token once. All three produce the same 16 greedy tokens and the same KV CRC. Six release runs on this machine stayed near 0.81 ms for the cold fill and 0.17 ms for the resident path (0.00081 s and 0.00017 s). Five replays stayed near 0.80 ms and one was 1.10 ms. Replay runs every saved token again, so that time sits with the cold fill. Those times are [measured] on the host integer reference. They are not a console time. The token-id save holds no KV. It stores the model SHA-256 and the tokenizer SHA-256, and a mismatch is rejected. See Wave 18B (`#18`, `#1`, `#6`, PR `#240`) for on-cart DRY and 512-position HiROM/SRAM KV receipts.

### Bounded assistant tool references

The host training [trace generator](models/training-playbook.md) uses unsigned 16-bit values. Multiplication peaks at `99*99 = 9801`, conversion at `600*100 = 60000` centimetres and dice totals at `10*100 = 1000`. Reject zero or out-of-domain arguments before arithmetic. Arithmetic and unit conversion preserve RNG state.

For dice, take the first two bytes of `SHA256("tool-traces-v1/rng/{seed}/{call}")` in big-endian order, replacing zero by one. Pass the nonzero state explicitly. Each transition shifts right and XORs with $B400 when the old low bit was set. For s sides, form `u = next_state - 1` in 0 through 65534. Reject and advance again when `u >= 65535 - (65535 mod s)`. The accepted range contains an integer number of complete residue classes. A face is `1 + u mod s`. This removes unequal residue counts over the cycle. Consecutive LFSR samples are deterministic and correlated. Return the sum and final state without committing a runtime draw. The training reference has no native parity tier.

### Candidate int8 study v1

`tokens4snes-cli eval-int` is a host experiment for tied tok512 students (#121). The stock cartridge still uses canonical-v1. A candidate has no native parity tier. The study reads a digest-pinned checkpoint of up to 64 MiB, subject to a 64 MiB float KV cache limit, at most 256 layers, width d at most 4,096, hidden width at most 65,536 and even head width H. Each query head uses KV head `floor(query / (heads / kv_heads))`. At most 256 cache positions are live. The modeled KV bytes per token are `layers * (2 * H * kv_heads + 4)`, including one mantissa and exponent each for K and V per layer. The host allocations and a native bank layout are separate.

The fraction counts `R,G,A` in `--fraction-bits` default to `11,11,11`. R (6 through 11) applies to the embedding, residual adds and the outputs of Wo and W2. G (6 through 11) applies to the output of SwiGLU. A (8 through 11) applies to V, the attention mix, W1 and W3. The stored words remain signed i16. With b fractional bits the interval is `[-32768,32767] / 2^b`. Fewer fractional bits buy range at lower precision without changing the number of bytes. Q, K and logits retain 9 fractional bits, the attention score 6, gains and normalized vectors 11. Table generation uses floats. All candidate forward operations use integers.

- **Rows.** Use the stock converter's signed codes in -127 through 127 and per-row scale. Each absolute partial sum is bounded by `127 * sum(abs(row))`. Report the largest bound for the tied classifier and each layer. The largest permitted theoretical bound is `65536 * 127^2 = 1,057,030,144`. The host checks signed 32-bit capacity. A native signed 24-bit version needs a bound at most 8,388,607 or a separate reduction proof. The combined mantissa is at most 254. Activation exponents are 5 through 25 for nonzero blocks, weight exponents 0 through 31. The projection shift is at least -14, so even the unrounded left-shifted product stays below 2^53 in i64.
- **Block quantization.** Preserve the two scale bytes. For nonzero peak P let `s = floor(log2(P)) - 7`, in -7 through 8. Use the canonical mantissa m indexed by `floor(P / 2^s) - 128` and exponent `b + 7 - s`. The single-round code magnitude is `min(127, floor((abs(v) * 2^(8-s) + m) / (2*m))) = min(127, ((floor((abs(v) * 2^(8-s)) / m) + 1) >> 1))`. Restore the sign. This rounds once at the represented scale, ties away from zero, and is now the active canonical cartridge rule (#94) via the 5A22 hardware divider at `$4204-$4206`. Zero blocks have zero scale and codes. The legacy arm retains the two original roundings for ablation comparisons.
- **Normalization.** Use the stock shift to signed lanes u of magnitude at most 127. The sum of squares fits u32 at `4096 * 127^2 = 66,064,384`. Normalize that sum by powers of four to index m in 256 through 1,023 with exponent k. The reciprocal table becomes `round_ties_even(4096 * sqrt(d/m))`, at most 16,384. Shift the product with u by k+1. This absorbs the width factor and reproduces the original table at d=64. As in the stock rule, zero inputs yield zero and gain multiplication ends with a rounded shift by 11 and an i16 clamp.
- **Attention.** Q14 rotations use the checkpoint head width in the frequency exponent. The raw paired products sum to at most `2 * 32768 * 16384` in magnitude. Replace 181 in the Q6 score above by `round_ties_even(512/sqrt(H))` (at most 362). A head dot is bounded by 66,064,384. Use i64 for the scaled dot. Keep the original exp table and aligned value weights. The sum of absolute value terms per lane is at most `256 * 254 * 127 = 8,258,048`. Shift it by `min_e - A` and clamp. Count QK clamps even when all V blocks are zero.
- **Feed-forward.** The signed sigmoid lookup index uses shift `e + A - 7`. Choose the first e in 0 through 7 where the truncated peak fits 127, or use 7. The sigmoid byte multiplies W1's result and rounds down in scale by eight bits. Multiply that signed value by W3's result, then round by `2*A - G` (5 through 16) and clamp. The unshifted product magnitude is at most 2^30. The receipt counts i16 clamps at residual, normalization and other stages separately. Byte quantizer clipping and table index limits are outside those counts.

**Optional residual guard (host only).** With `--residual-guard` (`rg5`), each token starts at the configured R. Before each attention and feed-forward addition, sum the two signed i16 vectors in signed i32 at the current R. If any sum would overflow i16 and R exceeds 5, divide **every** sum by two, round ties away from zero and decrement R once. Both signs fit because the original sum lies in `[-65536,65534]` and the result lies in `[-32768,32767]`. Each rescale introduces at most `2^-R` absolute error in real units using the incoming R. At R=5 retain the ordinary saturating add and count any clamps. Embedding and projection clamps before addition remain visible and cannot be recovered.

The shared R follows the residual through this token's remaining layers. Subsequent Wo and W2 projections target that R. RMS normalization consumes a vector with a common scale and returns Q11, so the residual exponent never directly enters a block quantizer or the KV cache. Rounding can still change normalized values and future tokens. Lowering R increases the projection right shift. The left-shift bound above still holds. Diagnostics align absolute sums before rounding or clipping to Q11 via `abs(sum) << (11 - R)`, bounded by `65536 << 6 = 4194304`. Count overflowing lanes before rescaling, rescaled vectors, actual clamped lanes and minimum outgoing R per layer and site. The residual clamp total includes the separate embedding count. The guard changes no stock arithmetic or stored word sizes. Native implementation, cost and parity remain open.

See the [assistant calibration](models/assistant.md#integer-calibration) for measured development examples. The legacy control on the stock checkpoint checks each logit and each new KV byte against the stock Rust reference for eight steps. The stock T3 and 300-story fixture remain separate checks.

### Bit-exact int8, ternary, and 2-bit QAT formats (#122, #123)

`tokens4snes-train` implements the host QAT graph in `tools/tokens4snes-train/src/qat.rs`. Graph version 2 follows the [candidate int8 study](#candidate-int8-study-v1) with single rounding and no residual guard. The independent CLI and trainer tests check the same eight inputs, all 4,096 signed Q9 logits and three clamp totals at each of 11,11,11, 8,8,9 and 6,6,9. This is a synthetic host check. Native parity requires a separate replay.

For a normalized peak `n` in 128 through 255, the mantissa comes from the rounded reciprocal `r = round(127 * 256 / n)`, then `clamp(round(128 * 256 / r), 128, 255)`. RMSNorm shifts the peak into 64 through 127, rounds each signed lane with ties away from zero and limits its magnitude to 127. For width at most 4,096 the sum of squares fits 66,064,384. The normalized intermediate stays wide until after multiplication by the Q11 gain. Only the final i16 saturation counts as a norm clamp. The sigmoid table rounds `255 / (1 + exp(-x))` to nearest even. Its signed index rounds ties away and clips to -128 through 127.

The three fraction counts R, G and A follow the same bounds as the candidate graph. Embeddings, Wo and W2 target R. Values, attention mixtures, W1 and W3 target A. SwiGLU rounds by `2*A - G` (5 through 16) before packing at G. The signed i16 residual sum uses a wide intermediate in -65,536 through 65,534. Norm outputs remain Q11, Q/K and logits remain Q9. These settings leave weight and KV storage unchanged.

- **Per-row weight formats.**
  - `int8`: identical to `convert.rs` (`s = max|w|/127`, `m in [128, 255]`, `e in [0, 31]`, codes in `-127..=127`). L1 partial-sum bound per row is `127 * sum(|q|) <= 127^2 * n_in`.
  - `ternary`: per-row abs-mean scale `alpha = max(mean(|w|), max|w|/127)` encoded as block-float `(m, e)`, codes in `{-1, 0, +1}`. L1 partial-sum bound per row is `127 * n_in` (so width 688 gives `87,376 <= 8,388,607`, well inside signed 24-bit).
  - `q2` (2-bit symmetric): per-row `s = max|w|/3` encoded as block-float `(m, e)`, nonzero rows quantized to symmetric 2-bit odd codes `{-3, -1, +1, +3}` (all-zero rows store `m = 0, e = 0` and codes `0`). L1 partial-sum bound per row is `3 * 127 * n_in` (width 688 gives `262,128 <= 8,388,607`).
- **Activation formats.** Dynamic single-rounding (#94), learned static power-of-two shift (`int8-static`, `m = 128`, frozen in the tail), or the four-level Q2 lookup codebook `{-96, -32, +32, +96}` (`ternary-act-q2`, #184).
- **Direct export (`T4SQAT1`, version 2).** Three unsigned bytes R, G and A follow the static-scale flag. The last training forward supplies the weight codes, scales, static shifts and Q4.11 norm gains. A trailing SHA-256 covers the header and payload. Version 1 had different arithmetic and is rejected. The run configuration binds the graph version and fractions on resume. `qat-check` compares Burn's straight-through logits with the trainer integer graph in seven modes and checks export reload and rounding ties. A separate conditional test checks eight stock BOS decisions. The [development receipt](models/training-playbook.md#stage-7-quantization) scores the reloaded export with scales frozen.

#### Restoring one ternary projection family

The frozen [ternary controls](models/assistant.md#ternary-controls-for-the-next-study-123) reuse the same ternary input lookup in every arm. Only the final use of the tied matrix, W1, or the W3 and W2 pair reads the original f32 weights. For activation codes `a` with scale `m * 2^(-e)`, a restored row computes `round(sum(w[i] * a[i]) * m * 2^(q-e))` in f64, with ties away from zero. The boundary saturates to signed i16 and counts clamps. The fraction count `q` is 9 at the output, A at W1 and W3, and R at W2. Before rounding, the magnitude is bounded by `127 * sum(abs(w)) * m * 2^(q-e)`. The ordinary 24-bit accumulator checks cover only the remaining integer rows. Restored projections have no native accumulator or cartridge format. The probe cannot change exported weights or training state.

### Text-only escape study

The [tokenizer study](models/tokenizer-study.md#reversible-fallback-study) compares two possible interpretations of fallback IDs 3 through 258 **after** pinned BPE. Keep 0 through 2 and 259 through 511 unchanged. In the direct layout set b to the original fallback byte. In the swap layout exchange the 29 bytes 00 through 1F except 09, 0A and 0D with E0 through FC in ascending order, leaving all other bytes unchanged. This permutation is an involution.

For b below 192 emit `3+b`. Otherwise emit 195 followed by `131+(b-192)`. Direct fallback codes are 3 through 194 and payloads are 131 through 194. No one-ID code starts with 195. A pending escape accepts only those 64 payloads. Undo the permutation after decoding. All 256 bytes have distinct prefix-free codewords and the 63 IDs from 196 through 258 remain outside text. Reject standalone controls, missing payloads and invalid IDs in the text decoder.

The length of an N-ID document increases by exactly the number of fallback bytes whose permuted value is 192 or greater. The worst case is 2N, or 510 IDs for a 256-ID window with unchanged BOS and EOS. Report how many complete documents cross the 256-ID boundary. Never cut an escape pair. This experiment leaves on-cartridge IDs, masks and model weights unchanged.

## 3. RAM budget

Per position the KV cache holds K and V for every layer, 32 bytes each (4 KV heads x head size 8), int8: 2 x 32 x 5 = 320 bytes ([derived]). `Tokens4NES` budgets 340 bytes per position ([source] [Tokens4NES ROADMAP](https://github.com/pueo-labs/Tokens4NES/blob/main/ROADMAP.md)); this repo plans with 340 until its own layout fixes the number. The two figures bracket the answer, so both are shown.

Assumption: 16 KiB of the 128 KiB WRAM is reserved for stack, direct page, activation vectors, token buffers and the display shadow, leaving 112 KiB (114,688 bytes) for KV ([estimate], to be replaced by a measured map).

| Context | KV bytes at 320 B/pos | KV bytes at 340 B/pos | Fits in WRAM (112 KiB after reserve)? |
| ---: | ---: | ---: | --- |
| 84 (`Tokens4NES`) | 26,880 | 28,560 | yes |
| **256 (baseline plan)** | **81,920** | **87,040 (85 KiB)** | **yes, with 27 to 32 KiB spare** |
| 337 | 107,840 | 114,580 | the most that fits at 340 B/pos ([derived] 114,688 / 340 = 337) |
| 358 | 114,560 | 121,720 | the most that fits at 320 B/pos ([derived] 114,688 / 320 = 358) |
| 512 (trained context) | 163,840 | 174,080 (170 KiB) | no; needs 49 to 59 KiB beyond WRAM |

The [chat cartridge](models/chat-v1.md) uses the packed 340-byte record. For a budget P from 18 through 256, KV occupies 340P bytes (21,760 at the default 64 and at most 87,040). A D-byte draft has six prefix bytes, one LF, a leading space and BOS. Joint byte-pair encoding only reduces the D + 9 bound. Limiting D to min(30, P - 10) leaves at least one position free. The final prompt position already produces the first decision. At most 39 two-byte IDs occupy $7e3240 through $7e328d. Raw letters and a guard occupy $7e3290 through $7e32ae, below scene state at $7e3300.

A 512-byte ROM table gives the first LF offset in displayed characters per piece. The value 255 means there is no LF. Packing rejects a colliding offset. The stop word at $7e33ea and the visible character limit at $7e33ec keep a second line out of the transcript even when LF falls inside a piece. The dot products, quantization and KV layout stay the same.

Cartridge SRAM is 32 KiB on most boards ([source] [research.md](research.md) section 2.3), so WRAM plus a 32 KiB SRAM gives 144 KiB after the reserve, which holds 433 to 460 positions ([derived] 147,456 / 340 = 433, / 320 = 460). Full 512 needs 160 to 170 KiB of KV, so it would need a 64 KiB or 128 KiB SRAM board, which is rarer ([source] same). The baseline therefore caps context at 256 and treats 512 as an optional lane.

SRAM use in the baseline: the saved story (token ids and sampler state), a version byte, the model SHA-256, the tokenizer SHA-256, and a checksum. A KV snapshot does not fit in 32 KiB (32,768 / 340 = 96 positions). Copying 32 KiB between WRAM and SRAM by DMA is about 12 ms ([derived], [research.md](research.md) section 2.4).

## 4. Speed estimates

**All of this section is [estimate].** The model is:

    seconds per token = MACs(t) x (wall master clocks per MAC) x (1 + overhead) / 21,477,273

- Wall clocks per MAC: the reported PPU-multiplier figures in [research.md](research.md) section 3, bracketed by the best case (tuned, FastROM, 179.2) and a pessimistic case (textbook, SlowROM, 333.8).
- Overhead, shown both ways until Wave 1 measures it. 5% covers RMSNorm, softmax, SiLU, RoPE, sampling and activation quantization. That 5% is an assumption; no source gives it for this machine. 15% is Tokens4NES's own non-MAC overhead ([source] Tokens4NES math.md, "Non-MAC overhead ... ~15%"). The MACs are cheaper here than on the NES, so the non-MAC share should rise. 15% is the safer planning figure until a measurement replaces both.
- The reported per-MAC figures already include DRAM refresh because they are wall-clock measurements; the 97.07% figure in section 1 is not applied a second time.
- Each 15% cell below is `MACs x clocks x 1.15 / 21,477,273`, rounded on its own. It is not the 5% cell scaled after rounding.

| Kernel (reported clocks per MAC) | Pos 50, 5% | Pos 50, 15% | Pos 255, 5% | Pos 255, 15% |
| --- | ---: | ---: | ---: | ---: |
| PPU tuned, FastROM (179.2) | 2.56 | 2.80 | 3.71 | 4.06 |
| PPU tuned, SlowROM (220.5) | 3.15 | 3.45 | 4.56 | 5.00 |
| 5A22 `$4202`, SlowROM (317.3) | 4.53 | 4.96 | 6.56 | 7.19 |
| PPU textbook, SlowROM (333.8) | 4.76 | 5.22 | 6.91 | 7.56 |
| quarter-square tables, SlowROM (570.9) | 8.15 | 8.93 | 11.81 | 12.94 |

Worked example, PPU tuned, SlowROM, position 50, 5%: 291,968 x 220.5 x 1.05 / 21,477,273 = 3.15 s. The same inputs at 15%: 291,968 x 220.5 x 1.15 / 21,477,273 = 3.45 s.

**Headline, at the 5% assumption: about 2.6 to 4.8 s per token at position 50 on a stock 5A22 with the PPU multiplier, roughly 0.2 to 0.4 tokens per second.** At Tokens4NES's 15% the same clocks are about 2.8 to 5.2 s per token. `Tokens4NES` measured 15.1 s/token (MMC5) to 21.9 s/token (SXROM) over a 70-token run in emulation ([source] [Tokens4NES harness-and-evals](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/harness-and-evals.md)). The estimated gain at 5% is about 3x to 9x ([derived]: 15.08 / 4.76 = 3.2, 21.87 / 2.56 = 8.5). At 15% it is about 3x to 8x ([derived]: 15.08 / 5.22 = 2.9, 21.87 / 2.80 = 7.8). The multiplier is most of it either way: the quarter-square row is the same technique `Tokens4NES` uses, and the PPU multiplier cuts its per-MAC cost by 2.6x on SlowROM ([derived] 570.9 / 220.5). Any other doc that quotes one of these speeds names which overhead it uses.

What would make these wrong: our kernel may not reach the reported primitive costs on 64 to 172-wide matrices; either overhead may be wrong; attention at long context is not a clean MAC count; real hardware may differ from the emulator. Wave 1 of the [roadmap](../ROADMAP.md) exists to replace this table with measurements. Once the kernels are measured, the measured overhead replaces both columns.

The signed-overflow fix-up rate is a host count, not one of those wall-clock rows. Under legacy double-rounding on `stories260K`, weight-matrix true products took the fix-up on 0.571% of MACs and the latch-chain partial on 0.573% (553,401 / 96,470,016, allowance 0.637 clocks per MAC). Under single-rounding (#94) on the same corpus SHA-256 `bfbc53f9172b400962fad9df520940fff1102cc11776799b628c3dfe1c2d0516`, weight-matrix true products take 0.565% (545,839 / 96,470,016) and the latch-chain partial takes 0.571% (551,175 / 96,470,016, [measured] integer reference). No kind is over 10%. The old planning allowance of about 2 clocks per MAC assumed a 1.8% random rate; at 551,175 of 96,470,016 that allowance is 0.634 clocks per MAC ([derived] `2 * 551175 / 96470016 / 0.018`, truncated to three decimals). The seconds in the table above do not move, because they use the reported 179.2 and 220.5 figures. The Design B planning total of 143 clocks still includes the old 2. Details and the per-kind table are in [65816-optimization.md](65816-optimization.md) section 3.1.

### Co-designed ternary model, for context

elya-snes reports 6.88 tokens/s (SlowROM) and 7.85 (FastROM) for its custom ternary model, 102,400 ternary weights, 3 layers and 20 positions of context, in a README that also says it has never run on real hardware ([reported]; its project page quotes slightly different figures, 7.03 and 8.02). That is a different, smaller model; it shows what co-design buys (about 2x per MAC, [reported]) and what it costs (a trained model with a 20-token context). It is outside this project's baseline.

## 5. Model sizing: open checkpoints and what fits

All sizes below are [derived] from the config headers of the checkpoint files (read directly for the llama2.c family) and the architectures in each model card. Speeds are **[estimate]**: none has been measured here.

### 5.1 Candidate checkpoints

| Checkpoint | Architecture | dim | hidden | layers | heads | KV heads | vocab | trained context | parameters | license |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| [`stories260K`](https://huggingface.co/karpathy/tinyllamas/tree/main/stories260K) | Llama 2 style (RMSNorm, RoPE, SwiGLU, GQA) | 64 | 172 | 5 | 8 | 4 | 512 | 512 | 260,032 | MIT (tinyllamas and [llama2.c](https://github.com/karpathy/llama2.c)) |
| [`stories15M`](https://huggingface.co/karpathy/tinyllamas/resolve/main/stories15M.bin) | same | 288 | 768 | 6 | 6 | 6 | 32,000 | 256 | 15,204,000 | MIT |
| [`stories42M`](https://huggingface.co/karpathy/tinyllamas/resolve/main/stories42M.bin) | same | 512 | 1,376 | 8 | 8 | 8 | 32,000 | 1,024 | 41,755,136 | MIT |
| [`stories110M`](https://huggingface.co/karpathy/tinyllamas/resolve/main/stories110M.bin) | same | 768 | 2,048 | 12 | 12 | 12 | 32,000 | 1,024 | 109,595,392 | MIT |
| [TinyStories-1M](https://huggingface.co/roneneldan/TinyStories-1M) | GPT-Neo (learned positions, GELU, LayerNorm) | 64 | 256 | 8 | 16 | n/a | 50,257 | 2,048 | about 3.75 M | model card states none; the [dataset](https://huggingface.co/datasets/roneneldan/TinyStories) is CDLA-Sharing-1.0 |
| [TinyStories-3M](https://huggingface.co/roneneldan/TinyStories-3M) | GPT-Neo | 128 | 512 | 8 | 16 | n/a | 50,257 | 2,048 | about 8.3 M | same |
| [TinyStories-8M](https://huggingface.co/roneneldan/TinyStories-8M) | GPT-Neo | 256 | 1,024 | 8 | 16 | n/a | 50,257 | 2,048 | about 19.7 M | same |

Notes on the table:

- llama2.c family: the 28-byte header of each `.bin` was read directly and gives dim, hidden, layers, heads, KV heads, vocab and sequence length; the parameter counts are `(file size - 28) / 4` and agree with the [llama2.c model table](https://github.com/karpathy/llama2.c#models) and the file sizes in the tinyllamas listing. The counts include norms.
- The open llama2.c-format tiny1m checkpoint sits between 260K and 15M. See the [paired study](#paired-tiny1m-candidate-study). The GPT-Neo TinyStories models are the nearest in size, but they are a different architecture: a 50,257-token vocabulary makes the embedding 3.2 M of TinyStories-1M's 3.75 M parameters ([derived] 50,257 x 64), their license is not stated on the model card, and they would need a GPT-Neo forward pass instead of the Llama-style one `Tokens4NES` verifies. They are listed for completeness and are not candidates for the baseline.
- "TinyStories-1M" holds about 3.75 M parameters; the name is the model card's. [derived]

### 5.2 ROM bytes by quantization

Weight bytes are matrix weights only, with one 2-byte scale per output row, the RMSNorm gains and the tokenizer file added. Norm gains are known only for `stories260K` (1,408 bytes, from Tokens4NES); for the larger checkpoints they are a few KiB at most and are counted as 0. The llama2.c 32,000-token tokenizer size of 433,869 bytes is [derived] from the header layout (a 4-byte max token length plus 32,000 entries of a 4-byte score, a 4-byte length and the token bytes); it was not read from a file listing, so it is [unverified]. int8 is 8 bits per weight; int4 is 4 bits per weight (two weights per byte); ternary is 2 bits per weight as stored (four ternary weights per byte; the information content is log2(3) = 1.58 bits). Code, fonts and tables are not included.

| Checkpoint | Quantization | Weight bytes | Row scales (2 B per row) | RMSNorm gains | Tokenizer | ROM data total | Fits 6 MB commercial maximum? |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `stories260K` | int8 | 259,328 | 7,024 | 1,408 | 6,227 | 273,987 (0.26 MiB) | yes |
| | int4 | 129,664 | 7,024 | 1,408 | 6,227 | 144,323 | yes |
| | ternary | 64,832 | 7,024 | 1,408 | 6,227 | 79,491 | yes |
| `stories15M` | int8 | 15,187,968 | 99,712 | 0 | 433,869 | 15,721,549 (15.0 MiB) | no |
| | int4 | 7,593,984 | 99,712 | 0 | 433,869 | 8,127,565 (7.75 MiB) | no |
| | ternary | 3,796,992 | 99,712 | 0 | 433,869 | 4,330,573 (4.13 MiB) | yes, by size only |
| `stories42M` | int8 | 41,680,896 | 148,992 | 0 | 433,869 | 42,263,757 | no |
| | int4 | 20,840,448 | 148,992 | 0 | 433,869 | 21,423,309 | no |
| | ternary | 10,420,224 | 148,992 | 0 | 433,869 | 11,003,085 | no |
| `stories110M` | int8 | 109,510,656 | 254,464 | 0 | 433,869 | 110,198,989 | no |
| | int4 | 54,755,328 | 254,464 | 0 | 433,869 | 55,443,661 | no |
| | ternary | 27,377,664 | 254,464 | 0 | 433,869 | 28,065,997 | no |

The 32,000-entry token embedding, which is also the classifier, is 61% of `stories15M`'s matrix weights (9,216,000 of 15,187,968). The 6 MB commercial maximum is from [research.md](research.md) section 2.2 (Tales of Phantasia and Star Ocean). SA-1 cartridges can address up to 8 MB ([source] fullsnes), which still does not fit `stories15M` at int4.

#### Picture planner tensor sizes

The host picture planner (`tokens4snes-train planner`, #73) exports int8 and ternary weights as signed bytes. For B buckets, embedding width d and v vote pairs, the tables occupy `B(d + v) + 4 + 4v + 8` bytes. The embedding scale and vote multiplier are present even with no votes. Each dense matrix with r outputs and c inputs adds `r(c + 12)` bytes, including a 4-byte bias and an 8-byte fixed-point multiplier per output. The optional wide path has zero rows when disabled. Add the four matrices and the tables to reproduce the tensor bytes in the manifest for one model.

For ternary estimates only, replace c by `ceil(c / g)` for g of 3, 4 or 5 weights per byte. Row alignment wastes at most `g - 1` weight slots per row. The bucket and vote tables and row metadata stay unchanged. Five is an experimental storage bound (#133). These counts exclude native lookup tables, packaging, bank padding, feature vocabulary, code and art. They give neither native parity nor a cartridge fit guarantee.

### 5.3 KV cache and maximum context

KV bytes per position = 2 (K and V) x layers x (KV heads x head size) x 1 byte, int8 cache. The budget is 128 KiB WRAM minus a 16 KiB reserve = 112 KiB, plus an optional 32 KiB cartridge SRAM.

| Checkpoint | KV bytes per position | Max context, WRAM (112 KiB) | Max context, WRAM + 32 KiB SRAM | Trained context |
| --- | ---: | ---: | ---: | ---: |
| `stories260K` | 320 | 358 | 460 | 512 |
| `stories15M` | 3,456 | 33 | 42 | 256 |
| `stories42M` | 8,192 | 14 | 18 | 1,024 |
| `stories110M` | 18,432 | 6 | 8 | 1,024 |

Using `Tokens4NES`'s 340 bytes per position for `stories260K` instead gives 337 and 433.

### 5.4 Speed by platform

Formula, as in section 4: `seconds per token = MACs(t) x clocks per MAC x (1 + overhead) / 21,477,273`. The stock columns show the 5% assumption and Tokens4NES's 15%. SlowROM and FastROM clocks per MAC are the reported tuned PPU-multiplier figures (220.5 and 179.2, [research.md](research.md) section 3, [reported] by elya-snes). SA-1 has no reported per-MAC figure; 12 and 24 SA-1 cycles per MAC are assumed, and the SA-1 cycle is 1 / 10.74 MHz. Those two columns are the SA-1's own multiply-sum, not an S-CPU FastROM kernel, and they do not apply the 5% or the 15% overhead. Position 50 for every row. int4 and ternary change weight bytes, not the MAC count, and the unpacking cost of int4 or ternary is not included.

| Checkpoint | MACs per token | SlowROM 5% | SlowROM 15% | FastROM 5% | FastROM 15% | SA-1 12 cyc | SA-1 24 cyc |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `stories260K` | 291,968 | 3.15 | 3.45 | 2.56 | 2.80 | 0.33 | 0.65 |
| `stories15M` | 15,364,224 | 165.6 | 181.4 | 134.6 | 147.4 | 17.2 | 34.3 |
| `stories42M` | 42,098,688 | 453.8 | 497.0 | 368.8 | 403.9 | 47.0 | 94.1 |
| `stories110M` | 110,450,688 | 1,190.7 | 1,304.1 | 967.7 | 1,059.8 | 123.4 | 246.8 |

Worked example, `stories15M`, SlowROM, 5%: 15,364,224 x 220.5 x 1.05 / 21,477,273 = 165.6 s. The same inputs at 15%: 15,364,224 x 220.5 x 1.15 / 21,477,273 = 181.4 s. SA-1 at 12 cycles per MAC, with neither overhead: 15,364,224 x 12 / 10,740,000 = 17.2 s.

The SA-1 columns charge matrix arithmetic to the coprocessor. On the S-CPU, price ROM fetches for NMI, display code and DMA setup as SlowROM. The DMA transfer itself uses DMA timing. Nintendo specifies the S-CPU game-pak ROM rate as 2.68 MHz on this board, including when the S-CPU is the only ROM reader. SnesLab reports additional behavior with high-speed reads enabled. The estimates use the documented board profile. [SNES Development Manual, Book II, SA-1 section 2.2.1, printed page 1-2-3](https://www.backoldgaming.com/data/medias/files/documents/book2.pdf#page=15), [SnesLab hardware notes](https://sneslab.net/wiki/SA-1_Hardware_Behavior).

### 5.5 Quality cost of lower-bit quantization

- **int8 (`stories260K`)**: `Tokens4NES` measured held-out perplexity 5.707 for int8 against 5.721 for float ([source] [Tokens4NES harness-and-evals](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/harness-and-evals.md) section 1). That is the baseline's format.
- **int4**: for small models, [SLMQuant (arXiv 2511.13023)](https://arxiv.org/abs/2511.13023) reports 8-bit quantization nearly lossless and 4-bit weight quantization with a sharp degradation on SmolLM-135M and Qwen2.5-0.5B ([source] paper, section 4.1). Those models are 9 to 33 times larger than 15M. No published int4 quality number was found for the llama2.c stories family or for models of a few million parameters. **[unverified]**
- **Ternary**: [BitNet b1.58 (arXiv 2402.17764)](https://arxiv.org/abs/2402.17764) reports ternary-weight models trained from scratch that trail FP16 LLaMA at 700M (perplexity 12.87 against 12.33) and 1.3B (11.29 against 11.25) and match at 3B (9.91 against 10.04) ([source] paper, Table 1). That is trained-from-scratch ternary on much larger models, not post-training ternarization of an open checkpoint, which PRINCIPLES lists as a non-goal. Its cost for `stories260K` is **[unverified]**.
- **Ternary on the SNES, speed**: elya-snes reports ternary about 2x cheaper per MAC than int8 on the SNES ([reported], [research.md](research.md) section 3).

### 5.6 Conclusion

Only `stories260K` fits ROM, WRAM, context and speed at once, in int8, with context up to about 256 planned. `stories15M` fits ROM only at ternary and only by size, holds at most 33 to 42 positions, and takes minutes per token on the stock console (about 135 to 166 s at the 5% assumption, about 147 to 181 s at 15%) and 17 to 34 s on the SA-1 multiply-sum estimate, which carries neither overhead. `stories42M` and `stories110M` are out on every count. The choice is recorded in [decisions.md](decisions.md), D4 and D10. Issues #21 and #23 propose other checkpoints. Their tables are not reproduced here, and they do not change this conclusion (D18).

## Compact projection probe

The optional `projection` command verifies the checkpoint hashes, converts canonical-v1 tables in a private temporary directory and runs the integer forward pass at BOS (ID 1, position 0). It captures the layer-zero RMS-normalized input to Wq and the quantized post-SwiGLU input to W2. The ROM stages each input once at WRAM $0700 and reads signed, unpadded weights in row order from a single LoROM bank. This is a local diagnostic payload. The stock baseline still needs scales, the rest of the layers, a bank map and a tokenizer.

Wq uses 64 rows of width 64. W2 uses 64 rows of width 172. The payload is 15,340 bytes including both vectors. Each MAC adds the sign-extended textbook product. The low word is signed and overflow adjusts a separate signed high byte. The raw sum is high times 65,536 plus the signed low word. Even allowing -128 in both operands, the absolute sum is bounded by 1,048,576 or 2,818,048 respectively. The largest WRAM vector occupies 172 bytes. Both result windows together occupy 384 bytes. Rescaling and saturation are outside the measured operation.

| Local image at BOS | SHA-256 | T0 verification |
| --- | --- | --- |
| SlowROM | `18d82c50a30ee5167fae91a0f9f015ea41c7dbcdfd7512d72aecf253328cc5d0` | 128 raw sums matched Rust, mesen-s and snes9x |
| FastROM | `c746ebd921d15f4eca6b746d2633c91460440fbed02b2f53b98f3037140868a6` | 128 raw sums matched Rust, mesen-s and snes9x |

Run `projection --emu` with the pinned inputs. The local core revisions were mesen-s 1768b4fc83fa and snes9x fae2fea08f74. The model-free regression instead fills every row with products large enough to overflow the low word in either direction and corrupts a W2 result high byte as a negative control. No duration or token parity follows from these raw sums.

### Full projection intervals in emulation

`projection --timing` brackets each complete matrix with H/V, STAT78 and a VBlank NMI count in a separate NTSC non-interlaced forced-blank image. This includes staging the input and storing every result. The handler acknowledges NMI and increments its counter. Each capture retries if interrupted, and the decoder rejects field disagreement, an impossible frame count, a reversed interval, PAL and ambiguous boundary scanlines. Host tests cover a two-frame interval whose H/V endpoints are identical. The total NMI count must also agree within one with the number of libretro frames run since reset. The independent cores can begin a scanline at different dots.

| T0 exact, all 128 raw sums | Timed image SHA-256 | Wq scanline boundaries crossed, mesen-s / snes9x | W2 scanline boundaries crossed, mesen-s / snes9x |
| --- | --- | --- | --- |
| SlowROM | `b81b4bd5f88f0ccb5f8f56409b72c56cd493e97d1809debf4b3a9bc4b84171e4` | 1427 / 1427 | 3765 / 3765 |
| FastROM | `6e7a9359c1a8f62f224338ffbbc792bc0814041db36fe80908b1e887fce2f4d2` | 1173 / 1173 | 3097 / 3098 |

The command prints each core's raw coordinates. A reset-phase capture hit line 0, and a 400-count delay placed a capture on line 225. Both failed the boundary check. The table uses a 620-count delay before the first mark. These counts describe this compact textbook kernel at BOS under forced blank. Whole-token latency, display work and controller response require separate measurements.

### Same projections with three multiply forms

The compact chain computes a correction once for each WRAM input. Prime M7B with the last activation byte, write zero as each weight and accumulate the negative of the resulting middle products. Each true row begins with this correction and the same cyclic seed. The correction magnitude is at most 172 times 128 = 22,016, within signed 16 bits. The full row uses the existing signed high-byte overflow correction. The word form reads (zero, weight) words through $211A/$211B and (activation, zero) through $211C/$211D. It expands only the active input in WRAM. W2 uses 344 bytes of input scratch for this candidate and 172 for the other two.

| T0 exact on both emulators, scanline boundaries | SlowROM Wq | SlowROM W2 | FastROM Wq | FastROM W2 |
| --- | ---: | ---: | ---: | ---: |
| Textbook | 1427 | 3765 | 1173 to 1174 | 3097 to 3098 |
| Word with zero latch | 1392 to 1393 | 3698 to 3699 | 1163 to 1164 | 3089 to 3090 |
| Compact chain with correction | 1235 | 3266 | 1022 | 2701 to 2702 |

Run `projection --timing --kernel FORM --phase N` for each of `textbook`, `word`, `chain` and each reset delay 620, 1600, 3000. The ranges preserve both cores and all three starts. All 36 core runs returned all 128 BOS sums exactly. For a fixed delay and speed each kernel starts from the same H/V coordinates on a given core. W2 starts after Wq and consequently has different start coordinates across forms. The ROM digest and each individual H/V coordinate print with the run.

At these inputs the compact chain crosses fewer scanlines and keeps one byte per weight. The word form would use 518,656 bytes for the entire checkpoint's weights before scales, tables, code or graphics. These results support testing compact rows for the first token. Direct-page placement, bank transitions, other inputs and timing while a player interacts still need separate evidence.

For #28, `layout` packs and reads back 288,067 canonical bytes in memory. The 512 KiB candidate reserves all of bank 00 and uses nine data banks. Matrix and scale ranges, header reservation and space for the presentation are listed in [the architecture map](architecture.md#2-rom-allocation-512-kib-lorom-16-x-32-kib-banks).

### Executing from the compact bank map

`projection --banked --kernel chain --timing` places the entire canonical payload in the 512 KiB candidate and links the instrumented code in bank 00. It reads all 4,096 Wq weights starting at $03:D600 and all 11,008 W2 weights at $03:AB00. FastROM executes in bank $80 and reads the same ranges through $83. The host trace checks every weight read in order against that mapping. Each matrix restores DBR to the code bank on return. The linker inputs assert that the entire matrix fits its window. The scale blocks are present but this probe returns raw sums.

At the 620-count start, T0 passed all 128 raw sums on mesen-s and snes9x in both mappings. The SlowROM image SHA-256 is `67a419218831f1fb853f2e902d7296ddd3a42de1d5f398e382aed742f2cc30ac`; the FastROM image SHA-256 is `8ab1064705590cc4ec8a64f68ad7c71bb283f62f62d24a758b197702da79c3fb`. No image or checkpoint is distributed.

### Scaled checkpoint projections

`projection --scaled --kernel chain --position P --emu` also reads the canonical Wq and W2 scales from banks 03 and 05 (83 and 85 in FastROM). The host supplies the input bytes and input scale captured from the integer forward pass. The cartridge calculates each combined mantissa with the PPU multiplier, multiplies the raw magnitude with a 32-bit shift-and-add, rounds on the magnitude and counts each i16 clamp. With width at most 172, the raw magnitude is at most 2,818,048; multiplying by a combined mantissa of at most 254 fits an unsigned 32-bit work pair. Right shift 32 uses the top discarded bit for rounding. A larger shift yields zero. A left shift that would exceed the signed output limit takes the clamp path.

The host first consumes the fixed prompt "Once upon a time" and then greedily generates through the requested position. At positions 0, 50 and 255 (input IDs 1, 282 and 338), both stock mappings returned the same 128 raw sums, 128 scaled outputs and saturation count as the integer reference on mesen-s and snes9x. The Wq output is before RoPE. The W2 output is before the residual add. These are T0 projection receipts. The previous token history, normalization and gated W2 input still come from Rust. The full-layer T1 gate remains open.

### Full-vocabulary cartridge tokenizer

The standalone SlowROM encoder starts from the tokenizer semantics in
[Tokens4NES](https://github.com/pueo-labs/Tokens4NES/blob/main/src/kernels/tokenizer.inc).
The Rust builder verifies the pinned tokenizer digest and writes ASCII and
Unicode scalar lookup tables plus a sparse adjacency list for all 512 IDs.
Each of the 165 pinned merge edges occupies six bytes (right ID, result ID,
score rank). Offsets are byte offsets and each list is sorted by right ID.
Positive integer ranks preserve score order and ties. Zero means no merge.
The cartridge chooses the earliest highest-ranked pair on every pass.
The highest ID wins duplicate vocabulary lookups. Unknown UTF-8 scalars
use byte fallback, one ID per byte. BOS and EOS are optional.

A 252-byte prompt plus prefix, BOS and EOS fits 255 16-bit IDs at
`$0400..$05FD`. Each merge shortens the live array by one ID.
The cartridge sets a fault before reading an oversized prompt. Host input
is embedded in the diagnostic ROM. The playable keyboard passes its composed ASCII directly to the cartridge encoder.
On the pinned vocabulary, the Rust 65816 core, Mesen-S and Snes9x agreed
on all 16 IDs for `Once upon a time, café ` followed by U+1F989 with BOS and EOS, and on
255 IDs for 63 four-byte fallback scalars. CI uses a synthetic 512-piece
fixture covering ties, duplicate IDs, UTF-8 fallback and BOS/EOS.

### Rounded attention weights and accumulator width

Issue #48 has two assembled regression rows in the attention diagnostic.
With scores 0 and 768, probabilities are 0 and 255. Value mantissas 128 and
130 with exponents 10 and 11 still select minimum exponent 10. A value of 1
in the second position produces 130 in Q11. Removing the first position from
exponent selection would produce 129.

With score 0 followed by 255 copies of -354, the converter LUT returns
weights 65,535 and 260. Rounded probabilities are 127 followed by 255 ones.
At value mantissa 255, exponent 12 and signed value 127, a lane accumulates
48,514 before shifting to 24,257. A signed 16-bit accumulator loses this
legal result. The diagnostic checks the unshifted accumulator as well as all
eight output lanes. A host regression checks all 2,097,152 combinations of
byte probability, byte mantissa and alignment gap 0 through 31 against
unsigned quotient and remainder rounding. Gaps of at least nine always yield
zero. The cartridge uses the exact probability and gap cutoffs. The checkpoint and
visible replay measurements appear below under the attention mass study.

### Direct page with a visible Mode 1 backdrop

On the compact chain diagnostic, `--direct-page wram` sets D to zero and
uses direct-page operands for the low accumulator, correction and row-offset
bytes. The PPU ports then use absolute addresses. The default
`--direct-page ppu` sets D to $2100 and reverses those choices. Both use
the same indexed activation copy at $0700, bank reads, row order and
counter-only VBlank handler. This compares the addressing variants in the
counted loop. A different loop that moves the indexed activation is a
separate experiment.

The `--display` timing option enables Mode 1 with an original blue backdrop.
The independent emulator check requires the full 256 by 224 active picture
to retain that color. At positions 0, 50 and 255 and start delays 620, 1600
and 3000, every raw and scaled row and the saturation count matched the
integer reference in both stock mappings on Mesen-S and Snes9x.
The ranges below are **emulator scanline boundaries crossed per full matrix**
across those inputs, phases and cores. T0 projection parity passed. The
timed region includes activation setup and raw multiplication. Scaling is
verified separately after the second closing latch.

| Direct page | SlowROM Wq | SlowROM W2 | FastROM Wq | FastROM W2 |
| --- | ---: | ---: | ---: | ---: |
| WRAM $0000 | 1258 to 1260 | 3332 to 3333 | 1038 to 1040 | 2751 to 2752 |
| PPU $2100 | 1234 to 1236 | 3266 to 3267 | 1021 to 1023 | 2702 to 2703 |

The PPU direct page leads in every paired case here. The visible screen is
static. The following experiment includes call-site restoration.

### Preserving caller registers across the matrix

Add `--caller-state` to `projection --timing --display --kernel chain --scaled`.
The caller starts each Wq or W2 call with D=$0200 and DBR=$81. Each
subroutine saves both registers, selects the matrix direct page and code
bank, copies the activation vector, selects the packed weight bank, runs
64 rows and restores both registers. The H/V samples bracket JSR through
RTS. Rust verifies each returned D and DBR outside the timed intervals.
The visible Mode 1 backdrop and counter-only VBlank handler remain active.

For each direct page use `--direct-page ppu` or `--direct-page wram` and
run these four `--position` / `--phase` pairs: 0 / 620, 0 / 1600,
50 / 1600 and 255 / 3000. T0 projection parity passed for every pair on
Mesen-S and Snes9x in both stock mappings. The reference checks all 128
raw sums, 128 rescaled outputs, 64 embedding words and saturation counts.
The table gives the paired reduction in emulated scanline boundaries when
using the PPU direct page, including register setup and return.

| Matrix | SlowROM boundaries saved | FastROM boundaries saved |
| --- | ---: | ---: |
| Wq, 64 rows of 64 | 23 to 24 | 17 to 18 |
| W2, 64 rows of 172 | 65 to 67 | 49 to 50 |

At position 0, phase 620, the FastROM hashes are
`b4c85b91a62c6af984a3f3898cd264849f484112cffab90ba84f1bae3207516f`
(PPU) and `890060d5d62be722eccd8c66267292e4fd5bb02e156da5282401c532ba24a573`
(WRAM). The interval ends before scaling. Controller service, queued
uploads and full token latency under these caller conditions remain open
in [#22](https://github.com/pueo-labs/tokens4snes/issues/22) and
[#29](https://github.com/pueo-labs/tokens4snes/issues/29).

### Loading a token embedding

The banked projection diagnostic also takes a 16-bit token ID and loads
its 64 signed embedding bytes and its mantissa/exponent pair directly from
the compact image. The PPU multiplies a signed weight by an unsigned row
mantissa. Its product fits signed 16 bits (minimum -32,640, maximum 32,385).
The existing magnitude-rounding routine shifts by the row exponent minus 11
and clamps to a signed Q11 word. Embedding clamps have a separate counter.

On the pinned checkpoint at positions 0, 50 and 255 (IDs 1, 282 and 338),
Mesen-S, Snes9x and the Rust core agreed with the integer forward pass on
all 64 words and the counter in each stock mapping. A synthetic ID 511
ends at the last byte in the embedding bank, produces both clamp signs and
checks all 66 ROM read addresses. This stage runs separately from the two
timed projections. The host still supplies their normalized inputs.

### Token-driven layer-zero query

The `--from-token` projection starts with the token ID, reads its embedding,
and applies the 64 layer-zero attention gains. Its ROM omits the host's
normalized query input. It reads the square, reciprocal-square-root and
requantization tables from the packed data bank. The maximum sum of squares
is 64 times 127 squared, or 1,032,256. A 32-bit pair holds the unsigned sum
and signed products are rounded on their magnitude. Gains and intermediate
Q11 words are signed. A zero input or zero-gain row produces 64 zero bytes
and a zero scale pair. Scratch includes 128 bytes of intermediate words,
64 bytes of normalized input and a separate saturation counter.

At positions 0, 50 and 255, both stock mappings on Mesen-S and Snes9x
matched Rust on the embedding, every normalized activation, its mantissa and
exponent, and the raw and rescaled query. CI also exercises zero, sparse
and saturating inputs with signed gains. The W2 comparison still uses a
host-supplied intermediate. In this mode the first timing span includes
embedding and normalization before Wq.


The token-driven path reuses the normalized 64-byte activation and its
runtime scale for 32 key rows and 32 value rows. Each row consumes 64 signed
bytes from its packed bank. Keys rescale to Q9 and values to Q11. The three
checkpoint positions above match the Rust forward pass on all 64 additional
outputs and the combined K/V saturation count on both stock mappings in
Mesen-S and Snes9x. Bank tracing checks every K/V weight and scale address.

The same cartridge now rotates each query and key pair with the position's
canonical signed Q14 cosine and sine. It keeps both signed products through
addition or subtraction and rounds once. Each product magnitude is at most
32,768 times 16,384, and the two-term sum fits signed 32 bits. Rotation has
its own saturation counter. The shared word quantizer then produces 64 query
bytes and their scale pair, 32 key bytes and their scale pair, and 32 value
bytes and their scale pair. The latter two are the 68-byte layer record.
The diagnostic compares all bytes with the reference's cache serialization
at positions 0, 50 and 255. It materializes the current record in scratch;
later positions still need a history of records to evaluate attention.

At position zero the causal softmax has one entry with probability 255.
Its value multiplier is the rounded product of 255 and the V mantissa,
divided by 256. Each pair of eight-lane query heads shares one value head.
The cartridge expands the 32 packed value bytes to 64 Q11 lanes, quantizes
them, computes the 64 Wo outputs from banked weights and adds the embedding
with signed saturation. The three 64-word arrays and their individual
saturation counts match Rust on Mesen-S and Snes9x in both stock mappings.
Later positions need the preceding value and key records.

At BOS the cartridge now uses that residual as the input to the feed-forward
RMSNorm. It reads both 172-row matrices, computes the sigmoid table index
from the peak absolute W1 result, rounds the SiLU product at Q8 and the
signed gate product at Q11, then requantizes all 172 lanes. W2 consumes
those cartridge bytes and their scale. Its 64 outputs are added to the
attention residual with signed saturation. The gate product uses at most
32,768 squared in magnitude. The 516-byte raw row scratch is reused
between W1 and W3. The layer trace fits below the end of the low WRAM mirror.

The position-zero `--from-token` ROM omits both host activation vectors.
Both stock mappings match Rust on the complete layer-zero residual in
Mesen-S and Snes9x. CI runs a nonzero synthetic checkpoint through the same
path and rejects a changed final word. At positions above zero this
diagnostic still checks the current Q/K/V record with a separate W2 probe.


### First greedy token

The `first-token --emu` diagnostic takes BOS ID 1 at position zero. All five
layers run on the stock 5A22 using their own packed weights, row scales and
Q11 normalization gains. Four layer-specialized copies of the assembly occupy
otherwise unused 32 KiB LoROM banks $0A through $0D. Each layer carries its
64-word residual forward in WRAM and stores its first 68-byte KV record in its persistent 256-slot block.
The five block bases are $7E:4000, $7E:8400, $7F:0000, $7F:4400 and
$7F:8800. Every 17,408-byte block fits in one bank. Final RMSNorm feeds the shared embedding matrix. Its
512 width-64 dots fit signed 24 bits (absolute bound 64 * 128 * 128), and the
classifier rescales to signed Q9. A strict signed maximum keeps the first ID
on ties. No host activation enters the cartridge.

Mesen-S and Snes9x matched all 340 cache bytes, all 512 logits and greedy ID
403 against the integer reference on both mappings. This checks the first
position only. The local SlowROM SHA-256 was
`313f5d6252d66a33fc4cc565c87e37b0ea721367112e9192d9542ab28ca02229`
and FastROM was
`13f5dcafbff3e069f6ca1126586b12fd00aa871d8a598ff10a703f728d2e0df6`.

### Five-action classifier

For a first-token decision from a fixed five-action vocabulary, raw logits
give both the rank and the top-two gap. The softmax denominator cancels in
a difference of log probabilities at the same position. The compact ROM
copies five exact classifier rows into the final code bank (320 weight bytes,
10 scale bytes). The classifier executes 320 MACs instead of 32,768. This
count applies to the classifier alone. All five transformer layers still run.
Full-phrase scoring across positions needs the normalization at each position.

At BOS, `first-token --tools-only --emu` and the full classifier chose HOLD
with a 305-unit Q9 gap, above the 256-unit first-token threshold. The signed
16-bit logits are ordered by flipping the sign bit. Their difference fits
an unsigned word up to 65,535. Equal top scores produce a zero gap and
request phrase scoring. Mesen-S and Snes9x matched Rust for both mappings
on the five scores, action index, gap, routing flag and cache. This checks
proposal ranking. A scene observation and action execution remain open.

### Checkpoint attention cache replay

The cartridge walks 68-byte layer-zero KV slots beginning at $7E:4000.
Eight query heads use four KV heads, with query heads 2j and 2j+1 sharing
the eight lanes at offset 8j. The 256th slot ends at $7E:83FF. The replay
loads a real packed query and previous records from a host fixture, then
computes QK scores, the 8-bit softmax and the Q11 value mix on the 65816.
The longest walk stages 2,048 value bytes and 512 value scale bytes.
At positions 1, 50 and 255 on the Once upon a time trajectory, all 192
output words matched the complete integer forward pass on Mesen-S and
Snes9x. CI also checks the final slot with four distinct KV heads.

### Resident greedy sequence

The sequence image computes each 68-byte KV slot, writes it at layer base
plus 68 times the current position, and reads the preceding slots in place.
The scalar replay and the live path share the QK, softmax and value-mix
routines. The live path uses long indexed WRAM reads with the layer's fixed
bank. It preserves 66 packed query bytes and 128 embedding bytes while
attention reuses low WRAM. The first position retains the single-key shortcut.
The classifier supplies the next token after the supplied prompt ends.

The diagnostic supports 2 through 16 total positions. A fully populated
16-position run writes 5,440 cache bytes across the five resident blocks.
The host checks each greedy prediction, the five-way action winner, margin
and routing flag at every position, and all final logits. Prompts are
tokenized on the host for this diagnostic. Full-phrase scoring and interactive
input remain separate milestones. The head and layer counters let the Rust
runner enforce its instruction limit between bounded units of work.

The verification image stores 128 bytes of residuals per layer and position
in the 14 KiB gap following the second KV block. Its 16-position trace uses
10,240 bytes at $7E:C800 through $7E:EFFF. Tool decisions and per-position
token CRCs occupy separate windows in the first 16 KiB of WRAM. Trace
writes are part of this diagnostic image. [Five-prompt results](verification.md#sixteen-position-layer-and-token-receipts).

### Three-product rotary study and the BOS identity

`rope-study` reads all 512 positions and four coefficient pairs from the emitted Q14 tables. It crosses eleven directed values for each signed input, including both endpoints, zero and half-scale values. With opposite signs, the common product is `c*(a+b)`; with matching signs it is `c*(a-b)`. The selected operand always fits i16. The largest emitted absolute coefficient sum or difference is 23,171. Each raw result is bounded by `32768*23171 = 759267328`, so the additions and subtractions that produce the final signed result fit i32. Rounding occurs once per output.

All 247,808 directed pairs matched the four-product i64 oracle before rounding. They included 41,948 half-way outputs and 62,903 outputs requiring saturation. An unconditional wrapping subtraction gave 61,440 mismatches. These are host arithmetic receipts for #47. The original stock nonzero-position kernel used four products. The current 65816 implementation uses the sign-aware three-product form. At position zero all four emitted cosine/sine pairs are exactly `(16384, 0)`. The cartridge copies Q and K unchanged at this position and records zero rotary saturation.

For each nonzero position and layer, the cartridge computes four coefficient sums and four differences once and reuses them across Q and K heads. The common product, two selected coefficients, input sign test and coefficient cache use 26 WRAM bytes at $0EC2 through $0EDB during rotation. Products and their combinations stay signed 32-bit until the existing Q14 rounding and saturation. Across all five layers this removes 240 software 16-by-16 products per nonzero position. The ROM has no additional coefficient table.

At checkpoint positions 50 and 255 the Rust CPU, Mesen-S and Snes9x checked 96 rotated Q/K words, saturation counts and packed records on both stock mappings against the four-product integer oracle. In the live radio replay with pad, beam and SPC700 audio running, the four-product SlowROM reached its eight-token T1/T2 result at frame 6030. The three-product SlowROM reached the same result at frame 6003 with CRC F8AC. This measures the full replay. The fraction of time spent in rotation alone was not measured. [Live radio checks](verification.md#midnight-signal-receiver-audio-under-inference).

The player-paced cartridge skips final RMSNorm and the 512-row classifier before the last teacher-forced prompt position. Each skipped position still executes the five transformer layers and writes all 340 KV bytes. Its greedy ID and three tool trace words are set to $FFFF. The independent checks require those sentinels and compare every subsequently generated decision with the full Rust oracle. AS and QQ each skip three classifiers, removing 98,304 classifier MACs per turn. With the position-zero shortcut already in place, T1/T2-matched Start-to-first-fragment counts on AS fell from 2497 to 2329 SlowROM frames and from 2083 to 1943 FastROM frames. Both Mesen-S and Snes9x agreed. These are whole emulator turn observations with the same input and display.

### Attention probability mass at full context

Run `mass-study --prompt "Lily had a"` with the pinned stock inputs. Each
mode follows the same 256 input IDs, with float-greedy continuation after
the supplied prompt. The nearest-byte control checks every output logit
and the complete packed cache against the ordinary integer forward path.

| Prompt | Stock float top-1 matches | Exact-mass byte matches | Wider probability matches |
| --- | ---: | ---: | ---: |
| Once upon a time | 248 | 247 | 249 |
| One day a little | 243 | 246 | 245 |
| Lily had a | 249 | 246 | 249 |
| Tim went to the | 244 | 236 | 244 |
| Empty | 248 | 247 | 249 |

Each denominator is 256. The empty prompt follows the same trajectory as
the first row. These are checkpoint arithmetic comparisons on repeated or
related histories. A generalization or story-quality claim would require
independent held-out material.

The exact-mass control assigns floor weights and gives remaining units to
the largest remainders, breaking ties in favor of the earlier position.
For 256 equal keys the last key receives zero. The wider control rounds to
a total scale of 65,280 and carries eight more fraction bits through the
value sum. With 256 rounded entries their sum is at most 65,408. V mantissas
are at most 255 and alignment can only reduce weights. Rounding each
aligned weight adds at most half a unit, so the absolute accumulator is
bounded by `128 * (65,408 + 128) = 8,388,608`. Use a signed 32-bit or
wider accumulator. The observed absolute maximum was 8,161,020.

Across these histories, stock integer mass error ranged from -25 to +17
counts. The largest deficit was on Lily at position 224, layer 4, head 4.
On Tim the exact-mass control lost eight float top-1 agreements. The
production cartridge keeps nearest-byte rounding. Both alternatives are
host experiments.

#### Drift in individual value-mix channels

The prompt replay compares the signed Q11 outputs of attention after rounding and saturation, immediately before quantization for the output projection. All modes receive identical token IDs. Each mode builds its own KV cache, so the differences include propagation from earlier layers and positions. Each row below compares 81,920 channel values per alternative (256 positions, five layers, eight heads and eight lanes). One count is 1/2048.

| Prompt | Changed channels, apportioned / wide | Mean absolute drift, apportioned / wide | Maximum absolute drift, apportioned / wide |
| --- | ---: | ---: | ---: |
| Once upon a time | 72,982 / 80,363 | 53.828 / 55.502 | 1,499 / 2,408 |
| One day a little | 73,045 / 80,489 | 54.817 / 57.419 | 1,572 / 1,388 |
| Lily had a | 73,344 / 80,364 | 52.742 / 57.387 | 1,513 / 1,842 |
| Tim went to the | 73,323 / 80,517 | 50.418 / 54.854 | 1,343 / 1,690 |

The largest wide drift, 2,408 counts, occurred at position 57, layer 2, head 0, lane 1. Across all four histories, 2 of 40,800 multi-key stock rows had a maximum minus minimum score of at most one Q6 count. In 4,623 rows at least one probability reached 230/255. All four runs used the full causal prefix. The observed V exponents ranged from 13 to 16, every visited V mantissa was nonzero, and all modes completed with zero residual saturations. The uniform 170/171-key cliff remains a synthetic arithmetic witness.

The pinned-checkpoint regression freezes the “Once upon a time” trace at SHA-256 `942f758038d01f9dd16c4dac3afe9a008a161fe74e25b3e110657327be7a7d27`. In causal position, layer and head order it hashes Q6 scores and nearest probability bytes, then each layer's Q11 mix and final residual vector and its two cumulative clamp counters. The 256 selected token IDs follow. Words and counters use little-endian encoding. The command also compares the nearest logits and complete packed KV cache with the ordinary stock forward pass. In three release runs on an AMD Ryzen 7 7840U, instrumented host elapsed times over these 256 positions were 83 to 89 ms for nearest (256/256 stock decisions), 101 to 105 ms for apportioned (247/256) and 80 to 81 ms for wide (245/256). Only nearest records the score/probability hash and per-key counters, so these times describe the instrumented runs. Both alternatives have distinct arithmetic and no stock T0 through T2 parity claim.

#### Held-out effect of probability rounding

Run `mass-study --corpus test/corpus/tinystories-validation.txt` with the
[shared validation fixture](https://github.com/pueo-labs/Tokens4NES/blob/main/test/corpus/tinystories-validation.txt)
at the supplied path and the pinned stock inputs. The loader verifies fixture
SHA256 `8be04e94de0435810c751e86ab8fe9e1566144da600446a3383316bfb57796ab`.
Of the 300 excerpts, 296 fit in full. Each arithmetic mode received the
same 65,241 teacher-forced targets covering 139,756 UTF-8 bytes, with a
fresh cache and BOS for each excerpt and no EOS target.

| Host integer mode | Bits per byte | Float top-one matches | Excerpts beating stock loss | Peak absolute AV sum |
| --- | ---: | ---: | ---: | ---: |
| Nearest byte, shipped | 0.82118727 | 62,290 | Reference | 32,004 |
| Exact-mass byte | 0.82060785 | 62,282 | 158 of 296 | 32,258 |
| Wider probability | 0.82041529 | 62,498 | 164 of 296 | 8,247,976 |

The wider mode reduced average loss by 0.000772 bits per byte and matched
208 additional float decisions. Its observed peak fits the wider bound
above. Exact-mass rounding improved average loss slightly while losing
eight float agreements. The corpus measures next-token prediction. A separate paired recall test
below measures responses to changing a fact. Stock cartridges retain
nearest-byte rounding.

Run `mass-study --facts` for the four public lamp, key, boat and bell
pairs. Repeat the same neutral sentence zero, ten or twenty times between
the fact and question, then score the correct and foil completions using
mean log probability through EOS. The three prompt ranges were 14 to 21,
124 to 131 and 234 to 241 positions. Every arithmetic mode scored **0/4
pairs at every distance**. Nearest and apportioned each got four of eight
individual sides right at each distance. Wide got three, four and four.
Changing which fact the player supplied never reliably selected both
matching answers in any pair. The loss gain on prose gives no evidence
of better clue retention on this small fixture. In this first test the filler is repetitive and the fact always appears first. [Research on evidence
placement in language-model contexts](https://aclanthology.org/2024.tacl-1.9/)

The same command also scores four pairs derived from the Notice Board and Midnight Signal: the lost kettle, the handle by the lamp, the three tape pulses and the voice from last winter. Each pair changes the relevant fact and exchanges the correct answer with its foil. The metric requires a positive signed margin on both sides. Moving the clue among 18 identical filler sentences held the total prompt length at 220 to 229 positions. [Paired prompts and replies](../test/dialogue/attention-clues.tsv)

| Clue placement | Prompt positions | Nearest pairs | Apportioned pairs | Wide pairs |
| --- | ---: | ---: | ---: | ---: |
| Direct question, no filler | 22 to 31 | 2/4 | 1/4 | 1/4 |
| Before all 18 sentences | 220 to 229 | 0/4 | 0/4 | 0/4 |
| Between two groups of nine | 220 to 229 | 1/4 | 1/4 | 1/4 |
| After all 18 sentences | 220 to 229 | 1/4 | 1/4 | 1/4 |

Only the handle passed both sides in the middle and late positions. Stock also passed the season question in the short context. Neither alternative improved clue retention here. The authored games continue to resolve these clues through their own logic. This result supports retaining stock arithmetic. Native execution cost and controller response for either alternative remain unmeasured because neither has a cartridge kernel. The prompt command's host wall time includes instrumentation and is unsuitable for estimating a cartridge wait.

The cartridge computes the softmax numerator as
`(w << 8) - w + floor(Z/2)` in two words. For at most 256 keys,
`w <= 65535`, `Z <= 16776960`, and the numerator is at most
25,099,905. An unsigned comparison skips the division exactly when the
rounded byte would be zero, including odd denominators. Every LUT weight
still contributes to Z. All nonzero V mantissas still participate in the
minimum-exponent reduction. Once that minimum is known, a byte probability
times a byte mantissa is at most 65,025, below the 65,536 needed to round
up at exponent gap 9. Larger gaps also contribute exactly zero.

In the 35-position FastROM Lily DMA replay, T1/T2 matched on Mesen-S and
Snes9x with the same 32 IDs, CRC 2162 and 11,900 KV bytes. The two cores
agreed on 24,216 emulator frames for the previous kernel and 22,732 for
the exact cutoff. The optimized ROM digest is
`bef4563e270b57ccaea1d8d9e62853c31dae542d2f7e588e1287c786f839c21c`.
This measures the entire fixed-scene run through the last decision.

On five 256-position float-greedy histories, `mass-study` counts the first
applicable rejection for each stock value-mix term. The prompts were
"Once upon a time", "One day, a little", "Lily had a", "Tim went to the",
and "There was a big". Instrumented and ordinary Rust produced identical
Q9 logits at every position and identical final KV bytes in all five runs.

| Layer | Zero probability | Zero mantissa | Gap at least 9 after the first two checks | Rounded to zero below gap 9 | Contributing terms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0 | 1,053,999 | 0 | 0 | 58,507 | 203,334 |
| 1 | 1,188,912 | 0 | 0 | 28,218 | 98,710 |
| 2 | 1,059,436 | 0 | 0 | 88,666 | 167,738 |
| 3 | 1,126,815 | 0 | 0 | 63,833 | 125,192 |
| 4 | 907,306 | 0 | 0 | 132,716 | 275,818 |

The gap check alone eliminated no additional terms on these trajectories.
The zero-probability branch skipped division for 5,336,468 terms. Consequently
the combined native frame measurement above cannot be credited to the gap
check. These counts describe the arithmetic, independent of the cartridge's
physical KV layout or the number of bus reads it performs.

### Isolating the two exact cutoffs

Run `attention-replay --cutoffs <mode> --emu` for each row. These are host bus-model clocks summed over eight separate SlowROM layer-zero head diagnostics including initialization. All four modes reproduced all 64 Q11 outputs and the original cache records at each position in the Rust 65816 core, Mesen-S and Snes9x (kernel parity). Each used the same pinned stock integer-greedy history from "Once upon a time". Emulator execution confirmed the outputs. The clocks in this table come from the Rust bus model.

| Mode | Position 1 | Position 50 | Position 255 |
| --- | ---: | ---: | ---: |
| Neither | 3270424 | 48146816 | 181184800 |
| Exponent gap only | 3270424 | 48146816 | 181184800 |
| Zero probability only | 3271576 | 42486608 | 135915296 |
| Both | 3271576 | 42486608 | 135915296 |

At two keys the probability test costs 1152 model clocks across eight heads. At 256 keys it saves 45269504. Lowering the gap cutoff from 16 to 9 changes none of these counts. Both gap variants still perform the same immediate comparison. Other layers and prompts may take different branches. The game keeps both exact cutoffs.

The complete FastROM Cape Orion receiver gave the same eight T1/T2 IDs (CRC F8AC) in four Snes9x replays, including a repeat while playing the flash challenge. With both cutoffs or probability alone, the first piece, first complete word followed by a space, and final replay frame were 648, 2457 and 5011. With the gap cutoff alone or neither, the same milestones were 649, 2478 and 5076. Mesen-S independently reproduced the same IDs, CRC and all three frame milestones for the both-enabled and both-disabled game images. These are frames counted from this scripted game boot. To reproduce the four builds, run `build --target midnight --model-on --fastrom --cutoffs <mode> --out <new.sfc>` with `both`, `probability`, `gap` or `neither`. Run `midnight-check --model-on --fastrom --cutoffs <mode> --core <core>` for the complete game replay using that same build. Omitting the option uses both cutoffs.

The packed-cache reads in `load_replay_slot` occur before either cutoff. For each visited slot and head the assembly reads eight K bytes, eight V bytes and four scale bytes. Consequently the cutoff changes arithmetic and downstream scratch accesses while these 20 packed-cache reads remain fixed. This is a source count for that routine only.

### Teacher-forced quality by retained context

The Rust host `eval --corpus <path>` accepts the pinned validation text
or its exact 300-excerpt fixture. It checks the resulting corpus hash,
scores each next token once from BOS without EOS, and excludes separators
from the 141,668-byte denominator. There are 66,296 scored positions.
An optional `--window` keeps the stated number of recent positions
including the current one. `--sinks 4` adds up to four nonoverlapping
leading keys. The host retains absolute RoPE positions across the entire
excerpt using the emitted 512-position table. This experiment measures
masking quality. Stock cartridge storage remains 256 positions.
[Validation source](https://huggingface.co/datasets/roneneldan/TinyStories/blob/f54c09fd23315a6f9c86f9dc80f725de7d8f9c64/TinyStories-valid.txt)
and [fixture extraction rule](https://github.com/pueo-labs/Tokens4NES/blob/main/test/corpus/README.md).

The following historical rows use double rounding. See the [single-round comparison](context-study.md) for the current model, 206 positions, fixed-budget four-sink controls and packed Qwen. For finite width W and S retained initial positions the upper bounds are `340 * (W + S)` and `544 * (W + S)` bytes. Overlapping positions are stored once. At 206+0 this gives 70,040 B and 112,064 B respectively before bank padding and scratch.

| Recent | Sinks | Float bits/byte | Integer bits/byte | Float winner ranks first in integer |
| ---: | ---: | ---: | ---: | ---: |
| full | 0 | 0.817696 | 0.823991 | 95.4537% |
| 64 | 0 | 0.840433 | 0.846534 | 95.3693% |
| 64 | 4 | 0.838830 | 0.844979 | 95.4869% |
| 112 | 0 | 0.822749 | 0.828695 | 95.4733% |
| 112 | 4 | 0.821819 | 0.828021 | 95.3798% |
| 144 | 0 | 0.819118 | 0.825220 | 95.4326% |
| 144 | 4 | 0.818834 | 0.824990 | 95.4537% |
| 256 | 0 | 0.817696 | 0.823985 | 95.4537% |
| 256 | 4 | 0.817696 | 0.823992 | 95.4552% |

The full excerpt table above records the historical legacy double-rounding baseline (`0.823991` int BPB, `3.357380/3.388832` float/integer PPL, `95.4537%` top-one, `99.9925%` top-five, mean KL `0.008589` nats, 4 residual saturations).

#### Float-to-cartridge stage ablation and single-rounding receipt (#94, #96)

Run `eval-ablation --corpus <TinyStories-valid.txt>` (and add `--stock-context` for the 296 complete excerpts within the 256-position cartridge limit). Every stage runs on identical excerpts, UTF-8 byte counts, and scored positions. Intervals use exact Wilson 95% bounds for top-1 agreement and a seeded paired 2,000-draw excerpt bootstrap (seed `0x534E4553`, provisional excerpt units) for BPB, paired BPB delta against float, and mean KL. All numbers below are [measured] on the host integer reference (`stories260K`, T1/T2 cartridge parity verified on Snes9x and Mesen-S for the final cartridge stage; no console speed claim).

| Stage (300 excerpts, 141,668 B, 66,296 pos) | BPB [95% CI] | Delta vs float [95% CI] | Top-1 vs float [Wilson 95% CI] | Mean KL nats [95% CI] | Clamps [res, norm, other] |
| --- | ---: | ---: | ---: | ---: | --- |
| `float` | 0.817696 [0.801276, 0.834640] | +0.000000 [+0.000000, +0.000000] | 66,296/66,296 (100.0000%) [99.9942%, 100.0000%] | 0.000000 [0.000000, 0.000000] | n/a |
| `int8-weights` | 0.818161 [0.801726, 0.835181] | +0.000465 [+0.000278, +0.000656] | 65,539/66,296 (98.8582%) [98.7744%, 98.9362%] | 0.000528 [0.000518, 0.000539] | n/a |
| `int8-acts-legacy` (double round) | 0.823991 [0.807375, 0.841162] | +0.006295 [+0.005623, +0.006967] | 63,282/66,296 (95.4537%) [95.2925%, 95.6097%] | 0.008589 [0.008404, 0.008779] | [4, 584, 0] |
| `int8-acts-single` (#94 single round) | 0.822662 [0.806145, 0.839855] | +0.004966 [+0.004356, +0.005577] | 63,648/66,296 (96.0058%) [95.8540%, 96.1522%] | 0.006405 [0.006272, 0.006537] | [4, 601, 0] |
| `cartridge-rule` (canonical + Acc24) | 0.822662 [0.806145, 0.839855] | +0.004966 [+0.004356, +0.005577] | 63,648/66,296 (96.0058%) [95.8540%, 96.1522%] | 0.006405 [0.006272, 0.006537] | [4, 601, 0] |

- **Accumulator width:** the static L1 partial-sum ceiling across `stories260K` is `1,052,068 <= 8,388,607` (signed 24-bit limit), the observed peak `|dot|` across all 66,296 positions is `200,578` (0 overflows), and `int8-acts-single` matches `cartridge-rule` with 0 logit differences.
- **Stock 256-position context (`--stock-context`, 296/300 excerpts, 139,756 B, 65,241 pos):** single-rounding lowers integer BPB from `0.821187 [0.803436, 0.839466]` (`+0.006281` vs float `0.814906`) to `0.819812 [0.802129, 0.838150]` (`+0.004906 [+0.004292, +0.005515]`), raises top-1 agreement from `95.4768% [95.3146%, 95.6336%]` to `96.0132% [95.8604%, 96.1607%]`, and cuts mean KL from `0.008544 [0.008358, 0.008737]` to `0.006375 [0.006246, 0.006509]` nats (`99.9939%` top-5, 4 residual saturations).
- **8-passage Eval 1 regression (`test/corpus/tokens4nes-eval1.txt`, 814 B, 394 pos):** float BPB `1.217928 [1.092728, 1.339337]` (PPL `5.720836`); legacy double-rounding gave integer BPB `1.216188` (PPL `5.706606`), top-1 `94.9239% [92.2899%, 96.6903%]`, mean KL `0.008199 [0.007059, 0.009381]`; single-rounding (#94) gives integer BPB `1.219852 [1.088621, 1.344678]` (PPL `5.736621`), top-1 `94.4162% [91.6908%, 96.2840%]`, top-5 `100.0000% [99.0344%, 100.0000%]`, and cuts mean KL to `0.005709 [0.004735, 0.006940]` nats.
- **256-position single-prompt `stress` check:** under single-rounding (#94), first-48 top-1 rose from `47/48` to `48/48` (early KL `0.002860 -> 0.003016`), last-48 top-1 rose from `45/48` to `46/48` (late KL `0.005221 -> 0.004523`), and max KL fell from `0.060738` to `0.050151`, with 0 residual saturations.
- These are host teacher-forcing receipts, separate from cartridge parity and player-rated writing quality. [Lineage comparison](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/harness-and-evals.md).

### Signed repetition penalty

For a repeated negative Q9 logit, the score is
`max(-32768, -floor(abs(logit) * 307 / 256))`. The unsigned intermediate
can reach 39,296. Saturate its magnitude at 32,768 before taking the
two's complement. Otherwise a strongly disfavored token can wrap to a
positive score. Both assembled sampler kernels use this bound. The
512-row greedy test includes a repeated -32,768 next to ordinary
negative alternatives.

### Comparing stock decoding strategies

`eval --samplers --corpus <TinyStories-valid.txt>` uses the first four
whitespace-delimited words of every fifteenth excerpt among the first
300. Each of the 20 prompts gets up to 96 generated tokens. Every
stochastic run starts at LFSR seed $1234. EOS stops a turn. Dictionary
membership and the add-one word trigram model use only validation records
from index 2,000 onward. The trigram model resets at story boundaries.
Distinct bigrams and repeated trigrams refer to generated token IDs and
are averaged over prompts. The sentence measure counts a capitalized
first letter and terminal punctuation, including an unfinished tail in
the denominator. The rubric averages one minus repeat rate, dictionary
coverage and that sentence measure. These proxies cannot judge whether
a line helps the player.

| Host strategy | Distinct bigrams | Repeated trigrams | Dictionary | Sentence measure | Word trigram PPL | Rubric |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Greedy | 0.7932 | 14.79% | 1.0000 | 0.8376 | 57.46 | 0.8966 |
| Greedy + DRY | 0.8711 | 5.96% | 1.0000 | 0.8362 | 71.76 | 0.9255 |
| Top 4, T 0.7 + repetition penalty | 0.9800 | 0.43% | 0.9989 | 0.7957 | 213.84 | 0.9301 |
| Top 4, T 1 | 0.9289 | 2.39% | 0.9990 | 0.8197 | 77.41 | 0.9316 |
| Min-P 0.08 + DRY | 0.9353 | 2.13% | 0.9990 | 0.8214 | 218.80 | 0.9330 |

All five generated 1,920 tokens. The CLI also prints the digest of the
generated ID stream with explicit turn delimiters. These prompts and word
metrics define this experiment. The exploratory scores in #24 have a
different basis. The results do not change the default cart sampler.

### Native greedy DRY

The optional terminal build and cold sequence scan the actual input ID
history, including the prompt. For each candidate ID, use the longest
prior nonoverlapping match to the current suffix. Lengths two through six
subtract 420, 840, 1,680, 3,360 or 6,720 Q9 units. Longer matches use the
six-token penalty. Clamp at -32,768 and retain the lowest ID on a tie.
The unmodified 512 signed logits still drive the legal-tool proposal.

The 65816 keeps 256 words of history at $7E3C00 and a 1,024-byte adjusted
score buffer at $7E3400. It derives the existing penalty from the difference
between the original and adjusted score. This removes a separate 1,024-byte
penalty array and its per-position clear. No training or cartridge table is
needed. A synthetic six-token suffix exercises the maximum penalty on ID
401. The verifier compares every adjusted word as well as the underlying
logits and cache.

### Native full-phrase action likelihood

The FastROM action diagnostic uses the existing five six-piece station phrases. It accepts the best allowed first token when its Q9 lead is at least 256. On a smaller lead it teacher-forces every piece of all five phrases on the same five-layer cartridge. It saves the prefix logits and resets the causal position between branches. Prefix KV remains byte-identical. Slots beyond the logical end may retain the previous candidate until the new candidate overwrites them.

The token score is a fixed-point approximation to the host's log probability, including its floor of ln(1e-12). Center 512 signed Q9 logits on their maximum, clipping differences below -16384. This discards at most 512 times exp(-32) of unnormalized mass. A balanced tree takes nine levels of pairwise log-add. Each pair adds the larger value to the lookup correction for its absolute difference. The converter samples ln(1+exp(-gap)) every eight Q9 units and rounds the result to Q9. There are 445 words or 890 ROM bytes. Intermediate values fit signed 16 bits: a level raises the maximum by at most 355, and the minimum starts at -16384. The final token score is clamped to -14147 Q9. Six costs sum to at most 84882, so the cartridge accumulates 32 bits and compares equal-length sums, retaining the earliest tie. The reduction uses 1024 bytes of temporary WRAM and preserves the classifier logits.

On the 200 staged station prompts, the integer tree selected the floating-point phrase winner on 199. Its largest absolute token score difference over 6000 decisions was 0.008920 nats. This is ranking agreement on scripted contexts, independent of whether the action serves a player. Run `phrase-study` to reproduce it.

On Mesen-S and Snes9x, `phrase-replay --core <library> --prompt AQ` first chose SAY with a margin of 30. Scoring the full phrases chose HOLD. The five Q9 costs in dispatch order were 22907, 22775, 22187, 26486 and 23424. All 30 native token scores matched the fixed-point Rust tree; the unchanged floating-point oracle also selected HOLD. Both cores retained all 1360 bytes of prefix KV and took 16822 emulator frames in ROM `1fd63b5c2cb93d2b830e004f55e19f6f9c6788e666bf92497ee830149e4314b4`. On AS, both cores accepted SEE at margin 363 and skipped all phrase scores. These are fixed-prompt diagnostics. The text terminal retains its own first-token display. The separate [station action desk](verification.md#station-action-desk) exercises interruptible scoring and player confirmation.

Caching the logits immediately after the five phrases' common first space piece removes four duplicate five-layer forwards. The fixture packer checks that all five candidates have the same first piece. The cartridge preserves that piece's score and reuses only the shared causal slot. The optimized AQ cartridge `8b48ec1df9b27a54d1e4c5924e72fa3627cda3acf291e4db37b9ab4de8f5aa41` kept all 30 scores, five costs, selected tool and prefix KV exactly equal on both cores. The checked action replay dropped from 16822 to 14536 emulator frames. The wide-margin AS path stayed at 1930 frames. These are fixed-prompt action timings in emulation.

### Paired tiny1m candidate study

`eval --tiny1m <model.bin> --corpus <validation-file>` runs both float models on the same IDs. The candidate SHA-256 is `80ba15bd7feed5f78c13c33bac83992617ff030661f16abbfed8fba0a6e335c1`. The candidate tokenizer has the stock digest. Five independent llama2.c forward steps verify both the winning logit and a control logit to within 0.001 before scoring. This exercises the candidate's separate output matrix, full KV heads and rotary width. [Published weights](https://huggingface.co/shibatch/tiny1m/tree/fdacad8ff9dc27bd72c77d3684075a494be1ba11), [upstream reference revision](https://github.com/karpathy/llama2.c/blob/350e04fe35433e6d2941dce5a1f53308f87058eb/run.c).

Of the 300 canonical excerpts, 296 fit within the candidate's trained context as whole excerpts. These contained 139,756 bytes and 65,241 next-token predictions. Stock float used 0.814906 bits per byte, tiny1m used 0.677901, and tiny1m had lower loss on 293 excerpts. The other four exceeded 256 predictions. Issue #21's earlier table truncated raw stories at a token budget and uses a different denominator.

With one byte per K or V component the candidate needs at least `2 * 4 * 128 = 1024` bytes per cached position. All 256 positions would need 256 KiB before exponent metadata, CPU scratch, framebuffer staging or the game. The stock SNES has 128 KiB WRAM. A shorter window, recomputation or a different board layout would change the experience and needs its own acceptance test. Candidate quantization, useful text by a fixed time in game, and the separate Qwen proposal remain open.

### Reusing the action desk's accepted prefix

A confirmed follow-up can start the next forward pass at the saved prefix length. All five layers still hold that prefix in WRAM. Each new observation overwrites any speculative phrase suffix before its position becomes visible to attention. Returning to the editor clears the saved length. The host compares the entire resulting cache against a cold forward pass, including after AQ took the full-phrase branch.

In the Snes9x controller replay, X at frame 3060 asked for the AS follow-up. Replaying the prefix took 3591 more frames to reach the proposal. Reusing the cache took 1683. After AQ, X at frame 16560 took 4156 frames with replay and 2246 with reuse. Both paths agreed with the integer reference on every retained KV byte (2380 for AS and 2720 for AQ), the selected SEE row and its Q9 margin (616 and 343 respectively). These are emulator button-to-proposal measurements on the same two inputs. Cold ROM `4237750b3871df53fedc9950185f79f6cbe9f5d8a96b9b5787c337cef0d516e6`. Resident ROM `7ce84351061684349af8e00bac068a44afccd0287496c317710f3c16158b4e8d`.

### Qwen2 stock board and bias study

Use `qwen-fit --input <directory>` with the three files under `hf` in the
[published tinyqwen2m revision](https://huggingface.co/shibatch/tinyqwen2m/tree/a314a0bb3674b870e525433043fbdd95d869b5e7/hf).
The Rust CLI hashes the configuration, tokenizer JSON and safetensors file
before reading weights. It matches every tensor name, shape, dtype and
offset and applies the existing stock matrix quantizer. The data contain
2,035,328 float32 parameters in 98 tensors. The tied embedding is counted
once.

| Candidate data | Bytes |
| --- | ---: |
| 57 signed-byte matrices | 2,031,616 |
| Two scale bytes per matrix row | 25,600 |
| One signed byte per Q/K/V bias | 1,536 |
| 2,176 Q4.11 normalization gains | 4,352 |
| Estimated subtotal under these formats | 2,063,104 |

All gains fit Q4.11. Dividing each bias by its own weight row scale
would clip **14 of 1,536 biases**, with a peak rounded magnitude of 248.
Fitting one scale to the row's weights and bias together changed 14 row
scales with the same storage. Across the biased projections, root mean
square reconstruction error for the biases fell from 0.00254165 to
0.00085850. For their weights it rose from 0.00084197 to 0.00084208.
These are parameter errors. A full integer forward comparison must measure
how the trade affects logits and sequence quality. Code, LUTs and the 1,024-slot vocabulary are additional ROM
requirements. A 512-input signed dot product has a worst-case magnitude
of 8,258,048 before bias or rescaling.

An eight-layer cache with 32 K bytes, 32 V bytes and four scale bytes per
layer needs 544 bytes per position. All 256 positions need 139,264 bytes.
The aggregate 112 KiB allowance would hold 210 positions. Keeping each
complete layer in one WRAM bank and reserving the low 16 KiB gives a
maximum of **192 positions**, three layers in bank $7E and five in $7F.
That is a capacity bound before any additional candidate-specific scratch.
The [Qwen2 host study](qwen-study.md) checks Rust tokenization on an explicit Unicode repertoire, all logits on a five-token prefix and float32 loss across 300 validation excerpts. A host [packed-cache replay](qwen-study.md#a-packed-cache-that-stays-in-two-wram-banks) now keeps actual 68-byte key/value pairs at 192 positions, with floating attention and residuals. The converter checks that each raw signed projection fits a signed 24-bit accumulator. Width 512 peaks at 8,258,048 before any bias or rescaling. Width 520 still fits, and width 521 is rejected. A stock integer forward pass and a linked candidate cartridge remain open. The playable stock model remains stories260K.

### Raw-story weight-only control

Run `eval --tiny1m <model.bin> --raw-stories --corpus <TinyStories-valid.txt>` with the pinned checkpoints and full validation source. The first 300 stories supply 75,056 teacher-forced predictions, up to 255 per story, with BOS and no EOS. The input embedding stays float in the control that reproduces issue #21. Rust rounds each attention, feed-forward and classifier row to signed int8 with scale `max(abs(row)) / 127` and round-to-nearest-even. The float forward pass uses the dequantized rows. For the tied stock model, only the classifier copy of the embedding receives rounding. Gains, activations and KV stay float.

| Model and arithmetic | Nats per token | Perplexity | Bits per decoded byte | Bits per vocabulary-spelling byte | Top-one agreement with own float |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock float | 1.223331 | 3.398490 | 0.827327 | 0.8089 | |
| Stock int8 projections and classifier | 1.224085 | 3.401053 | 0.827837 | 0.8094 | 74,214 / 75,056 (98.88%) |
| tiny1m float | 1.089387 | 2.972450 | 0.736742 | 0.7204 | |
| tiny1m int8 projections and classifier | 1.089544 | 2.972918 | 0.736848 | 0.7205 | 74,314 / 75,056 (99.01%) |

All four rows reproduce issue #21 to its displayed precision when loss in bits is divided by 163,753 bytes of stored vocabulary spellings. The corresponding source text contains 160,113 bytes. Each of the 668 byte-fallback targets spells one byte with six ASCII characters, and each of the 300 stories contributes one artificial leading space after BOS. These account for all 3,640 extra bytes. [Issue #21](https://github.com/pueo-labs/tokens4snes/issues/21).

The command also reports the earlier control that rounds the input embedding along with the other matrices. It gives 1.224030 nats/token and 98.8609% agreement for stock, and 1.089842 nats/token and 98.8982% for tiny1m.

The original Tokens4NES Eval 1 uses eight short passages. Run `eval --corpus test/corpus/tokens4nes-eval1.txt` with the pinned stock inputs. On its 394 predictions and 814 source bytes the SNES host reference reproduced float/integer perplexity 5.720836/5.706606, top-one agreement 94.9239%, top-five agreement 100% and mean KL 0.008199 nats. Adding `--tiny1m <model.bin>` scored the same eight passages at 1.217928 BPB for stock float and 1.074676 for tiny1m float. The candidate had lower loss on all eight. [Upstream passages and scoring loop](https://github.com/pueo-labs/Tokens4NES/blob/226f112c595388775720f1a1ff604cc18ac45b4d/tools/tokens4nes-cli/src/evals.rs#L24-L57), [upstream receipt](https://github.com/pueo-labs/Tokens4NES/blob/226f112c595388775720f1a1ff604cc18ac45b4d/docs/eval-receipts.json).

### Two-token sampling on the live receiver

The service-pulse route uses the two highest signed Q9 logits at temperature 1. The existing greedy scan identifies the first. A second ascending scan excludes that ID and retains the first ID at the next maximum, preserving the reference tie order. Both candidates can have the same score. The voice-stamp route uses the greedy scan alone.

For logit gap `g` in 0 through 65535, the canonical Q6 table index is `(g + 4) >> 3`. Gaps of 6140 or greater give the second token zero weight. Testing this bound before addition keeps cartridge arithmetic within 16 bits. For smaller gaps the converter takes the weights `a = exp[0]`, `b = exp[index]` from the existing integer table. When b is positive, the second ID wins exactly when the updated 16-bit LFSR draw is at least `ceil(65536 * a / (a + b))`. This is equivalent to the full cumulative-weight draw. Zero in the threshold table represents a cutoff of 65536. At equal scores the boundary is 32768. Gate the transfer against the prefix length before placing 768 little-endian thresholds in the last 1536 bytes of ROM bank 14. The 5A22 samples with one table read and an unsigned compare.

The beam has 128 timing phases. The initial seed repeats that phase in both bytes and XORs the word with $ACE1. It is always nonzero. The cartridge advances the Galois LFSR with feedback $B400 once per generated ID, including a token with only one nonzero candidate. The seed and the advancing state take four WRAM bytes. The game saves the initial seed and the actual IDs, so revisiting the log never requires another inference.

The [cold continuation diagnostic](verification.md#cold-continuation-from-cartridge-sram) saves the 16-bit LFSR state immediately after choosing the pending token. Replay teacher-forces the previously processed IDs and supplies the saved pending token at the next position. The first new top-two draw advances the saved state exactly once.

## Scene Composer tables and bounds

The Scene Composer cartridge has no language model. Its ROM tables are written by `tools/tokens4snes-cli/src/composer_kit.rs`, and `composer_ref.rs` is the integer reference that the cartridge must match byte for byte.

- **Random numbers.** A 16-bit xorshift mix, `rnd(seed, a) = mix(seed XOR mix(a))`. The caption seed is `$5A22 + 101 * caption` modulo 2^16. The far and near fills use that seed XOR `$AA` and XOR `$55`.
- **Metatiles.** Each metatile record is 32 bytes. It holds four BG tile words, four socket bytes, an eight-bit zone mask, flags, a weight byte, eight packed 4-pixel material samples and two offsets into sorted east and south adjacency lists. A cell domain keeps at most 16 candidates. Candidate cost is the count of nonzero nibbles over the eight samples, at most 16 per metatile.
- **Pick cost.** The cost is `16 * shape - weight + (rnd AND 7)`, minus 8 per learned neighbor, plus 12 when a nonuniform metatile would repeat the two cells to its left, and plus 32 per socket mismatch. Shape is the candidate cost above. A domain keeps only costs within 2 of its minimum. All terms fit in a signed 16-bit word for the 160-cell grid.
- **Backtracking.** A contradiction undoes at most two in-region neighbors. After that the solver takes the cheapest non-strict pick, or cell 0. A guard of `4 * region + 16` iterations bounds each region, so a fill always stops after a fixed amount of work, never on a frame count.
- **Critic.** Penalties are bytes capped at 255. The score is `max(0, 100 - sum / 4)`. BALANCE sums opaque pixel counts divided by four in 16-bit words that are allowed to wrap. The ratio is `|l - r| * 100 / max(l + r, 1)` in 32 bits. At most ten revise passes run.
- **Timer.** Each field adds 10905 to a 16-bit accumulator, and each carry adds one tenth to four BCD tile digits. At 60.0988 fields per second that is 10.0003 tenths per second, an error of 0.003 percent. The display counts emulator fields, not hardware time.
- **Sky.** Each time of day has a 192-byte palette block. The HDMA sky table follows the 128 colour bytes as five-byte entries `(count, 0, 0, lo, hi)` for channel 7, mode 3, writing `$2121`. Counts stay below 128, and the table is zero-terminated within its 64-byte slot.
- **Painting show.** The show is a second thread with its own stack (`$0E00` to `$0EFF`) and direct page (`$0D00`). The solver yields to it at most once per field, from the cell hook of every fill and between critic passes, and the show runs until it waits for the next field. A switch saves A, X, Y, P, DB and D. After the blockout, the near fill, placement, scatter, each critic finding and each critic verdict, and at the end, the solver queues the 836-byte hashed state and seven step fields into one of 32 1 KiB slots in bank `$7F`; the show draws only from its own copy at `$7E:F880`, so it can lag the solver without reading a state in flux, and no step hash depends on it. Narration types one character per field into two panel rows of 28 characters and holds each page 65 fields after its last character, 50 for the critic's lines. The painter walks 4 pixels per field, strokes 6 and strolls 1 while it waits. The sky table is copied to WRAM at the start; the NMI writes the show's current table address to channel 7 each field, and the show builds at most one table per field into the buffer not on screen. Each entry still covers at most 127 lines, a split adds at most one entry, and the table ends with the same panel entry as the ROM table, so CGRAM colour 0 at the end of every frame is unchanged. The plan notes use BG3 palette 1, colours 5 to 7.
- **Memory.** The working state is 3776 bytes at `$7E:D000`, with two 3776-byte save slots at `$7E:4000` and `$7E:5000` for the critic. The hashed prefix is 836 bytes. Domains and candidate lists use `$7E:6000` to `$7E:9FFF` and solver scratch starts at `$7E:C000`. The PPU readback uses `$7E:A000` to `$7E:BC1F`. The show uses `$7E:E000` to `$7E:FEFF` for the plan notes, planned boxes, narration pages, two 160-byte sky tables, its copy of the state and the grids and objects before the last event, and `$7F:0000` to `$7F:7FFF` for the snapshot queue. No buffer sits at an address that a SA-1 or Super FX register uses in bank zero.

## Native picture decoder

Postcard Harbor hashes each lowercased ASCII byte (other UTF-8 bytes pass through) with its predecessor using `((3 * previous) XOR current) AND 63`. Bucket zero also contributes one intercept term. A prompt of at most 64 bytes gives 1 to 65 terms. Each of 384 output bits uses a signed int8 weight row and the sign test `sum >= 0`. The ROM stores weights biased by 128. The largest unsigned sum is 16575 and the bias threshold is at most 8320, both exact in 16 bits. Deduplicating identical 64-byte rows preserves the sign and both bits of every cell. Each pair selects one of the four SNES palette entries. For six recognized trailing light phrases, the shape rows use only the subject prefix, including the intercept. Both the sum and its bias threshold use that shorter count. One additional 64-byte signed row uses the full caption, accumulator bounds and sign test to select the whole four-color CGRAM palette. The second palette costs eight ROM bytes. Each print writes eight color bytes. For a caption containing an interior ASCII “ and ”, each subject gets an independent intercept and predecessor reset. Each dot product has at most 65 terms as before. Two shape passes reuse the same weights and one 192-byte WRAM buffer collects eight center columns per subject on each of the twelve rows. [Model lab](model-lab.md#postcard-harbor)


### Voice sample representation

The filter-zero control tries BRR range values 0 through 12 for each block of 16 signed PCM samples. For signed nibble `n` in [-8,7] and range `r`, the reconstructed 16-bit sample is `2 * floor(n * 2^r / 2)`. Its range is [-32768,28672]. Each signed input-to-reconstruction difference fits in 32 bits; squared error is accumulated in 64 bits. A bounded 1 MiB mono s16le input contains at most 524288 samples. Even the loose bound of 65535 squared per sample is below 2^52 in total. The host picks the minimum squared-error range. Unused nibbles in the final block are zero and a silent END block follows it. Pitches $0400, $0600 and $0800 correspond to 8, 12 and 16 kHz at nominal 32 kHz DSP output. The 8 kHz control has an actual native stereo replay. [Results, assumptions and comparisons](voice-and-portrait.md#measurements-on-recorded-speech)


The Japanese duration study converts 100 ns HTK intervals to 64 Hz timer ticks (156250 timestamp units each), rounded to the nearest tick and clamped to [1,255]. Counts are accumulated only on training utterances. On ties the lower median wins. The packed lookup key is twice the phone ID plus the phrase-edge bit, in [0,127]. The fallback uses ID zero. Held-out absolute errors compare tick predictions with the original unrounded annotation times. [Timing model and controls](voice-and-portrait.md#a-learned-timing-model-on-the-cartridge)

The native compositional voice diagnostic uses three 64-sample loops at 8 kHz. Each four-block BRR loop occupies 36 bytes. The integer source amplitude is bounded by 80 x 256 = 20480 before BRR encoding. Playback reuses the same 108 sample bytes for both orders. [Audio measurements](voice-and-portrait.md)

For the optional supervised gain fit, let h be the unit-gain RMS-normalized last residual, g the 64 gains and W the frozen 512-row classifier. Logit j is the sum of W[j,i] h[i] g[i] over i. The derivative of next-token cross entropy with respect to g[i] is h[i] times the sum over j of W[j,i] times (probability[j] minus the target indicator). The trainer averages over the 40 eligible completion and EOS targets before each update. The converter applies the existing norm format and bounds. [Fit and cartridge replay](model-lab.md#fit-64-independent-gains-on-paired-scenes)

In `student-refine --fact-contrast`, the additional binary logistic loss uses the first token where a family's two reply IDs differ. The margin is the correct logit minus the alternative logit, conditioned on their shared prefix and the current question. The trainer averages this loss across both directions of every training pair and adds it to the completion-token mean loss. The eight paired terms change only host training. Cartridge inference remains identical.

### Work through the last decision

`turn-budget` counts dense matrix and attention work for the tied stock, s1 and s2 shapes in the [experiment protocol](models/experiment-protocol.md#budget-the-turn-before-training). Let d be width, h feed-forward width, L layer count, k KV width, V=512. A position costs `L*(2*d*d + 2*d*k + 3*d*h)` body MACs and `2*L*d*(t+1)` dense attention MACs at zero-based position t. Every query head reads the current key as well as earlier keys. Grouped-query attention narrows the KV payload, while all query lanes contribute to attention. At each decision the tied classifier adds V*d MACs. The learned parameter count is body plus classifier plus `(2*L+1)*d` RMS gains. Table generation, element operations, branch shortcuts and byte traffic are outside the MAC count.

With P prompt IDs including BOS, c cached prompt IDs (0 through P-1), C generated call IDs, F forced result IDs and A generated reply IDs, require `P+C+F+A <= 256`. Include a stop token if sampled. Charge `P+C+F+A-1-c` forwards beginning at position c and `C+A` classifiers. The final prompt forward already chooses the first generated ID. The last sampled ID needs no new cache record unless committing the state for a future turn. A forced result inserted after a call still requires consuming the last call ID. With N forwards the attention key count before multiplying by `2*L*d` is `N*c + N*(N+1)/2`. The retained KV data occupies `(c+N)*L*(2*k+4)` bytes including both scales and exponents. Live scratch, alignment and reserved capacity are separate. For example 40 cold stock IDs through the first decision require 820 key positions, 9,619,968 MACs and 13,600 KV bytes. All counts fit u64 at the supported maxima of 256 IDs, d=256, h=688, k=32 and L=6, even bounding each dimension independently.

For stock only, linearly interpolate the five-layer and classifier clocks separately between positions 1, 50 and 255 from the **Both** row below. Round each interpolated component to the nearest master clock, use position 1 as a proxy at position 0 and divide totals by 21,477,273. The last anchor is `582012378 + 13962744 = 595975122` clocks, or 27.75 bus seconds (T1/T2 parity at the anchor). The projected turns have no parity tier. Report both a full-classifier control and a projection skipping unused classifiers. Input-dependent cutoffs, the unmeasured skip transition and the three-position sample limit accuracy. No live multiplier is applied. Time the full cartridge task separately.

### Packed attention reads across both stock WRAM banks

Run `sequence --cache-traffic --cutoffs <mode>` with `both`, `probability`, `gap` or `neither`. The checkpoint and tokenizer are the pinned stock files. The Rust 65816 bus model executes the assembled five-layer FastROM diagnostic. It records each data read in the packed cache ranges as four bytes: bus bank, address low byte, address high byte and value. A separate oracle enumerates the expected stream from the integer reference's position-major records, paired query heads and stock cache map. It checks both per-bank byte counts and the SHA-256 of the ordered stream.

The short case executes BOS and position 1 from reset. For positions 50 and 255 the harness restores earlier KV records, the input token, position and running token CRC at the first FastROM transfer. The current record begins empty. The native program computes it, the five 64-word residuals, all 512 classifier logits and the next token. The verifier compares those outputs with the host and checks every earlier cache byte after the step. At position 255, layer 1 reaches `$7E:C7FF`, layer 2 starts at `$7F:0000` and layer 4 reaches `$7F:CBFF`. Each layer fits within its own bank.

| Position | KV bytes checked | Reads from $7E | Reads from $7F | Ordered address/value SHA-256 | Next ID | Token CRC |
| ---: | ---: | ---: | ---: | --- | ---: | --- |
| 1 | 680 | 640 | 960 | `ad80a54b0cb7924eaf03e909008f67bbc490dc6544a57f2ff3f2eadd233de690` | 407 | 8C52 |
| 50 | 17,340 | 16,320 | 24,480 | `d00b140b6ab64c19570c0e5755b72be4143c3c414f2ef05fa83f967316942788` | 295 | 49A2 |
| 255 | 87,040 | 81,920 | 122,880 | `5b4522484e97a47c95e5faa009dfe35fb438dc234afaf9fffcf6e3a8c43bc1eb` | 401 | EC71 |

All four builds produced the three rows above. A rechecksummed negative control swapped the first layer's independent K and V fetch/store pairs. At position 1 it preserved the read counts, cache, residuals and logits, and changed the ordered digest in every mode.

The following are **host bus-model clocks with full layer, KV and logit parity**. Each value spans the five native layer completion markers for the selected position. The CLI prints the five individual spans and a sixth for the classifier. Reset to the first FastROM transfer measured 534 modeled clocks in every case. Host restoration of the longer histories contributes zero console instructions. The short case starts its position-1 count at the preceding classifier marker.

| Cutoffs | Position 1, five layers | Position 50, five layers | Position 255, five layers |
| --- | ---: | ---: | ---: |
| Neither | 141,217,386 | 310,792,936 | 777,017,466 |
| Gap only | 141,217,386 | 310,792,936 | 777,017,466 |
| Probability only | 141,222,026 | 286,863,364 | 582,012,378 |
| Both | 141,222,026 | 286,863,364 | 582,012,378 |

The respective classifier spans were 13,634,572, 13,651,502 and 13,962,744 modeled clocks in every mode. At the 256-key limit, the probability cutoff saved 195,005,088 modeled layer clocks while fetching the same 204,800 packed bytes. The cutoff reuses the numerator and denominator scratch. Changing the exponent threshold changes one immediate operand. The [live receiver comparison](#isolating-the-two-exact-cutoffs) measures complete game frames with player input. The live field measurements below cover the running game with both cutoff settings.

### Live receiver layer timing and scratch

Run `console-bench --suite radio-phases --fastrom --cutoffs both --core <libretro.so>`. Repeat with `probability`, `gap` and `neither`. The observer reads the production ROM's existing stage counter at the end of each emulated video field. It requires all 48 consecutive transitions, five layers and one classifier for each of eight generated tokens. It checks T1/T2 against the integer reference, including residuals, resident KV, 512 final logits and the token CRC. It also checks the waiting caption, lighthouse pixels, a completed player flash sequence and stereo PCM on a repeat of the same tuning.

The request first appeared on field 56. The busy job with its six-piece prefix restored first appeared on field 57, a difference of one observed field. This interval includes receiver admission and prefix setup, including 30 native 68-byte DMA transfers (2040 bytes). The columns below sum the observed stage intervals across positions 5 through 12. The command prints each position separately. Later first-layer spans also include the return to the receiver, its fragment handoff and entry into the next position.

| FastROM cutoff settings | Layer 0 fields | Layer 1 | Layer 2 | Layer 3 | Layer 4 | Classifier | Done field |
|---|---:|---:|---:|---:|---:|---:|---:|
| Both or probability only | 913 | 861 | 916 | 927 | 954 | 380 | 5011 |
| Gap only or neither | 928 | 884 | 930 | 939 | 957 | 378 | 5076 |

Snes9x reproduced both rows with all four ROMs. Mesen-S reproduced every individual stage span for the both and neither ROMs. All six runs returned CRC F8AC and the same eight IDs. The final stage precedes the done field by three fields in both rows. Each single stage interval has less than one field of uncertainty from boundary sampling. The two-field difference across the eight classifier spans is within that uncertainty accumulated across separate intervals. No clock-rate conversion is applied. In matched audio replays both stereo channels were quiet before the request and after the ident, with 250 positive crossings in fields 95 through 125 during active inference. Peaks were 4782 in Snes9x and 5040 in Mesen-S.

The probability cutoff adds a comparison inside the existing per-key loop. It reads the rounded numerator at `$0030..$0033` and denominator at `$0060..$0063`. The gap cutoff substitutes one immediate constant. Both add zero setup passes, zero stack pushes and zero static or per-key WRAM bytes. The stock head has slots for 15 bytes per key across its score, LUT weight, probability, eight V lanes and two V scale bytes. At the final live position 13 slots address 195 bytes across those arrays. Their full 256-key allocation is 3840 bytes. The eight signed 32-bit AV accumulators occupy a further 32 bytes. These counts describe the head's arrays, not the footprint of the entire model. The [stock bank traffic measurement](#packed-attention-reads-across-both-stock-wram-banks) covers the full 256-key pressure case.

### Adjacent query heads on the host

`paired-heads` runs the pinned checkpoint twice through all 256 positions of the "Once upon a time" greedy history. The default path processes eight heads serially per layer. The experiment groups each adjacent pair that shares a K/V head. It fetches eight K lanes once and updates two independent signed dot products. Each row normalizes against its own maximum and denominator. A second pass fetches eight V lanes once and updates the two AV sums in their original causal order. Every stage retains the stock fixed-point rounding.

All 10,240 head comparisons matched their Q6 scores, probability bytes, eight Q11 outputs and clip counts. Every position matched all five residuals, 512 logits, clamp counters and maximum absolute Q/K and residual values. The table gives the packed cache length and token CRC at each checkpoint. The monitor runs on the host. Counters cover reads through the paired kernel's stock-layout WRAM mirror, excluding writes of newly projected slots and the independent serial oracle.

| Position | Greedy ID | Generated token CRC | Resident KV bytes | Paired reads from 7E | Paired reads from 7F |
|---:|---:|---:|---:|---:|---:|
| 0 | 403 | FFFF (prompt) | 340 | 160 | 240 |
| 50 | 295 | 49A2 | 17,340 | 8160 | 12,240 |
| 255 | 401 | EC71 | 87,040 | 40,960 | 61,440 |

At 256 keys, four pairs across five layers fetch 81,920 K/V lane bytes and 20,480 scale bytes. The [native serial diagnostic](#packed-attention-reads-across-both-stock-wram-banks) fetched 204,800 bytes including scales. At position zero the cartridge already uses a single-slot shortcut. The host paired count there describes the general kernel only.

For each active pair, two 256-word rows consume 1024 bytes. Each row reuses the same words for signed scores, unsigned LUT weights and final byte probabilities. Retaining the two V scale bytes for each position adds 512 bytes. Two eight-lane signed 32-bit AV accumulators add 64 bytes, for 1600 simultaneously reserved array bytes at maximum context. Scalar state, registers and an eventual native stack frame are separate. The verification harness stores its traces and reference WRAM mirror outside this algorithmic budget. Both paths retain the five stock 68-byte K/V records per position. The serial head stages up to 2048 V-lane bytes at `$0700..$0EFF`. The linked placement experiment below uses bank $7F so both heads' values can be checked alongside the serial computation.

Directed fixtures cover independently clipped positive and negative scores, tied normalization, omitted keys, zero K/V scales, both WRAM banks and a sum of 48,514 before the final shift. Rounding the V weight after multiplying by its lane instead of before changes a directed result from 3 to 2. The placement study below checks native storage. A shared-load cartridge still needs to measure Mode 7 latch use across interrupts, input and cancel latency, and the first useful reply.

#### Native paired workspace placement

`sequence --cache-traffic --paired-placement --emu` assembles a 512 KiB stock FastROM diagnostic. For each adjacent pair its 65816 code writes both heads' actual Q6 scores, their shared V scales and both sets of signed 32-bit accumulators before the final Q11 shift. The first head's data survives the second head's normal computation. The reader reconstructs the expected layout from serial scores, the converter LUT and canonical packed V records. A 16-bit CRC covers every byte of each pair's workspace, including alternating canary words beyond the current context. An independently rechecksummed ROM deliberately stores the right scores on top of the left scores. It retains full inference parity and fails the workspace check.

| Stock WRAM range (inclusive) | Bytes | Use |
|---|---:|---|
| `$7F:D600..D7FF` | 512 | Left 256-word score row |
| `$7F:D800..D9FF` | 512 | Right 256-word score row |
| `$7F:DA00..DBFF` | 512 | One V mantissa/exponent pair per key |
| `$7F:DC00..DC3F` | 64 | Two sets of eight signed 32-bit AV sums |
| `$7F:DC40..DC67` | 40 | Diagnostic only, one CRC per pair and layer |

The allocation starts immediately after the 256-position, five-layer residual CRC table (`$7F:CC00..D5FF`). The Museum battery restore buffer begins at `$7F:E000`. Assembler assertions check both ends and the bank boundary. This placement leaves the game's low WRAM screen shadow and the original 87,040-byte KV cache intact. It needs no cartridge RAM.

The Rust 65816 bus model executed the linked code at positions 1, 50 and 255. Each matched all twenty workspace CRCs, five residuals, 512 logits, the selected ID and the ordered packed-cache reads. The longer runs restored only preceding cache records before executing the selected position. Mesen-S and Snes9x independently cold-booted through BOS and position 1 and matched all twenty CRCs and full-layer parity. This verifies the proposed working set on the stock memory map. The diagnostic still runs both serial heads and copies their intermediates. Its cost includes instrumentation. Native shared-load arithmetic and live rendering, audio and input timing remain open for issue #45.


### Bounded guitar edit

A Good Measure can score a rest and two legal bass replies using 14 rows of three signed 16-bit coefficients. The 65816 adds six coefficients per class. Requiring `12 * max_abs(weight) <= 32767` at build time bounds the difference between any two six-term scores in signed 16-bit arithmetic. Playback and the locked notes remain under the sequencer's control. [Guitar game and audio comparisons](good-measure.md)

### Rule songwriter and band tables

A Good Measure's songwriter draws from a 16-bit Galois LFSR, shifting right and XORing `$B400` after a set low bit. A draw in 0 through n-1 is `(low_byte(state) * n) >> 8`, computed by the 65816 multiplier at `$4202`-`$4203` with the high byte read from `$4217`. With n at most 23 and the low byte at most 255, the product is at most 5,865 and the draw is at most n-1. A seed of zero never occurs: the cold-boot seed is `$ACE1`, and a nonzero state stays nonzero.

Melody pitches are `24 + (key + 8) mod 12` plus one of the nine pentatonic offsets 0, 2, 4, 7, 9, 12, 14, 16 and 19. The note numbers are 24 through 54, where note 0 is MIDI 28 and frequency is `440 * 2^((note + 28 - 69) / 12)` Hz. Chord roots are 12 through 23. The DSP pitch is `round(4096 * f / f_sample)` against the sample that covers the note. Notes from 30 upward use the high sample. Every pitch in the tables is at most `$3FFF`; the builder clamps and a unit test checks every note the writer can produce.

The band timer counts 2 ms ticks. A song of `b` bars at `t` ticks per sixteenth lasts `32 * t * b` ms. The cartridge shows `floor(t * b * 4 / 125)` seconds, which stays within 16-bit arithmetic for `t <= 104` and `b <= 65` (at most 27,040 before the divide). The 578-byte song image occupies `$1400` through `$1641`, below the samples at `$2000`. The samples end below the echo buffer at `$C000`. BRR uses filters 0 to 3 and shifts 0 to 11, chosen per block by least squared error. Block 0 and each loop block use filter 0. [Guitar game](good-measure.md#the-band)

### Picture caption order

The optional two-half subject encoder remaps each second-half feature index with XOR 32. The byte-pair index stays between 0 and 63. A 64-byte caption contributes at most 65 features including its intercept. Signed sums lie between -8320 and 8255. The cartridge stores biased weights in 0 through 255 and compares their sum (at most 16575) with 128 times the feature count. The intercept and lighting input keep their original representation. [Native flag-order experiment](model-lab.md#teaching-the-cartridge-which-flag-flies-higher)

At the same 104,448-byte packed Qwen cache budget, keeping four initial positions changes both tail loss and exact agreement with the 256-position host control. [24 long held-out stories](qwen-study.md#what-happens-after-the-cache-fills)

### Stock four-sink attention ring

`context-ring-check` exercises the existing four-sink, 64-recent host policy on a separate stock 65816 cartridge. For original position `p < 4`, the physical KV slot is `p`. Later positions use `4 + ((p - 4) & 63)`. At position 68 the first eviction overwrites slot 4. Attention still visits its keys in original chronological order: the four sinks followed by the most recent 64 positions, including the current position. RoPE uses original positions for all queries and keys. Stored keys retain their original rotation. At most 68 keys enter each softmax and the last physical byte is offset 4,623 in each layer. Five layers hold 23,120 live KV bytes. The diagnostic linker still reserves the original full WRAM banks.

The three authored turns are a mail order, its correction, and a question about the corrected route. The cartridge inserts its actual classifier winner between turns. The host checks all decisions, all surviving physical slots in all five layers and all 512 final logits against the windowed integer reference. The full-attention control receives the identical input IDs, including the two native replies. [Native ring receipt](verification.md#stock-four-sink-attention-ring)

### Player-selected terminal temperature

The editor stores its decode selection at WRAM $7E:33E8. Greedy returns the lowest-ID maximum of the 512 signed Q9 logits. Each of the three sampled profiles uses the same two highest rows and the receiver's exact 16-bit cumulative-weight cutoff. Let `g` be their unsigned logit gap, 0 through 65535. At temperatures 0.5, 1 and 2 the Q6 lookup indices are respectively `(g + 2) >> 2`, `(g + 4) >> 3` and `(g + 8) >> 4`. The index reaches 768 at gaps 3,070, 6,140 and 12,280. Each path tests its bound before the addition. The largest table index is 767. The 768 two-byte cutoffs occupy 1,536 bytes at $0D:FA00, in the remaining space in the classifier bank. The packer checks that linked code and tables fit.

The 16-bit sampler restarts from $ACE1 on a sampled submission and advances once per generated token. Teacher-forced prefix pieces leave it untouched. Greedy uses state zero. The same temperature formulas apply after the optional DRY adjustment. [Player replay and parity bounds](verification.md#playable-terminal-decoding-settings)

### Intermission Club sound bank

All three editions use the same 1,424-byte upload at ARAM `$0200..$078F`. The
driver, score and DSP setup each fit one 256-byte page. The sample directory
uses 16 reserved bytes at `$0500`. Starting at `$0510`, the mallet, palm and
voiced crowd patches take 4, 24 and 42 filter-zero BRR blocks respectively,
630 bytes in total. Only the 64-sample mallet loops. The integer waveform
has absolute value at most 256 before weighting. Weighted amplitudes are
bounded by 19,968 for the mallet, 20,480 for the palm and 21,197 for the
vowel. Envelope products use signed 32-bit arithmetic before division.

Timer 0 divides 8,000 by 125. A row stores a positive tick count, a key mask
and one little-endian pitch word per set bit in ascending voice order. A zero
duration releases the voices. Six room cues and the entrance share the page.
The entrance uses two low-volume audience voices. The performance pairs
mallets, palms and chuckles across stereo. A new command releases the old
phrase before keying another. The bench checks both channels for the
entrance, setup, punchline and response, a quiet miss and silence after a
room cut. These checks measure emulator output, not listening preference.

### River Room swing and instrument bank

Afterimage Sessions uploads 6,000 bytes at ARAM `$0200`. The clock, DSP
setup and step player take one page each. The directory starts at `$0500`.
The four directory entries end at `$050F`. The fifth voice uses source 3
again with gains 48 left and 14 right. Its setup occupies part of
`$0510..$054F`. The arranger at `$0550..$05CF` uses the 16-step verse
and 32-step return rhythms at `$05D0..$05FF`. It keeps the lead bit, replaces
the low three attack bits in bars 3 to 6 and 9 to 14, and suppresses the
first eight kick slots on the return. On an open lead step at least three
steps in, it can retrigger the earlier piano pitch three steps later. Bars
7 and 16 leave that voice alone. No delay buffer is allocated.

Six pages at `$0600..$0BFF` hold two trigger masks and two pitch words per
step. The kick, bass, brush and piano take 64, 104, 42 and 172 BRR blocks
at `$0C00`, leaving two bytes of padding. Only the piano loops. Its last
four blocks hold one 64-sample period under DSP decay. The step player
changes pitch only on an attack and releases all voices at the end.

The integer parabola peaks at 1,024. The pitched sums have absolute value
at most 22,528 before envelopes. The brush averages two signed 16-bit
values in 32 bits and applies a triangle of height 320. The longest
envelope product is bounded by 32,768 times 2,752, within signed 32 bits.

Timer 0 divides its nominal 8 kHz clock by 150. A pair of sixteenths lasts
9 + 7 ticks, giving 100 BPM. The span from step 0 to step 255 is 2,041
ticks. With 128 SPC cycles per timer input, the
[pinned NTSC ratio](https://github.com/snes9xgit/snes9x/blob/921f9f7b83660eb44ad263022a57a4a029057c37/apu/apu.cpp)
of 15,664 SPC cycles per 328,125 master clocks and 357,366 master clocks
per average video field, that span is about 2,297.04 fields. The replay
reads the 65816 observation times at WRAM `$1200..$13FF`. Each step must
stay within one field of its predicted phase. Both pinned cores report
2,297 fields between the first and last steps.

For each step the SPC700 echoes bits 4 and 5 of the solo request on $F7.
The console shifts each sampled pair into bits 6 and 7 after shifting the
previous byte right twice. Four steps overwrite the whole byte. After
256 steps the 64 bytes and one take ID form the performance. Playback
stages the first pair before the command and each following pair between
steps. The [MIDI export](save-format.md#afterimage-sessions) maps a timer
tick to one tick at 32 PPQN. The full set takes 2,048 ticks. A six-tick
note leaves one or three ticks before the next grid point.

### The Last Waltz

The pier uses the club player and its 1,424-byte sound bank. The opening
offset points to a zero duration. The six commands play two pitches, the
gull and three nine-note endings. Each ending has three bars of three
12-tick beats. The longest pitch word is 7,208, below the 14-bit limit.
The two call tables each hold three notes followed by five. Talk order
selects the table. The player can answer without a time limit.

The two complete tilemaps use 2,048 bytes each. Each ending replaces
the top 14 rows with 896 bytes and keeps the remaining 1,152 bytes.
Three independent 16-bit stamps occupy SRAM `$70:0040..$70:0045`.
The signatures are `$B14E`, `$BD42` and `$A857` in little-endian order.
Neither byte of any signature is zero or 255. A partial first write to
erased SRAM cannot display a stamp. Repeating an ending writes the same
pair. The stamp check cannot authenticate arbitrary battery contents.

### Pulse Deck Jam

The 7,664-byte upload begins at ARAM `$0200`. The four-voice bank ends
before `$1A00`. The phrase player starts there. Pitch and mask tables
start at `$1B00`, the tap handler at `$1B20` and setup at `$1C00`.
The mallet and reed start at `$1D00` and occupy 41 BRR blocks each,
including one silent END block. The final 14 bytes are padding.

Each source cycle has 32 samples. The integer parabola peaks at 64.
The two weighted sums have absolute bounds of 20,480 and 20,800.
Decay multiplies by at most 640 before division and the attack by
at most 16 after that division. Both fit signed 32-bit intermediates.
The three call pitches are 1024, 1367 and 1534. Their answers are
2048, 1534 and 1218. Both patches finish before the next sixteenth,
even at the lowest pitch.

A fresh controller epoch carries a note in port 3 bits 0 and 1, hold
in bit 2 and clear in bit 3. The SPC uses two 16-byte bars at direct
page offsets `$20` and `$30`. Each sixteenth reads one bank and
writes a tap or rest to the other. R retains a nonempty playing bar
at the boundary. B suppresses the incoming bar and releases hold.
The DSP keys both leads with the original four voices in one write.
The return port carries the call and reply pitch indices in bits
0 to 3 and committed hold in bit 4. WRAM `$1300` records one such
byte per four-byte trace stride, up to 144 events.

During a recall, the 65816 sends the saved 16 entries through port 3
in descending order on frames without a fresh gesture. Bit 7 marks a
transfer, bits 2 through 5 select the slot and bits 0 and 1 carry a
call index. Slot 15 invalidates a pending copy. Slot zero makes the
staging buffer at SPC `$40..$4F` eligible for the next bar boundary.
The player copies all 16 steps to the playing bank before keying step
zero. On the 65816, the trace ends before `$1600`. The journal scratch
buffer starts there, the current reply at `$1620` and the saved one
at `$1640`. [Battery format](save-format.md#pulse-deck-jam)

## Night Bus

The SPC700 starts at $0200. The sample directory at $0400 has eleven four-byte entries. The signed bend table begins at $0440, the sixteen build steps at $0460, divisors at $04F1 and three register lists at $0500. Pitch bytes occupy $0800 and $0900. The 24 pages at $0A00 through $21FF hold one byte per sixteenth per voice. Zero leaves the envelope alone. The eight-bit step wraps after 256 entries. Samples start at $2200. Three one-shots with silent end blocks and eight 128-sample loops take (80 + 64 + 24 + 3 + 8 * 8) * 9 = 2115 bytes. Echo writes stay off.

At nominal 32 kHz a 128-sample period at pitch 4096 sounds at 250 Hz. Equal-tempered C5 through B5 use rounded pitch words, shifted down by whole octaves. A delayed 16-tick vibrato offsets the lead by at most 20 pitch units after twelve ticks. Even the highest table entry plus 20 is below 16384. The parabolic half-wave x(64 - x) peaks at 1024. Each harmonic sum has absolute coefficient sum at most 27. Noise differences use signed 32-bit intermediates, including the snare product bounded by 32768 * 10800. Clamp to +/-30000 before filter-zero BRR encoding.

Timer 0 divides the nominal 8 kHz input by 119, 88 or 150. Eight ticks per sixteenth give 15000 divided by the divisor in quarter notes per minute. Blue Hour alternates nine and seven ticks. This leaves every pair at sixteen ticks. NTSC replay measures the first wrap in video fields independently of the timer.

Night Bus reads $F6 once per step. Bits 4 and 5 select live roll and cut. On steps divisible by 16 it also takes the low pair into $09 (0 score, 1 build, 2 cut, 3 fill). The build replaces only the snare with pitch indices 5 through 8 or a rest, addressed by the low four step bits. The audio CPU publishes $40 plus the latched part on $F7 before the step on $F6. On seeing a new downbeat the console clears a matching pending cue before processing new button edges.

Part 3 replaces the three drum lanes for one bar. The SPC indexes $0460 plus (record number times 16) plus (step modulo 16), spanning $0470 through $049F for records 1 through 3. Bits 0, 1 and 2 are the kick, snare and hat. Intersecting a mask with the current voice bit yields a rest or pitch ID 1, 2 or 4. Internal bit 3 distinguishes a fill rest from normal playback. The five pitched lanes still read the score. A live shoulder overrides the drum mask until released.

## Moon Post encore

The ferry retains its 1424-byte sound upload. The driver occupies $0200 through $02FF. The six original cues use $0300 through $03FF. Register pairs and their terminator fit below $0470. The seventh cue occupies at most 144 bytes at $0470 through $04FF, before the sample directory. Each nonterminal row has a nonzero duration, a two-bit selection of the mallet and tap voices in mask bits 0 and 2, then one little-endian pitch per selected voice. A zero duration ends the cue. The highest pitch is 8572, below 16384.

The dance groups 224 ticks into seven half-second phrases at a nominal 64 Hz. It resets a byte counter on entry and publishes the count of new rows on port 2. The stage uses only its low bit to alternate two mouse tiles. A delayed video frame can miss a pose without delaying a note.

## Host experiments for retention and picture binding

The [tool slot control](models/tool-slots.md) reads at most 256 printable ASCII bytes and keeps at most four explicit positive decimal integers in the u16 range. Offsets are at most 255 and accepted lengths at most five bytes. Four offset, length and value records plus a count require `4*(1+1+2)+1 = 17` bytes in a packed representation. For `k <= 4` slots, two ordered binary schemas and one unary schema admit at most `2*k*(k-1)+k <= 28` bindings before range checks. This excludes input text, parsing scratch, intent selection, state and result formatting.

For a replay batch of size `B`, take `B-r` primary and `r` replay windows with `0 < r < B`. For a stream with `N` windows and quota `q`, require `N >= q`. One epoch has `K = floor(N/q)` complete batches. Update index `s` (zero based) uses the permutation for epoch `floor(s/K)` starting at `q * (s mod K)`. This addresses the same windows after a restart. A run of `S` updates sees `S*r` replay windows. At most `B*(seq-1)` transitions contribute per update. With prompt weight `w` in [0,1], each reply target receives weight `1/(R+wP)` and each prompt target `w/(R+wP)` across the entire mixed batch of `R` reply and `P` prompt targets. Other positions have zero weight. Reject zero mass in this weighted objective.

The [picture binding study](models/planner-relations.md) fixes one candidate edge per predicted subject and maximizes the sum of positive relation margins over legal subsets. Every legal subset has disjoint source and target sets. Enumerating all target sets therefore includes its partition, and adding any compatible positive edge can only increase the score. For `n <= 6` subjects the bound is `n * 2^n <= 384` candidate checks. The bound covers selection after the integer forward pass. Type and target alternatives outside the candidate set remain unsearched. For integer logits of magnitude below 2^53 in Q24 units, each positive difference is below 2^54 and six margins sum to less than 2^57. Widening each operand to i128 before subtraction preserves even one-unit differences between candidate scores.

## Searching for a stage volunteer

The [stage trial](model-lab.md#a-fourth-volunteer-for-rehearsal) has five binary inputs. One of the 32 output cells sets the gaze after each cue. The final-act bit partitions the search into two sets of 65,536 half tables. A reveal forces the hand onto the prop, the gaze away and the cue history to empty. This gives each act a fixed entry state. The first two acts share one half table. The third uses the other. Shortest clean lengths and expected catches therefore add across the split.

For each half require that the opposite-side silk lesson succeeds and that neither one nor two silks at the prop suffice in any act. Find the shortest common route using breadth-first search. The four cartridges have the same hand and previous cue, so a product state needs at most 4 act values times 2 hand positions times 3 cue histories times 16 gaze patterns, or 384 states. The objective counts separate presses from Left, Right, A, Y and B. A clean common swap must advance all four. The emulator proves selected routes, while the host graph search establishes minimality in this input alphabet.

Retain the lowest expected catch count for each pair of shared and solo lengths. Combine the two frontiers, require at least nine solo presses and at most twelve expected catches for the full show, then maximize shared length followed by solo length. A missing common route would outrank a finite one. Break ties by fewer expected catches, fewer differences from the learned volunteer and finally the lower half-table bit patterns. The catch calculation solves the absorbing random-player equations in double precision. The two thresholds are design choices. Real players have no obligation to sample buttons uniformly.

The CLI checks combined inputs in a second search on the selected tables. It adds left or right with each of the three actions, for eleven distinct input choices. Direction changes the hand before the action in the same controller sample. The state bound stays at 384. The trainer optimized the separate-button metric only.

## Chat contacts

The optional [contact build](models/chat-cast.md) fits 19 linear topic scores on project-written examples. For each uppercase word use A = 1 through Z = 26 and zero boundary letters. Emit one hash per letter with its two neighbors, `(64 left + 17 center + right + 317) mod 1024`, and one word hash starting at zero, `h = (33 h + letter) mod 1024`. The largest recurrence before masking is 33,785. Collisions count once per input. A 30-cell draft with k nonempty words needs at least k - 1 spaces. It emits at most 31 features before deduplication.

For one topic let x be the binary feature vector and s = w dot x. Minimize half the squared norm of w plus 192 times the sum of hinge losses. A positive costs `max(0, 416 - s)`. Every other example, including a request outside all topics, costs `max(0, s)`. There is no bias. The target 416 leaves 160 points above the native acceptance floor before coefficient clipping. The finite-pass fit need not reach this target.

Start with zero weights and one zero dual variable per example. In file order add the signed constraint violation (416 - s for a positive, s otherwise) divided by the feature count to that variable and clip to [0, 192]. Add its actual change to every active weight for a positive, subtract for a negative. Stop after 64 passes or when the largest change in a whole pass falls below 0.001. Use 20 fractional bits and nearest rounding with ties away from zero. For at most 8,192 inputs, the weight magnitude is at most `8192 * 192` before scaling. A score plus the target in scaled units is bounded by `(31 * 8192 * 192 + 416) * 2^20 < 2^46`. The rounded division and the stopping test fit signed 64 bits. Round once more and clip to [-127, 127] for the cartridge.

The host control retains its averaged multiclass perceptron with 20 deterministic shuffled passes and a margin of four. At most 8,192 samples give 163,840 updates. The absolute current coefficient cannot exceed 163,840. Integrated magnitude is bounded by its square. Multiplying by 127 before rounding to nearest stays below 3.41 trillion, within signed 64 bits. Normalize by the largest absolute integrated coefficient, with a denominator of at least one.

For both models class zero is a fixed zero rival. A native dot product has magnitude at most 31 times 127 = 3,937. A difference of two scores fits signed 16 bits. The best score must reach 256 and exceed the runner-up by at least 96. Neither threshold is a calibrated probability.

LoROM bank $0A holds two 64-record dialogue sets from $B000, each record two 30-cell lines and four pad bytes. Commands start at $D000, with at most 127 records of 32 bytes plus a terminator. Mara uses 32 palette bytes and 768 tile bytes at $E000. Bank $0B at $B000 holds 1,024 rows of 20 signed bytes. The last coefficient is at $FFFF. Bank $0C at $B000 holds the 65816 dispatcher and scorer. Installation checks for vacant bytes before writing. The original projection payloads remain in place.

Editor work stays within $0610 to $077F below the map at $0800. Chat-only state uses $7E:33F0 to $7E:33F7 and three 80-byte slots from $7E:3A00 to $7E:3AEF, below the first KV region at $7E:4000. Calculator reuse stores value plus one, reserving zero for unavailable. Only an unsigned result of 0 to 99 with zero remainder can be reused. The existing operand and product bounds still apply.

## Quick tools on a chat cartridge

The keyboard already holds 30 tiles in WRAM. On X, the 5A22 reads those directly. Each recognized calculator word has at least two letters, so at most ten words with separators fit. Values 0 through 99 are distinct from the operator codes, which start at 100. The parser consumes the entire request before publishing a result. Sum fits one byte (198), absolute difference at most 99, product at most 9,801. For nonzero division the quotient fits 0 through 99 and the remainder is strictly smaller than the divisor. Division by zero takes a separate path. The multiplier and divider use $4202 through $4206 with eight and sixteen NOPs respectively before reading results. Decimal rendering needs at most four digit pushes. A sign flag and unsigned magnitude avoid any signed-byte interpretation.

The separate index stores one 64-bit set of matching reference cards per word. For letters 1 through 26 use bucket `32 * (first - 1) + second` with zero for a missing second letter. The maximum index is 826 and the 832 little-endian 16-bit offsets consume 1,664 bytes. Records encode a nonzero suffix length plus one, the suffix tiles and eight mask bytes. A length byte of 1 represents the empty suffix. Zero ends a bucket and the final byte of the 6,000-byte region guards a word read. A lookup compares the full suffix, then intersects four 16-bit words. Ignored words leave all bits set. Unknown words return zero. Only a single remaining bit selects an answer. Each card occupies 32 bytes, with 30 text tiles. Bank 14 reserves 210 + 2,048 + 1,664 + 6,000 = 9,922 bytes for labels, cards, directory and records.

Editor scratch uses $0500 through $053f and $0580 through $059a. The neighboring controller history at $0540 and starter index at $0548 stay intact. The answer starts at $0500. The seven-byte receipt at $0520 stores operation, ordered operands, little-endian magnitude, sign and remainder. $0527 identifies a normal result, zero divisor, card or refusal. $0528 holds the one-based card number and $0529 holds the eight candidate bytes. The next edit clears the result. Neither quick operation writes conversation state or executes a generated command.

### Reuse the fixed chat prefix

For a causal model, the state at position `i` depends only on IDs 0 through `i`, their positions, weights and arithmetic. The Quick build runs the same packed integer model on the fixed role prefix `User:` including BOS. It stores no draft, answer, logits or following space. Encoding the full prompt can merge across a text boundary, so the cartridge compares all `n` token IDs after live tokenization. It starts at zero on a mismatch or if the prompt has at most `n` positions. The final prompt position must always run live to generate the first decision.

Each position contributes 34 key and 34 value bytes per layer. A length, byte stride and up to seven little-endian IDs cost 18 bytes. Bank 14 reserves another `5 * 7 * 68 = 2,380` bytes. In layer `l`, position `p` begins at byte `18 + 68 * (n*l + p)`. The maximum exclusive end is 2,398. The packer bounds the table to a single LoROM bank. With the pinned tokenizer, six IDs occupy 2,040 KV bytes and replace 30 layer evaluations. Five mode-zero DMA transfers write 408 bytes each through $2180 to $7E4000, $7E8400, $7F0000, $7F4400 and $7F8800. The ordinary cache absorbs them with no extra positions. The restored count at $7E33EE takes two bytes.

For a prompt of length `P` and `D` generated decisions, the model uses `P + D - 1` positions. A hit saves exactly `n` forward passes per turn. The remaining attention still reads those keys and values. For HEY, 9 prompt IDs and 38 decisions use 46 positions. Six restored positions leave three live passes through the first decision and 37 more through EOS. The [paired emulator comparison](models/chat-v1.md#quick-mode) checks every cache byte against a cold reference and reports layer traces only for passes actually executed.

## Sparse intent scores

The [intent study](models/tool-intent.md) accepts 1 to 256 printable ASCII bytes. Lowercase ASCII letters. Collapse each digit run to ASCII `0` in masked mode. Range mode maps a leading zero to `0`, then maps 1 through 10, 11 through 99, 100, 101 through 600 and larger values to `1` through `5` respectively. Accumulate with `v = min(601, 10*v + digit)`. The largest intermediate is 6,019. These bins preserve evidence about tool limits. They never reconstruct an operand.

Hash three types of feature. Tag 1 covers alphanumeric runs and single punctuation tokens, skipping spaces. Tag 2 covers adjacent tokens joined with a zero byte. Tag 3 covers every three-byte window of the normalized bytes including spaces, after adding a single byte 1 at the start and 2 at the end. Begin with `s = 0x811c XOR tag`. For each byte `b`, set `s = rotl16(((s XOR b) * 257) mod 65536, 5)`. Use bucket `(s XOR (s >> 11)) AND 2047`. All instances of a bucket contribute once, including collisions between feature types. Add bias ID 2048 once.

For normalized length `n`, at most `n + (n-1) + n + 1 = 3n <= 768` IDs contribute. The four rows of 2,049 signed bytes cost 8,196 bytes. Exclude -128. Each signed score has magnitude at most `768 * 127 = 97,536`. The 65816 sign extends each coefficient and adds with carry into a pair of 16-bit words. Compare signed high words then unsigned low words. Tied maxima select no call. A prehashed stress case forces both extrema, a one-point gap and a separate tied maximum.

Training makes eight shuffled passes over at most 16,384 rows. Break training ties by lowest class index. On errors add one to each active coefficient in the true row and subtract one in the predicted row. At step count `T <= 131072`, each magnitude is at most `T` and each training score fits i32 at `768*T <= 100663296`. Sum post-update coefficient states in i64. Each sum `a` has magnitude at most `T^2`. With `M = max(1, max(abs(a)))` over the matrix, quantize as `sign(a) * floor((127*abs(a) + floor(M/2))/M)`. The common averaging denominator cancels and the numerator is below 2^42.

The raw diagnostic uses a 257-byte bitmap (2,049 live bits and seven zero padding bits) and 259 bytes for normalized text, boundaries and one spare byte. For up to 128 requests, score and decision receipts occupy 2,304 bytes at $7E:0400, while bitmap receipts occupy up to 32,896 bytes at $7E:4000 through $7E:C07F. These diagnostic copies do not constitute a live terminal memory budget. Each fixture includes at most 4,096 raw request bytes or 10,000 precomputed 16-bit IDs plus one 16-bit length per request.

## Cold-boot model CRC-16 tables

`src/model_crc.inc` computes CRC-16/CCITT-FALSE (polynomial `$1021`, initial value `$ffff`, no final XOR) across contiguous LoROM model banks using split 256-entry high-byte (`crc16_hi`) and low-byte (`crc16_lo`) lookup tables. The two tables occupy 512 bytes of ROM in bank 0 (fetched via bank `$80` when `FASTROM` is enabled with `MEMSEL = 1`). For each input byte `b`, index `idx = b XOR crc_hi`, then `crc_hi' = crc16_hi[idx] XOR crc_lo` and `crc_lo' = crc16_lo[idx]`. The recurrence is algebraically identical to eight shifts and conditional `$1021` XORs (`model_crc_slice_bitwise`) for all 256 byte values and all 65,536 prior states.

`model_crc_slice` unrolls four bytes per loop iteration and requires `[Y, CRC_END)` to be a nonzero multiple of 4 bytes within a single 32 KiB LoROM bank (`$8000` through `$ffff`, with `CRC_END = $0000` after wrap for a full bank). Over the 13 stock model banks (banks 1 through 13, `13 * 32,768 = 425,984` bytes = 416 KiB), direct page stays at `$0000` (`CRC_L = $00`, `CRC_H = $01`, `CRC_END = $02..$03`, `CUR_BANK = $04`, `BANKS_LEFT = $05`), and the `BOOT_TITLE_FIRST` VBlank NMI handler saves and restores 16-bit A/X/Y, DBR and D so table lookups remain interrupt-safe while the title screen and joypad polling stay live. See the [cold-boot field measurements](verification.md#cold-boot-first-visible-picture-fields-and-416-kib-model-crc). Parity tier: emulator (verified against the bitwise 65816 loop and Rust `crc16_ccitt` on both Snes9x and Mesen-S; no real-hardware run has been recorded).

## Scene packing and VBlank master-clock bounds

`tile-spans` implements exact small dynamic programming (`fit_bounded`) over dirty tile indices in a 32-cell BG tilemap row, separating per-span address/setup cost `S` from per-cell transfer cost `b` (`clocks = count * S + width * b`, ties broken by fewer VRAM address writes). Bridging `G` unchanged cells reduces cost only when `G * b < S` and no forbidden register, page/bank or published-state boundary sits in the gap. For the worked example `S = 48`, `b = 16` on dirty cells `1, 2, 6, 7, 8, 20, 21, 30`, optimal spans `1..=8`, `20..=21`, `30..=30` cost 320 clocks against 512 for separate cell writes and 560 for a full 32-cell row.

NTSC 224-line VBlank spans scanlines 225 through 261 (`37 * 1,364 = 50,468` master clocks, safe cutoff `36 * 1,364 = 49,104` clocks before line 262); 239-line overscan VBlank spans scanlines 240 through 261 (`22 * 1,364 = 29,984` master clocks). Hardware DMA consumes 8 master clocks per byte excluding channel setup and DRAM refresh. Scene packing checks enforce: (1) explicit 64 KiB VRAM non-overlap, (2) lossless BG H/V flip reuse only when palette and priority bits match, (3) disjoint CGRAM indices for UI text inks and animated cosmetics, (4) OAM limits of at most 32 sprites and 34 eight-pixel slivers per scanline, and (5) strict VBlank priority order (`InputAckAndText` > `WorldCue` > `Cosmetic`) with epoch-checked deferral of oversized cosmetics before any missed input or deadline overrun.

On **A Good Measure** (`25-good-measure.sfc`, 256 KiB SlowROM, 0 B SRAM), the explicit memory budgets are:
- **VRAM (64 KiB):** BG1 map `$0000..$07ff` (2,048 B), 831 4bpp BG tiles `$2000..$87df` (26,592 B), 160 4bpp OBJ crowd tiles `$c000..$d3ff` (5,120 B) = 33,760 B used (31,776 B free, zero overlap).
- **OAM:** 12 backyard neighbor sprites (`16x16`), worst-case at most 12 sprites and 24 eight-pixel slivers per scanline (within 32 sprites / 34 slivers).
- **ARAM (64 KiB):** 43,464 B driver + 11 BRR samples from `$0200`, 578 B compiled song image at `$1400`, 2,048 B 64 ms echo buffer at `$c000` = 46,090 B used (19,446 B headroom).
- **WRAM (volatile session only):** `$0000..$0cff` (3,328 B covering direct page, stack `$0100..$01ff`, recipe/stage log, 4-song ring `BOOK` at `$0400`, draft backup `$04c0`, 578 B `SONG` at `$0500`, 576 B `PANEL` at `$0800`, 544 B `OAM` at `$0a40`, and `LINEBUF` at `$0c60`), zero SRAM. See the [measured VBlank scanline receipts](verification.md#scene-packing-and-worst-frame-vblank-budgets). Parity tier: emulator.

## 4 MiB HiROM and 6 MiB ExHiROM boards (#105, D24)

Custom models exceeding the stock 512 KiB LoROM ceiling use two plain period cartridge boards with 32 KiB battery SRAM (`$FFD6 = $02`, `$FFD8 = $05`, `$FFD9 = $01`):

1. **4 MiB HiROM (`cfg/hirom4m.cfg`, map `$21` SlowROM / `$31` FastROM, `$FFD7 = $0C`):** 64 contiguous 64 KiB ROM banks at `$C0-$FF:0000-$FFFF` (FastROM when `MEMSEL = 1`; SlowROM mirror at `$40-$7D:0000-$FFFF`), with upper-half system mirrors at `$00-$3F:8000-$FFFF` and `$80-$BF:8000-$FFFF` (file offset `((bank & $3F) << 16) | addr`). Header sits at `$00:FFC0` (file `0x00FFC0`) and vectors at `0x00FFE0`. Checksum is the 16-bit byte sum over all `4,194,304` bytes with complement `checksum XOR $FFFF`. The 32 KiB battery SRAM maps as four non-aliasing 8 KiB banks at `$B0-$B3:6000-$7FFF` (mirrored at `$30-$33:6000-$7FFF` and wrapping at `$B4:6000`). A 512 KiB FastROM LoROM (`$30`) maps cleanly onto the upper 32 KiB of HiROM banks `$C0-$CF` (`file b * 0x10000 + 0x8000`), preserving `$80-$8F:8000-$FFFF` execution and leaving 3.5 MiB free in `$C0-$CF:0000-$7FFF` and `$D0-$FF:0000-$FFFF`.
2. **6 MiB ExHiROM (`cfg/exhirom6m.cfg`, map `$25` SlowROM / `$35` FastROM, `$FFD7 = $0D`, D24 commercial ceiling):** inverted `A23` selects the lower 4 MiB (`0x000000..0x3FFFFF`) in banks `$80-$FF` (`$C0-$FF:0000-$FFFF` linear and `$80-$BF:8000-$FFFF` system mirror, FastROM when `MEMSEL = 1`) and the upper 2 MiB (`0x400000..0x5FFFFF`) in SlowROM banks `$00-$7D` (`$40-$5F:0000-$FFFF` linear, mirrored at `$60-$7D`, and `$00-$1F:8000-$FFFF` system mirror). Reset executes at `$00:8000` (file `0x408000`), enables `MEMSEL` (`$420D`), and jumps via `JML` into `$80:8000` (`FASTCODE`, file `0x008000`). Header sits at `$00:FFC0` (file `0x40FFC0`). Unused ROM bytes fill with `$FF` and `FASTHEADER`/`FASTVECTORS` mirror the 64-byte header at `0x00FFC0` so emulators scoring file offset 0 before ExHiROM detection never mistake an unheadered 6 MiB image for a 512-byte copier header. Because the upper 2 MiB mirrors twice inside the 8 MiB address space, the standard 16-bit checksum is `sum(rom[0..4MiB]) + 2 * sum(rom[4MiB..6MiB])`; zeroing `0x40FFDC..0x40FFDF` adds `$03FC` (or `$05FA` when the synchronized mirror header at `0x00FFDC..0x00FFDF` is also present). The 32 KiB battery SRAM maps at `$B0-$B3:6000-$7FFF` (wrapping at `$B4:6000`).

### FastROM packed-weight fetch cost: HiROM vs LoROM vs ExHiROM upper 2 MiB

For an unrolled, page-aligned 256-row by 192-column transposed packed-weight block (`49,152` bytes = 48 KiB, matching the 8-bit-indexed column layout in `src/bench_ternary.s`), one 64 KiB HiROM bank holds all 192 columns linearly at `$C1:4000-$FFFF` (crossing `$8000` inside one bank) with zero bank switches (`abs,X` with 8-bit `X`: 4 FastROM cycles = 24 master clocks per byte before DRAM refresh and row store). One 32 KiB LoROM bank holds at most 128 columns (`32,768` bytes), forcing either two DBR reloads per row (`512` switches across 256 rows) or 24-bit long indexing (`long,X`: 5 FastROM cycles = 30 master clocks per byte, +6 master clocks per byte). Reading the same 48 KiB linearly from ExHiROM's upper 2 MiB (`$41:4000-$FFFF`) keeps zero switches while paying SlowROM data timing (+2 master clocks per byte per D24). With 16-bit `X` (`REP #$10`), 65816 `abs,X` always incurs an extra internal cycle (5 cycles = 30 master clocks, matching `long,X`), so wide linear loops must use 8-bit column indexing to realize the 4-cycle `abs,X` advantage. See [dual-core H/V clock measurements](verification.md#4-mib-hirom-6-mib-exhirom-and-packed-weight-fetch-cost). Parity tier: emulator.

## Native ternary recurrent token kernels and H1 cost bounds (#87)

`src/bench_recurrent.s` implements a complete Harbor-2-class ternary recurrent token (`d = 96`, `ff = 192`, `E = 4` routed FFN experts with 1 active expert per layer, `V = 256` untied ternary head, hashed bigram and trigram ROM n-gram embeddings) on the 4 MiB FastROM HiROM board (`cfg/hirom4m.cfg`, `$31`). Every kernel is 100% Mode-7 safe (zero writes to `$211B-$2120` or `$210D/$210E`), using 5A22 `$4202/$4203` unsigned 8x8 multiplies with >= 8 CPU cycles elapsed before reading `$4216/$4217`.

### Fixed-point formats, bounds and ROM/WRAM layout

1. **T3 packed ternary weights (`{-1, 0, +1}^3` per byte):** 27 Gray-ordered patterns stored as pre-doubled byte offsets `0..52`, transposed column-major at 256-byte page stride in HiROM FastROM system banks `$81-$92:8000-$FFFF` (so one `DBR` reaches both FastROM weight codes at `$8000-$FFFF` and page-safe 64-byte-strided T3 lookup tables at `$1000-$1FFF` in the low 8 KiB WRAM mirror). Total vector L1 bias `sum |x_i|` is checked against `$8000` (`32,768`) during table construction, guaranteeing unsigned 16-bit accumulation (`max sum = 2 * sum |x_i| <= 65,534`) with a single `CLC` per row and zero per-group carries. Static power-of-two arithmetic right shifts (`3` for `d = 96`, `4` for `ff = 192`) replace dynamic per-row block-float rescaling.
2. **Hashed n-gram + token embedding (`d = 96`):** 256-row int8 tables in linear FastROM banks `$C1-$C3:0000-$5FFF` (`24,576 B` each). Bigram bucket `((prev1 * 73) XOR (cur * 131) XOR $5A) AND $FF`; trigram bucket `((prev2 * 37) XOR bigram_bucket XOR $FF) AND $FF`; `x[c] = (emb[cur][c] << 2) + bi[b2][c] + tri[b3][c]`, bounded in `[-768, 762]`.
3. **Token shift, static RMSNorm, minGRU update and ReLU^2:**
   - Token shift mixes `x_prev[c] + mu_c * (x[c] - x_prev[c])` with static `mu = 1/2` on even channels and `3/4` on odd channels (pure arithmetic shifts, no multiplies).
   - Static RMSNorm squares `min(127, |x[c]| >> 3)` through a 128-entry ROM `u16` square table (`sum_sq <= 96 * 16,129 = 1,548,384 < 2^21`), indexes a 256-entry ROM `inv_rms` table at `min(255, sum_sq >> 13)`, and quantizes each channel via `(min(255, |x[c]| >> 2) * inv_rms) >> 8` clamped to `[-127, 127]`.
   - minGRU-style gated update maps `clamp(z_raw[c] >> 2, -128..127) + 128` through a 256-entry ROM sigmoid table (`z in 1..254`, `1 - z = 255 - z`) and computes `h_new[c] = sat16(smul(h_prev[c], 255 - z) + smul(v[c], z))`, where `smul(val, w)` splits `|val|` into low/high bytes through `$4202/$4203` (`p_hi + (p_lo >> 8)` with original sign, skipping the high multiply when `|val| < 256`).
   - ReLU^2 quantizes positive FFN channels via a 128-entry ROM table `min(127, (m * m) >> 7)` on `m = min(127, u >> 2)`.
   - Optional static-scale int8 attention head (`64` keys x `16` lanes = `1,024` lane products, `|Q|, |K| <= 45` so `|dot| <= 32,400 < 32,768`) uses 5A22 signed 8x8 multiplies, a 256-entry ROM `exp` table on `clamp((score - max) >> 4, -255..0) + 255`, and static `>> 4` value accumulation in long WRAM (`$7E:2000..$7E:27FF`).
4. **Low 8 KiB WRAM mirror budget (`$0000..$1FFF`, declared layout; `recurrent-bench` checks only that the nine declared sizes sum to 8,192 B):** `$0000-$00FF` DP & 28 atomic 7-byte stamps (256 B), `$0100-$01FF` hardware stack with canary `$AC35` at `$01B0` (256 B), `$0200-$02FF` VBlank VRAM DMA shadow (256 B), `$0300-$03FF` quantized input vector & token history (256 B), `$0400-$06FF` residual/temp/attention scratch (768 B), `$0700-$09FF` 2-layer persistent recurrent state `h + x_prev` (768 B, fits < 1 KiB battery SRAM), `$0A00-$0BFF` 256 signed 16-bit logits / FFN hidden (512 B), `$0C00-$0FFF` free headroom (1,024 B), and `$1000-$1FFF` page-safe T3 tables up to width 192 (4,096 B).
5. **H1 additive cost model:** `clocks_proj(R, C) = C * c_build + R * (C * c_w + c_row)` where `c_w = (T(96, 192) - T(96, 96)) / (96 * 96)` and `c_row = T(96, 96) / 96 - 96 * c_w`, fitted strictly from isolated layer-0 stamps and checked on held-out shapes and independent activation/code traces. See [dual-core Snes9x and Mesen-S go/no-go receipts](verification.md#native-ternary-recurrent-token-go-no-go-87). Parity tier: emulator.

## Model package integer scaling and 7-family cartridge arithmetic (#104)

`tools/model_pkg.rs`, `tools/tokens4snes-cli/src/pkg_cart.rs`, and `src/pkg_runtime.s` define the `t4s-pkg-v1` model package contract across seven model families (`0`: `stock-transformer`, `1`: `recurrent-text`, `2`: `picture-planner`, `3`: `critic`, `4`: `speech-frontend`, `5`: `decision-policy`, `6`: `song-writer`) behind the `src/story_runtime.inc` kit ABI (see [docs/models/model-package.md](models/model-package.md)).

1. **Per-row integer scaling (`row_scale_u16_u8`, 3 bytes per row):** every ternary (`t3_gray`) or signed-byte (`i8`) projection layer may attach a per-row scale tensor storing unsigned 16-bit numerator `num in 1..=65535` (LE) and right-shift `shift in 0..=24`. For signed 32-bit dot accumulator `acc`, `scale_acc32_to_i16` computes the exact 48-bit two's-complement product `prod = acc * num` via 5A22 `$4202/$4203` hardware 8x8 unsigned multiplies, applies the manifest's declared rounding contract (`0`: `half-up-carry` `#94`, `(prod + 2^(shift-1)) >> shift` realized via final shift carry-out `ADC #0`; `1`: `half-even`, tracking sticky bits shifted out prior to the final shift; `2`: `floor-shift`, arithmetic right shift), and saturates the result to signed 16-bit `[-32768, 32767]`.
2. **Pre-pack accumulator bounds (`model check`):** before `pack` runs, `model check` enforces exact shape and worst-case bounds per layer:
   - `t3_gray` projections require `cols` divisible by `3`, every weight byte even in `0..=52`, and `cols * 127 <= accum_bound <= 32767` (signed 16-bit T3 accumulator ceiling).
   - `i8` projections require `cols * 127 * 127 <= accum_bound <= max_signed(accum_bits)` (with `accum_bits in {16, 24, 32}`).
   - Every scaled row verifies `(accum_bound * num) >> shift <= i32::MAX`.
3. **Output packing and family arithmetic:** command/prosody/event heads pack signed 16-bit logits to unsigned bytes via `clamp((logit >> 2) + 128, 0..255)`. `critic` emits signed 16-bit score plus accept bit `1` iff `score >= threshold_i16`. `decision-policy` emits `argmax` action index plus signed 16-bit top-2 margin `best_logit - second_best_logit`. `speech-frontend` pairs a direct `(phone << 1) | is_end` duration-table lookup with an `i8` prosody head. All kernels are 100% Mode-7 safe and match `eval_package_ref` byte for byte on both Snes9x and Mesen-S (see [model package dual-core receipts](verification.md#model-package-contract-and-7-family-cartridge-runtime-104)). Parity tier: emulator.

## Native paired query-head shared K/V study (#45)

`src/bench_paired_kv.s` and `paired-kv-bench` compare the canonical serial two-head loop (reading each 68-byte packed KV slot at `$7E:4000+` twice per pair) against a paired shared-K/V loop that reads each K byte, V byte, and scale header once per pair, reuses `$4202` (`|K|` and `|V|`) across both adjacent query heads, and stages both heads' score/probability arrays, scale copies, and 32-bit AV accumulators inside the exact 1,600-byte `$7F:D600..$7F:DC3F` workspace (`src/paired_placement.inc`, vs 800 B serial). Both paths implement exact `ref_model::qk_score_q6`, `softmax_u8_lut` (768-entry LUT), `av_pw`, `rshift_round_signed`, and `clamp_i16` and match the Rust reference bit for bit across `n = 1, 50, 256` including exact K ties, zero-scale K/V slots, and exponent spread.

At `n = 256`, sharing K/V loads halves logical KV reads (`10,240 -> 5,120` B per pair, 2.00x reduction) while cutting total 2-head master clocks by only **4.71% on SlowROM (`$20`)** and **4.54% on FastROM (`$30`)** (both quiet and under live Mode 1 + VBlank NMI + joypad polling), because per-key 32-bit softmax division, `qk_score_q6`/`av_pw` rescaling, 5A22 multiply waits, and bank-`$7F` 24-bit long workspace writes dominate over the saved 5,120 KV byte fetches. **Decision (`#45`):** keep the simpler serial path (`800 B` peak live scratch, zero `$7F` long-workspace contention) as the stock default and retain `paired-kv-bench` as a dual-core CI receipt. See [paired K/V dual-core receipts](verification.md#native-paired-query-head-shared-kv-benchmark-45). Parity tier: emulator.

## Low-rank binary projection host screen (#180)

`lowrank-screen` evaluates an original LittleBit/LittleBit-2-inspired signed binary factor projection (`sign(A), sign(B)` with unrotated vs joint Walsh-Hadamard/orthogonal rotation before sign quantization, `r in {4, 8, 12, 16, 24, 32}`) on a `192 x 96` FFN matrix against measured packed T3 ternary (`#87`), a narrower half-width T3 control, and a same-layer lower-rank int8 factor control (`r = 8, 16`), evaluated on a frozen trace of 48 ordinary inputs plus 32 near-identical paired decision-changing clues. Complete cartridge accounting charges factor bitstreams, all 16-bit `(rows + cols + r) * 2` scales (`584..640 B`), alignment/metadata, intermediate rank WRAM, and two-pass H1 clocks. Even with joint orthogonal rotation (`rot-bin r = 32`, `1,856 B` ROM, `359,322` predicted clocks, `117` latent clamps), clue RMSE is `7.88` (1.57x worse than full T3 ternary's `5.01` with `0` clamps) and paired clue-flip preservation drops from `93.8%` to `90.6%`, while same-layer `i8-lowrank r = 8` (`2,944 B`) already reaches `5.97` clue RMSE and `93.8%` flip agreement. **Stop-rule verdict (`#180`):** **STOP** at the host gate; keep measured packed ternary and do not add a two-pass low-rank binary 65816 kernel. Parity tier: host screening study.

## Recurrent ternary trainer, MoE routing, lookup memory, and P1/P2 packing bounds (#130, #131, #132, #133)

`tools/tokens4snes-train/src/recurrent.rs` adds the `recurrent` model family alongside the stock llama2.c transformer (`model.rs`), combining token-shift gated linear recurrence (`minGRU`), optional 3- or 4-tap Canon causal convolutions with residuals before the mixer and FFN, an optional hybrid middle-layer recall head (`GatedDelta` associative matrix `S_t = alpha_t * S_{t-1} + beta_t * (v_t - S_{t-1} k_t) k_t^T` vs `WindowAttn` control for E4), lookup memory arms (`HashedNgram`, `TokenIndexedUp`, `BigramIndexedUp`, `LookupExperts(4)`, and `NgramAndTokenUp` for E5 `#132`), hard top-1 routed MoE FFN with nested member dropout across pools `2, 4, 8` (`#131`), fixed-size state export/import (`T4SRST01`, `#145`), and direct `t4s-pkg-v1` export (`#104`). `fit.rs` (`model-fit`) prices stored vs active weights across `--experts` and `t3`/`t4`/`t5-p1`/`t5-p2`.

The no-recall and delta variants retain `T4SRST01`. A window also needs its keys and values. `T4SRST02` reserves `window` rows of finite f32 entries, each containing `dim` keys followed by `dim` values. Rows run oldest first with zero padding after the live rows. A final little-endian u32 counts live rows and cannot exceed the window. At width 12 on the two-layer E4 fixture the base state takes 900 bytes. A 6 by 6 delta matrix adds 144 bytes. A window adds `4 + 2 * window * 12 * 4` bytes, giving 2,440 or 7,048 bytes for 16 or 64 slots. These are serialized host sizes. The query is appended before attention, so a value at distance `d` is visible for `d < window` and its preceding key for `d + 1 < window`.

The host packed scorer uses integer projections and float recurrent state. At the mixer, FFN and final projection it computes `x[i] * (mean(x^2) + 1e-5)^(-1/2) * gain[i]` using the corresponding learned gain. The float and packed routers see the same normalized pre-FFN input. Their flip count isolates the router projection given that input. The scorer rejects unsupported Canon taps and recall heads. It establishes no fixed-point state bound or cartridge parity.

Integer packing bounds enforced by `quantize_ternary_row`, `quantize_act_for_pack`, and `packed_int_matvec` (`#133`):
1. **Global ternary L1 guard (`t3`, `t4`, `t5-p1`, `t5-p2`):** activation total L1 `sum |x_i| < 32,768` and signed per-row dot accumulator `|acc| <= 32,767`.
2. **Five-per-byte P1 (`t5-p1`, 8-bit group accumulator):** every 5-element activation group is scaled and trimmed so `sum_{j=0..4} |x_{5g+j}| <= 127`; unclipped vectors exceeding 127 are rejected by `packed_int_matvec`.
3. **Five-per-byte P2 (`t5-p2`, two-zeros-in-five weight constraint):** every 5-trit weight group is projected by zeroing its smallest-magnitude entries until at least 2 of the 5 trits are `0`; groups with fewer than 2 zeros are rejected by `packed_int_matvec`. Parity tier: host trainer and integer reference (large-scale GPU runs on permitted corpora and the final 4-vs-5 packing decision `#171` remain open).

## Native fast picture planner and pairwise relation scorer (#73)

`src/bench_planner.s`, `tools/tokens4snes-cli/src/planner_cart.rs`, and `tools/tokens4snes-train/src/planner/pair_rel.rs` define the Mode-7-safe integer picture planner and directional pairwise source-target relation scorer for `t4s-pkg-v1` family `2` (`picture-planner`):

1. **Collision-free DJB16 feature hashing and concept voting:** `djb_step(h, b) = ((h << 5) + h) XOR b` in 16-bit arithmetic (`h0 = 5381`), folded `(h XOR (h >> 8)) & $FF`. Buckets `0..22` are reserved exclusively for WordNet/synonym concept class unigrams (`0..31` never collided with unigrams or bigrams; all `U`/`B`/`D` hashes apply `if b < 32 { b |= 32 }`). Active embeddings `EMB[256][24]` (`6,144 B`, `i8`) sum into signed 16-bit accumulators (bounded by `<= 32 * 127 = 4,064`, arithmetic right shift `>> 1`, clamped `[-127, 127]`). Presence votes `VT[256][23]` (`5,888 B`, `i8`) max-pool over active buckets using `-256` (`$FF00`) as an overflow-free sentinel before adding `VBIAS[23]` (`i16`).
2. **Multiply-free T3 hidden and head layers (`H = 24`, `104` heads):** `W1_T3[24][8]` (`192 B`) and `WHEAD_T3[104][8]` (`832 B`) store pre-doubled base-3 indices `0, 2, ..., 52` (`3` trits/byte, `8` groups of `3`), evaluated via 8 x 27-entry `i16` lookup tables in WRAM `$0600..$07FF` (`512 B`, max group magnitude `3 * 127 = 381`, max 8-group dot `3,048`, guaranteed inside signed 16-bit with `i16` biases in `[-12000, 12000]`). Hidden ReLU activations right-shift by `3` (`>> 3`, clamped `0..127`). Zero writes to `$211B-$2120` or `$4202/$4203`.
3. **Directional pairwise source-target relation scorer (`PAIR_W[5][128]` = `640 B`, `PAIR_D[5][8]` = `40 B`, `PAIR_B[5]` = `10 B`):** localizes each present concept in the caption using learned `VT` scores, then hashes directional order/distance (`F`/`R`), intervening concept count, intervening unigrams/bigrams, and trailing reversed-clause tokens (`A`/`B`/`Q`, catching reversed clauses such as `A LOG WITH A TORTOISE ON IT`) into a 128-bit pair bitset (`djb_fold7`) plus 8 structural `{-2, 0, +2}` features (multiplied by shift/negate). The host trainer's full-scale scorer (`tools/tokens4snes-train/src/planner/pair_rel.rs`) uses `512` sparse buckets and `12` dense features (`2,680 B` total, exact `i64`/`i128` Q24 integer margins).
4. **Legality-masked decode and 108-byte Scene Composer bridge:** masks `kit`, `gallery`, `time` (moon forces night, sun excludes night), kit-valid concepts (at most `6`, moon/sun mutual exclusion, `sum(count) <= 8`), non-chaining legal `(source, rel, target)` edges, and outdoor `near_water`, emitting both the canonical typed `Plan` at `$0500` and the exact 108-byte Scene Composer WRAM record at `$0540`. Total Bank 1 ROM footprint is `16,896 B` (`~16.5 KiB`) and peak WRAM is `$0000..$07FF` (`2 KiB`). See [fast picture planner receipts](verification.md#fast-picture-planner-pairwise-relations-and-native-65816-replay-73). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Picture critic exact checklist and learned tie-breaker (#75)

`src/bench_critic.s` and `tools/tokens4snes-cli/src/composer_critic.rs` run an exact caption-fit checklist invariant checker before a compact multiply-free `t4s-pkg-v1` family `3` (`critic`) learned tie-breaker, with zero writes to `$211B-$2120` or `$4202/$4203` (Mode-7 safe):

1. **Exact checklist invariant gate (`legal in {0, 1}`, 8 defect classes):** inspects each 256-byte `CritScene` record (`plan_items[6]`, `plan_rels[4]`, `objs[8]`, PPU limits, BGR555 luminance statistics) using pure 16-bit integer adds, shifts, and comparisons:
   - Planned subjects and exact counts (`DEF_MISSING_SUBJ`), rejecting unrequested substitutions and fallback signs (`DEF_FALLBACK_SIGN`, priority `120`).
   - Planned binary (`R_ON`, `R_BY`, `R_IN`, `R_UNDER`) and setting (`R_NEARWATER`) relations checked directly against placed geometry (`DEF_PLAN_REL`), catching dropped or reversed relations even when composer-internal relation lists are cleared.
   - Readable non-clipped sizes (`DEF_CLIPPED`): visible box inside `[0, 256) x [0, 160)` at least `8 x 8` px and at least `75%` of each axis (`w - (w >> 2)`, `h - (h >> 2)`), plus `opaque_px >= 8` (32 pixels).
   - BGR555 contrast and H6 night-ramp separation (`DEF_CONTRAST`): exact integer luminance `L(bgr555) = 299*R + 587*G + 114*B` in `0..=31000`, rejecting black-merged ramps (`>= 2` distinct used palette entries at `0x0000` or all used colors `<= 900`), ramp span `< 2400` for multi-color subjects, or figure-ground contrast `< 2000`.
   - SNES PPU hardware limits (`DEF_SNES_LIMITS`): `<= 128` OAM entries, `<= 32` sprites per scanline, `<= 34` 8x8 sprite slivers per scanline, valid BG/OBJ VRAM tile indices, and 15-bit CGRAM entries.
   - Severe unrelated subject overlap (`DEF_OVERLAP`: `ow > (min_w >> 1)` and `oh > (min_h >> 1)`) and grounding (`DEF_GROUND`).
   - Illegal scenes cap `exact_score <= 35` (`<= 15` on fallback-sign substitution or PPU overflow); legal scenes score `55..=100` from soft thirds, horizon, seam, repeat, balance, and edge terms.
2. **Multiply-free T3Gray tie-break critic (`18 -> 15 ReLU -> 1`, `127 B` ROM weights):** extracts `18` quantized `i8` scene features (`[-127, 127]`) natively in 65816, runs `WHID_T3[15][6]` (`90 B`, `6` groups of `3`, ReLU + `>> 3`, max accumulator `18 * 127 + 256 = 2,542`, guaranteed in signed 16-bit) and `WSCORE_T3[1][5]` (`5 B`, `5` groups of `3`, clamped to `[-2048, 2048]`) via WRAM lookup tables at `$1200..$1343` (`324 B`).
3. **Hard legality gate:** illegal scenes receive `final_rank = -32000 + exact_score` (`[-32000, -31965]`); legal scenes receive `final_rank = exact_score * 64 + pref_score` (`[1472, 8448]`). Thus no illegal scene can ever outrank any legal scene regardless of learned preference score. See [picture critic dual-core receipts](verification.md#picture-critic-planted-defect-benchmark-and-native-65816-replay-75). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Shape-program writer, bounded `.shp` bytecode, and native 65816 4bpp rasterizer (#74)

`src/bench_shape.s` and `tools/tokens4snes-cli/src/shape_dsl.rs` define an open-ended, multiply-free `T3Gray` neural shape-program writer (`t4s-pkg-v1` family `2`, `7,064 B` ROM weights, zero writes to `$211B-$2120` or `$4202/$4203`) coupled to a fail-closed `.shp` drawing grammar and native 65816 32x32 4bpp SNES tile rasterizer:

1. **Bounded `.shp` bytecode grammar (`<= 128 B`, `<= 24` primitives, `< 256` token vocabulary):** opcodes `OP_END (0x00)`, `OP_PAL (0x01 <slot:0..2> <ramp:0..7>)`, `OP_PART (0x02 <tag:0..15>)`, `OP_RECT (0x03 <col:1..15> <x> <y> <w> <h>)`, `OP_ELLIPSE (0x04 <col:1..15> <cx> <cy> <rx> <ry>)`, `OP_POLY3 (0x05 <col:1..15> <x0..y2>)`, `OP_LINE (0x06 <col:1..15> <x0..y1>)`, `OP_DOT (0x07 <col:1..15> <x> <y>)`, and `OP_ERASE_RECT (0x08 <x> <y> <w> <h>)`. Eight period 1991-1995 BGR555 4-step hue-shifted material ramps (`FUR_WARM`, `SCALE_TEAL`, `WOOD_OAK`, `STONE_SLATE`, `BRASS_GOLD`, `LEAF_PINE`, `CLAY_RED`, `CREAM_SAIL`) map to palette slots `0..2` (`1..12`), with neutral accents `13..15` (`COL_INK`, `COL_GLINT`, `COL_GOLD_SPARK`), all H6-safe with monotonic luminance steps. `ShapeAutomaton` rejects empty programs, missing `OP_END`, zero primitives, out-of-range colors/slots/ramps/coordinates, or `> 24` primitives fail-closed before rasterization.
2. **Open-ended role-aware caption encoding (`256` buckets = `32 B` bitset, zero closed subject catalog):** splits arbitrary 64-byte ASCII text on syntactic connector `WITH`/`HAS`, hashing whole words, prefix/suffix 3-grams, and strictly intra-clause bigrams (never crossing `WITH`/`HAS`) into non-colliding head buckets `1..127` and modifier buckets `128..255` (intercept bucket `0`).
3. **Multiply-free `T3Gray` compositional writer (`EMB[256][24]` = `6,144 B`, `W1_T3[36][8]` = `288 B`, `B1[36]` = `72 B`, `WHEAD_T3[40][12]` = `480 B`, `BHEAD[40]` = `80 B`, total `7,064 B`):** projects the head stream (`0..11`) and modifier residual stream (`12..35`) through signed 16-bit WRAM T3 LUTs (`$1600..$1887`, max layer-1 dot `24 * 127 = 3,048`, ReLU `>> 1` clamped `0..127`, max layer-2 dot `36 * 127 = 4,572`, guaranteed inside signed 16-bit) into 40 logits spanning 8 compositional geometry slots (`8 * 8 * 4^6 = 262,144` valid `.shp` combinations, zero stored subject templates).
4. **Native Mode-7-safe 65816 32x32 rasterizer, outline cleanup, and 4bpp tile packer:** draws all primitives into WRAM `$1000..$13FF` (`1,024 B`) using pure 65816 shift-add integer arithmetic (`mul_u8_u8` for ellipses with `rx, ry <= 12` so `dx^2 * ry^2 <= 20,736 <= 65,535`; `mul_s8_s8` for signed triangle half-space cross products; integer Bresenham for lines), promotes exposed 4-connected interior pixels on the canvas perimeter to each slot's dark outline step, and packs the 4x4 grid into `16` 4bpp SNES VRAM tiles (`512 B` at `$1400..$15FF`, bitplanes `0/1` interleaved in bytes `0..15` and `2/3` in `16..31`). See [shape-program writer dual-core receipts](verification.md#shape-program-writer-and-native-65816-4bpp-rasterizer-74). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Unified versioned save slots and two-copy SRAM journal (`T4S Slot v1`, #82)

`src/save_slots.inc`, `src/bench_save_slots.s`, and `tools/tokens4snes-cli/src/save_slots.rs` implement a shared Mode-7-safe two-copy journaled SRAM format for persistent cartridges (full specification in [docs/save-slots.md](save-slots.md)):

1. **Page and board bounds:** two equal journal pages per battery (`2 x 4,096 B` on 8 KiB LoROM/HiROM `$FFD8=$03`, max `16` slots; `2 x 16,384 B` on 32 KiB HiROM/ExHiROM `$FFD8=$05`, max `64` slots). Page header is `10 B` (`"T4SS"`, `format_version=1`, `slot_count`, `generation: u16`, `used_bytes: u16` in `21..=page_bytes-2`), followed by `slot_count` exact-framed slot records and a `2 B` CRC-16 CCITT (poly `$1021`, init `$FFFF`) over `page[4..used_bytes]`.
2. **Per-slot record bounds (`10 + payload_len` B):** `"SL"` (`2 B`), `item_type` (`1=PictureRecipe <=128 B`, `2=SongRecipe <=512 B`, `3=TextTokens <=512 B`, `4=IdeaPitch <=128 B`), `slot_version=1`, `model_version: u16`, `payload_len: u16` (`1..=512`), `payload`, and `slot_crc16` over `slot[0..8+payload_len]`.
3. **Asymmetric rollover and torn-write commit safety:** boot selects Page 1 over Page 0 iff both validate and `pg0.generation.wrapping_add(1) == pg1.generation`. Commits always target the inactive page: zero `target[0..4]` first, write `target[4..used_bytes+2]`, and commit `"T4SS"` last (`+3` `'S'` is the single-byte commit point). Zero writes to `$211B-$2120` or `$4202/$4203`. See [unified save slots dual-core receipts](verification.md#unified-versioned-save-slots-and-a-good-measure-boundary-82). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Independent Rust S-DSP audio model and SPC700 execution (#99)

`tools/tokens4snes-cli/src/sdsp.rs`, `src/audio/sdsp_prim.spcasm`, and `src/bench_sdsp_prim.s` provide an original Apache-2.0 Rust S-DSP synthesizer (`32,000 Hz`, 16-bit stereo PCM) and cycle-accurate SPC700 mini-interpreter (`1,024,000 Hz`, `32` SPC700 cycles per S-DSP sample, `8 kHz` Timers 0/1, `64 kHz` Timer 2, timestamped `DspWrite { spc_cycle, reg, val }` logging) with zero libretro dependency:

1. **BRR decode and analytical 4-tap Gaussian interpolation (`speech.md` T11):** decodes all 4 BRR filters (`0..3`), shifts `0..12`, invalid-shift `13..15` hardware clamps, `END`/`LOOP`, and live `SRCN` reread at every BRR loop point without re-keying `KON`. The 256-phase 4-tap Gaussian interpolation kernel is derived analytically (`w(u) = exp(-0.5 * (u / 0.54)^2)`) and normalized so every 4-tap phase sums to exact `2048` (`1 << 11`) with symmetric outer/inner endpoints and zero copied third-party tables.
2. **Global rate counter, ADSR/GAIN, PMON, NON, and 8-tap FIR stereo echo:** implements the 32-rate global counter (`period 30,720`), full ADSR + all 5 `GAIN` modes, `KON` 5-sample startup mute, `KOFF` `-8/sample` release, voice-to-voice pitch modulation (`pitch += ((prev_out >> 5) * pitch) >> 10`, clamped to `0..0x3FFF`), 15-bit hardware LFSR noise (`0x4000` init, rate `FLG & $1F`), and stereo 8-tap FIR echo (`ESA`, `EDL=0` 4-byte 1-sample recursive/static filter and `EDL>0` `EDL * 2,048` B delay ring, `EFB`, `ECEN` write guard).
3. **Pre-registered parity tolerances (`sdsp-check`):** dominant pitch relative error `<= 2.5%` (`MAX_PITCH_REL_ERR = 0.025`), 10 ms RMS envelope Pearson correlation `>= 0.85` (`MIN_ENV_CORR = 0.85`), active-frame log-spectral distance over `125..4000 Hz` `<= 6.0 dB` (`MAX_LSD_DB = 6.0`), and RMS level ratio in `0.65..=1.55`. See [S-DSP dual-core cross-check receipts](verification.md#independent-rust-s-dsp-audio-model-cross-check-99). Parity tier: emulator cross-check (Snes9x and Mesen-S).

## Compact English speech front end (#77)

`src/bench_speech_fe.s` and `tools/tokens4snes-cli/src/speech_fe.rs` implement a Mode-7-safe, `<= 16 KiB` integer English speech front end (`t4s-pkg-v1` family `4` `speech-frontend`, zero writes to `$211B-$2120` or `$4202/$4203`, binding `test/sealed/speech-eval-v1.tsv` SHA-256 `4abf7dc32e26...`):

1. **Compact 24-phone Option A inventory:** `0..9` vowels (`IY..ER`), `10..15` voiced sonorants (`M, N, L, R, W, Y`), `16..19` fricatives (`S, SH, F, HH`), `20..22` stop bursts (`P, T, K`), and `23` (`PAU`). Per-phone metadata packs `(voiced << 6) | (stress << 5) | phone_id`.
2. **DJB16 ROM lexicon + per-letter CART LTS fallback (`3,677 B <= 16,384 B`):** `512` open-addressed hash slots (`2,048 B`, `4 B` each: `[hash_lo, hash_hi, pool_off_lo, pool_off_hi]`) index a packed pronunciation pool (`478 B`). Unknown words fall back to 26 compact per-letter CART trees (`67` total leaves, `4 B/node` `[feat_id, thresh, left_idx, right_idx]` or `[0xFF, p0, p1, p2]`) over an 8-byte window (`L2, L1, R1, R2, vowel_left, vowel_right, at_start, at_end`), reaching `99.0%` phone accuracy on `30` authored out-of-lexicon words vs `59.6%` for an NRL hand-rule baseline.
3. **Learned integer duration tree (`<= 64` leaves, `18` fitted) and hat F0 rule:** predicts 64 Hz SPC700 timer ticks (`2..=24`, `15.625 ms/tick`) from 8 integer phone/boundary features (`7.75 ms` MAE on held-out rows of a synthetic formula fixture vs `18.92 ms` rule and `25.34 ms` constant baseline; no recorded speech is involved). Statement F0 follows a linear integer hat contour from `138 Hz` (`$046B`) down to `104 Hz` (`$0354`) with `+14 Hz` on stressed vowels; questions (`?`) rise on the final stressed vowel toward `152 Hz` (`$04DD`). See [speech front-end dual-core receipts](verification.md#compact-english-speech-front-end-77). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Concurrent Option A formant-wave signal voice (#8)

`src/audio/formant_voice.spcasm`, `src/bench_signal_voice.s`, and `tools/tokens4snes-cli/src/signal_voice.rs` implement concurrent 65816 compute + live caption + VBlank NMI mouth sync + streaming Option A formant speech within a `<= 4 KiB` ARAM budget (`2,500 B` total):

1. **Formant-wave sound pack (`2,500 B <= 4,096 B` ARAM):** 16 periodic 64-sample (`36 B` BRR each = `576 B`) 8 kHz one-period glottal waveforms filtered through an original Apache-2.0 3-formant cascade resonator (`F1..F3, B1..B3`), 3 one-shot stop bursts (`P, T, K`, `207 B` each = `621 B`), `4 B` cleared `EDL=0` static high-pass FIR buffer (`FIR6 = -24, FIR7 = -90`) for hardware LFSR `NON` fricatives (`S/SH` rate `$1F`, `F/HH` rate `$1A`), `168 B` of sample directory (`80 B`), mouth map (`24 B`) and 16-entry circular event queue (`64 B`), a `9 B` silent stub, an `875 B` SPC700 driver, and `247 B` of unused and alignment bytes inside the `2,496 B` upload. `signal-voice-check` derives each term from the built bank and a test requires them to sum to `2,500 B`. An earlier revision listed an `899 B` driver.
2. **Mailbox contract and fault safety:** `$2140` non-zero epoch handshake, `$2141` phone ID `0..23` or `$FD` mute / `$FE` cancel-flush, `$2142` duration in 64 Hz ticks, `$2143` F0 index (`pitch = $0280 + (idx << 4)`). SPC700 echoes `$2140`, reports sticky overflow (`$40`) and invalid-ID (`$80`) status flags on `$2141`, and publishes current mouth pose (`0..3`) on `$2142` independently of S-CPU timing. VBlank NMI updates the 4-byte BG1 mouth cells (`$2000 + 14*32 + 15`) with `<= 1` frame audio-to-mouth skew even across multi-frame 65816 compute loops. See [concurrent signal voice dual-core receipts](verification.md#concurrent-option-a-formant-wave-signal-voice-8). Parity tier: emulator (Snes9x and Mesen-S).

## Japanese kana-to-mora, Tokyo pitch accent, and JSUT-free timing (#80, #77)

`src/bench_speech_ja.s` and `tools/tokens4snes-cli/src/speech_ja.rs` implement the Dec 2026 owner decisions for Japanese text and speech (`docs/models/japanese-support.md`):

1. **JSUT retirement provenance gate and 128-byte mora timing:** non-commercial corpora (`jsut`, `jvs`, `jsss`, `reazonspeech`, `kanjium`, `ojad`) are rejected fail-closed. Timing fits accept only permitted sources (`kokoro-pd`, `cv-ja-cc0`, `ita-unlicense`, `owned-fixture`) into a `128 B` integer lookup table indexed by `(phone_class << 3) | (mora_type << 1) | pfinal` (`16 x 4 x 2`, 64 Hz ticks in `2..=24`). The shipped table is fitted to a synthetic formula fixture, where it scores `5.45 ms` held-out MAE vs `27.20 ms` class-only and `30.65 ms` constant. No permitted recorded source has been aligned yet.
2. **Kana-only line families and mora-BPE:** all 24 authored Midnight Signal Japanese line families use NFC katakana with wakachigaki spaces (zero kanji, zero halfwidth kana, kinsoku line-start checks, no terminal `ッ`, and verified state-card factual consistency), encoded by a `<= 384`-piece mora-based BPE (`92` learned pieces, `0%` unknown morae, `4.87` bytes/mora).
3. **Mode-7-safe 65816 mora, devoicing, and Tokyo accent rules:** merges palatalized youon pairs (`キ/シ/チ/ニ/ヒ/ミ/リ` + `ャ/ュ/ョ`) into one mora, classifies normal (`0`), long vowel `ー` (`1`), moraic nasal `ン` (`2`), and geminate closure `ッ` (`3`, devoiced), applies Tokyo high-vowel devoicing (`i`/`u` after voiceless onset before voiceless onset/`ッ`/phrase-end without consecutive devoicing), and maps accent nucleus `k` (`0` heiban, `1` atamadaka, `>= 2` nakadaka/odaka) to S-DSP pitch targets (`L = $0354`, `H = $045A`, `H_drop = $049B`, devoiced `0`). See [Japanese speech front-end dual-core receipts](verification.md#japanese-kana-to-mora-accent-and-jsut-free-timing-80-77). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## SPC700 resident generative music and 64 KiB APURAM budgeting (#152, #161)

`src/audio/woodshed_trio.spcasm`, `examples/woodshed/woodshed.s`, and `tools/tokens4snes-cli/src/woodshed.rs` place a generative blues trio directly inside the SPC700's 64 KiB audio RAM so musical timing runs strictly on SPC700 Timer 0 with zero 65816 audio service cost:

1. **64 KiB APURAM accounting (`spc-budget`):** zero page + stack (`$0000..$01FF`, `512 B`), driver code (`$0200..$07FF`, `1,286 B`), S-DSP directory (`$0800..$08FF`, `256 B`), `2,048 B` (`2 KiB`) resident generative model (`$1000..$17FF`), `999 B` of 6 original BRR instruments (`$1800..`), and `4,096 B` cleared stereo room echo ring (`$E000..$EFFF`, `EDL = 2`), totaling `9,197 B` with `56,339 B` free slack. At full ceiling (`16,384 B` model + `30,720 B` samples + `4,096 B` echo), total APURAM is `53,254 B <= 65,536 B` (`12,282 B` slack).
2. **2 KiB resident generative model (`$1000..$17FF`):** 12-bar Blues in F chord chart and authored loop controls (`64 B`), 96 chromatic S-DSP pitches (`192 B`), 32 chord-legal 4-beat walking-bass cells (`256 B`), chorus-parity variable-order Markov transition matrices (`512 B` at `$1200..$13FF`, indexed by `(chord_grp << 6) | ((prev_cell & 7) << 3) | ((lfsr_lo ^ lfsr_hi ^ chorus ^ bar) & 7)` with a 4-bit-per-step Galois LFSR `$B400` and same-chord anti-repeat bit flip), 32 swing/fill/trade-4s drum cells (`512 B`), and 32 Rhodes 2-note 3rd+7th shell comping cells (`512 B`).
3. **Timing cadence and bar-line mailbox:** Timer 0 at `8 kHz` (`$FA = $9C/$7D/$68/$5E` for `96/120/144/160 BPM`) drives `20/12`-tick (`62.5%/37.5%`) jazz swing eighths (`32` ticks/beat = `120.00 BPM`, minimum step window `187.5 ms = 192,000` SPC700 cycles, worst-case bar-boundary step `< 1,000` cycles = `> 99%` deadline slack). Tempo, fill, stop-time, and model-on/off commands latch via `$2140-$2143` and commit cleanly at bar lines while SPC700 publishes monotonic `beat_seq` on `$2143`, `bar_beat` on `$2141`, and `cell_flags` on `$2142`. See [Woodshed and Wave 16A dual-core receipts](verification.md#woodshed-spc700-trio-apuram-budget-and-wave-16a-music-checks-152-161-13-52). Parity tier: emulator (Snes9x and Mesen-S).

## Song Writer, harmony cadence, Read-it-back hooks, Favorites, and Singing Telegram (#83, #42, #200, #198, #169)

`src/bench_song_writer.s`, `src/bench_measure_favs.s`, `examples/singing_telegram/telegram.s`, `tools/tokens4snes-cli/src/song_writer.rs`, and `tools/tokens4snes-cli/src/telegram.rs` implement the Mode-7-safe Wave 16B songwriting, cadence, battery favorites, and singing-telegram runtimes (zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Integer Song Writer (`t4s-pkg-v1` family `6` `song-writer`, `256 B` packed table):** evaluates 16 signed `i8` candidate features (`w_cand[16]` + `b_cand: i16`) and 3-class harmony-aware cadence weights (`w_harm[3][16]` + `b_harm[3]: i16` for `rest`, `G2`, `A2`) via a Mode-7-safe signed 8x8 shift-add multiply (`mul_s8_s8`). With `|x_i| <= 4` and `|w_i| <= 52`, each 16-term dot product plus bias is bounded by `|acc| <= 16 * 127 * 127 + 32` in general and `<= 3,400` on model tables, guaranteed inside signed 16-bit without overflow.
2. **Harmony-aware paired cadence separation (`#42`) and equal-loudness blind packs:** identical `E4->G4` pickup + prior `G2` inputs are separated strictly by the locked-chord harmony feature (`C/G -> G2`, `Am7 -> A2`, "leave more room" -> `rest`). `song-listen-pack` renders 4 stereo 32 kHz WAV clips emulator-free via `sdsp::render_song_recipe_wav` (rule writer, learned song writer, authored control, and a hidden duplicate control) normalized to matched `4,096` RMS (`-18 dBFS`, clamped to `[-30000, 30000]`).
3. **Runtime-hook Matt pose log (`#200`, `#97`) and live B-cancel:** every candidate scoring step records `[case_id, step_id, pose_id, nmi_lo]` in `$0400..$04FF` (`POSE_PENCIL=1 -> POSE_MOUTH=2 -> POSE_CROSS=3 -> POSE_DONE=4`) strictly on runtime step commits (never timer-faked); pressing `B` (`$8000`) mid-scoring cancels immediately and restores the rule writer's exact fallback line (`W_FOOTER_MD = 0`).
4. **Opt-in Favorites Edition (`#198`) and Singing Telegram (`#169`):** `bench_measure_favs.s` uses `src/save_slots.inc` (`T4S Slot v1`, `2 x 4,096 B` pages) to store up to `2` exact 48-byte A Good Measure recipes with double-press `A` overwrite confirmation, atomic Slot 1 preservation, and `model_version == 1` gating while keeping the default 256 KiB A Good Measure ROM strictly volatile (`$FFD6=$00, $FFD8=$00`). `telegram.s` reuses `formant_voice.spcasm` (`<= 4 KiB` ARAM) on both 4 MiB HiROM (`$C3` cold archive) and 6 MiB ExHiROM (`$41` upper SlowROM archive, D24), compiling a 4-line expanded verse + `<= 48`-event Option A sung phone/melody stream and persisting a 40-byte CRC-16 CCITT versioned recipe in battery SRAM `$B0:6000`. See [Wave 16B dual-core receipts](verification.md#song-writer-read-it-back-favorites-and-singing-telegram-83-42-200-198-169). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Multiplication-free on-console learners, logic-gate networks, and decision models (#151, #159, #160, #78)

`src/bench_learners.s`, `examples/jackdaw/jackdaw.s`, `examples/riposte/riposte.s`, `tools/tokens4snes-cli/src/learners.rs`, `jackdaw.rs`, `riposte.rs`, and `decisions.rs` implement Mode-7-safe, multiply-free on-console learners and decision policies (zero writes to `$211B-$2120` or `$4202/$4203`):

1. **16-clause x 16-literal Tsetlin Machine in SRAM (`#151`, `#159`):** evaluates `16` clauses (`4` clauses/action with alternating `+, -, +, -` polarity) over `8` boolean percepts (`16` literals `x_0..x_7`, `!x_0..x_7`) stored as `256 B` of Tsetlin Automaton states `ta[c][lit] in 1..=128` (excluded `<= 64`, included `>= 65`, initialized to `64`). Biased action vote is `4 + f0 + f2 - f1 - f3 in 2..=6` (ties keep lowest action ID). Updates use the visible 16-bit Galois LFSR (`$B400`, seed `$ACE1`) as sole RNG, `reward == 0` is a strict no-op (never learning from unpraised output), and `T`-margin clamping skips already-saturated actions (`vote >= 6` on praised target, `vote <= 2` on discouraged/non-target). Type I feedback on firing clauses reinforces true literals with `r < 80` (`+80/256` drift on 100% causal literals) and forgets false literals with `r < 224` (`-72/256` net drift on 50/50 random distractors), generalizing non-firing clauses at `r < 160`; Type II increments excluded false literals (`<= 64 -> +1`) on firing clauses.
2. **Personal bias table bounds (`#151`):** saturating n-gram counters cap at `15`, and learned Q9 biases hard-clamp to `[-2048, +2048]` (`<= 4.0` nats) while ignoring `from_model == true` events.
3. **Bit-sliced 16-lane Logic-Gate Network (`#151`):** duplicates an 8-bit state into a 16-bit word `(s << 8) | s` and applies `4` layers x `16` parallel 2-input gates (`64` gates total, `16 B` ROM descriptor `[rot_b, gate_op, c_mask]`) using uniform 16-bit word operations (`AND`, `ORA`, `EOR`, `XNOR`, `NAND`, `NOR`, `A&!B`, `!A&B`) with cyclic bit rotations, reading out 4-lane nibble popcounts per action with zero multiplications (`16` evaluations = `1,024` gates in `89` NTSC scanlines = `5.5` scanlines per 64-gate inference on SlowROM).
4. **Riposte 8-state saturating n-gram rival (`#160`) and Station 780 B bag-of-token router (`#78`):** Riposte stores `ctx_line_cnt[8][3]` (`24 B`, capped `0..=15`) plus `habit_line_cnt[3]` and `habit_act_cnt[3]` (`32 B` total, CRC-16 protected in battery SRAM `$B0:6000`), indexing 8 contexts `((p_act & 1) << 2) | (p_line & 3)` and publishing the argmax `W_TELL_LINE` before each exchange. `BagOfTokenRouter` (`t4s-pkg-v1` family `5` `decision-policy`, `780 B <= 3 KiB`) hashes uppercased word tokens via DJB16 mod `128` across `6` classes (`SEE, SAY, HOLD, PLAY, WANT, ABSTAIN`) with `i8` weights, `i16` biases, exact inventory legality masking, and a `>= 4` abstention threshold. See [Wave 17A dual-core receipts](verification.md#on-console-learners-jackdaw-riposte-and-decision-policies-151-159-160-78). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Wire Format v2, closed tool kernels, turn machine, and Agent Studio (#139, #140, #141, #138, #144, #27, #14)

`src/bench_tool_kernels.s`, `examples/agent_studio/studio.s`, `tools/tokens4snes-cli/src/tool_wire.rs`, `turn_machine.rs`, and `studio.rs` implement the typed assistant turn runtime, closed P0 tool catalog, and on-cart MAC lab:

1. **Wire Format v2 (`#140`, aligned with `#136`'s 63 reserved IDs):** reserves speaker (`0..2`), mode/control (`3..8`), closed tool IDs (`10..28`), and typed slot tokens (`N1..N4 = 32..35`, `W1..W4 = 36..39`, `R1..R2 = 40..41`, `C1 = 42`, `F1..F3 = 43..45`) with a 24-byte packet limit. Unassigned byte IDs (`9`, `29..=31`, `46..=255`, `214` values) are rejected before dispatch. `Usr` frames admit up to `8` `N1..N4`/`W1..W4` slots terminated by `End`; `Sys` frames admit up to `12` `N1..N4`/`W1..W4`/`C1`/`F1..F3` slots terminated by `End`; `Ast` plain replies admit any slot `32..=45` terminated by `End` or `EndUnsure`; and `Ast` tool turns have three header bytes, `0` to `4` typed operands, a status, a reply marker and an end marker (`6` to `12` bytes including framing, with `ResOk` carrying the same `R1` or `R2` twice). `src/bench_wire_v2.s` validates the same grammar on the 65816 with `0` decode differences against Rust on `110` cases (`cpu::Cpu`). Each of four unsigned 16-bit numbers keeps its original decimal width, including leading zeros. Literal braces double in templates. The host compares each positive packet length to the ASCII call, result and reply with the same operands, excluding the prompt from both. It reports the mean of the two middle percentage reductions over 40 calls. This measures serialization only. The X3 student comparison still needs matched training and solved-turn counts.
2. **Closed P0 tool bounds and native 65816 kernels (`#141`, Mode-7 safe):** `bench_tool_kernels.s` verifies 16-bit unsigned decimal `add` (`a + b <= 65535`), `sub` (`a >= b`), `mul` (`a, b in 1..=99`), restoring `div` (`b != 0`, returning quotient and remainder), `conv_m_cm` (`metres in 1..=600 -> metres * 100`), and unbiased Galois LFSR (`$B400`) `dice` (`count in 1..=10`, `sides in 2..=100`, `rng != 0`, acceptance limit `65535 - (65535 % sides)` rejecting draws `>= limit`, preserving `rng` on non-dice and rejected calls). `ConfirmPersist` tools (`NoteSave`, `ListAdd`) require explicit confirmation and track idempotent journal sequence IDs so resumed turns cannot double-commit.
3. **7-state Turn Machine (`#139`), X4 development fixture (`#144`), and `#27` selector:** enforces transactional staging across `IDLE -> LISTEN -> DECIDE -> ACT -> COMPOSE -> CHECK -> COMMIT`, deterministic `CHECK` guards (`<= 64` ASCII chars, required result presence, repeated-trigram stop -> authored fallback without regeneration), a `3,072 B` (`256 x 6 x i16`) DJB16 stop-listed bag-of-token intent scorer with a fixed top-2 margin (`margin >= 8`), and a synthetic `256` Q9 (`0.5` nat) first-token shortcut threshold falling back to full-phrase scoring on close calls. Failed reply checks discard staged changes, including note sequence IDs, timer state and dice RNG.
4. **Super Agent Studio Wave 1 per-MAC lab (`#14`):** `examples/agent_studio/studio.s` times `256` unsigned 8x8 MACs (`8 x 32`, exact sum `14,224 <= 32,767`) across PPU `$211B/$211C` (Mode 1 active, Mode 7 off), S-CPU `$4202/$4203`, and software shift-add via PPU `SLHV`/`OPVCT` scanline latches, plus closed allowlist refusal and 256-position context tracking. See [Wave 17B dual-core receipts](verification.md#turn-machine-wire-format-v2-tool-kernels-and-agent-studio-139-140-141-138-144-27-14). Parity tier: emulator (T0 exact on Snes9x and Mesen-S; scanlines are emulator results, not physical hardware).

## Offline ROM fact cards, 8-bit impact-ordered BM25, and Fact Guard (#146, #162, #170)

`src/bench_fact_cards.s`, `examples/lantern_quiz/quiz.s`, `examples/copy_desk/copydesk.s`, `tools/tokens4snes-cli/src/fact_cards.rs`, `lantern_quiz.rs`, and `copy_desk.rs` implement a Mode-7-safe offline ROM fact index and exact Fact Guard shared across Lantern Quiz and Copy Desk (zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Rights-tracked 128-card catalog (`CC0-1.0`, snapshot `2026-12-15`):** packs all `118` IUPAC periodic elements plus `10` stable geographic and astronomical cards (including the `MERCURY` element vs planet homonym pair), rejecting volatile relations (`POPULATION`, `PRESIDENT`, `CEO`, `PRICE`, `WEATHER`, `AGE`) and duplicate entity QIDs fail-closed.
2. **512-slot exact-DJB16 open-addressed 8-bit impact-ordered BM25 (`bench_fact_cards.s`):** quantizes exact float BM25 (`k1 = 1.2`, `b = 0.75`, subject TF `4.0`, symbol TF `3.0`, expansion TF `2.5`) into 8-bit impact scores (`1..=255`, sorted descending per posting list) stored behind a `512 x 8 B` (`4,096 B`) open-addressed non-zero DJB16 term directory (`slot = (h ^ (h >> 8)) & $01FF`), `598 B` postings (`[card_id(u8), impact(u8)]`), `512 B` Fact Guard (`[djb16(subject), djb16(value)]`), `3,339 B` card text, and `256 B` (`128 x u16`) WRAM score accumulators (`<= 6 * 255 = 1,530 <= 65,535`, zero overflow).
3. **Calibrated abstention and Fact Guard bounds (`E4`, `X7`):** abstains whenever `best_score < 90` or top-2 margin `best_score - second_score < 25` (catching both out-of-store queries and ambiguous homonyms like bare `"MERCURY"`), and stamps `CHECKED = 1` ONLY when `!abstain` and `FACT_GUARD[best_id] == (djb16(claim_subject), djb16(claim_value))`. On the `20` in-store + `10` out-of-store/homonym + `5` counterfactual swapped-fact checks, an authored fixture goes from `50%` (raw) to `100%` (expanded 8-bit integer, matching exact f64 BM25 at `100%` with `0` pt quantization loss), a lift that is by construction because its ten expanded questions reuse the expansion terms indexed for their own cards, so it is not the playbook E4; X7 abstains `10/10` out-of-store/homonym queries, and the Fact Guard stamps `0/5` falsehoods.
4. **Shared card packing in Lantern Quiz (`#162`) and Copy Desk (`#170`):** both cartridges pack the shared `128 x 32 B` (`4,096 B`) ROM citation + guard table into lower FastROM bank `$C2` (accessible identically on 4 MiB HiROM `$31` and 6 MiB ExHiROM `$35`, D24), verifying every question (`16/16`) and wire item (`20/20`) against `FactIndex::verify_fact` at build time so zero true card-backed wire items can be mislabeled false and live 65816 `L`/`X` card lookups check `(subj_hash, val_hash)` directly against ROM. See [Wave 17C dual-core receipts](verification.md#offline-fact-cards-lantern-quiz-and-copy-desk-146-162-170). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Quill predictive keyboard, typing overlap, 27-byte memo, and Harbor Almanac (#148, #147, #205, #157)

`src/bench_quill.s`, `examples/harbor_almanac/almanac.s`, `tools/tokens4snes-cli/src/quill.rs`, `overlap.rs`, and `harbor_almanac.rs` implement the Mode-7-safe Wave 18A input, scheduling, and multi-thread assistant components (zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Quill 4-group predictive keyboard (`#148`, `typing-sim`, `src/bench_quill.s`):** partitions ASCII `A-Z` into 4 D-pad letter groups (`0: A-G`, `1: H-M`, `2: N-S`, `3: T-Z`) narrowing 4 face-button word chips (`B/Y/X/A`) ranked by `base_w + bigram_boost + sram_owner_boost` (unsigned 8-bit saturating at `255` on cartridge; the cartridge packs `32` words in `512 B`; `1,062 B` ROM + `2,048 B` SRAM is a host estimate for the `72`-word predictor in host `typing-sim`, not a cartridge size). Across the `100` words of the `24` authored sentences the lexicon was built from (not held out; Shannon entropy `5.40` bits/word), the host `typing-sim` measured `21.56` presses/word for Cursor Grid (`A`), `5.06` for 8-key ambiguous (`B`), `1.67` for cold Quill (`C`, `92.3%` savings vs Grid, exceeding the `30%` promotion gate), `1.59` for returning-owner Quill (`C`), and `1.69` for Stems + Quill (`D`), with `"FORGET ME"` wiping SRAM back to exact cold press counts.
2. **Experiment X8 typing overlap, IdleQueue, speculative safety, and 27-byte `memo` (`#147`, `overlap-check`):** models word-boundary streaming prefill + word-level backspace snapshots across `6` and `12` WPM against `4, 7, 10 s` model steps (`73.5%` prompt prefill hidden at `6 WPM / 4 s` [`45.3 s -> 12.0 s`], `19.1%` at `12 WPM / 10 s`, estimate with no console parity tier). Priority scheduling enforces `ReadTypedWord > ReAnchorReplay > SramSnapshot > CacheCatchup > Background`. Speculation allows only `EffectClass::Pure` and `EffectClass::Read` (high margin `>= 8` or read-only `#146` card preview) and blocks `EffectClass::Session` (LFSR dice) and `EffectClass::ConfirmPersist` (SRAM writes). `memo` packs up to `24` 9-bit `tok512` IDs (`24 * 9 = 216 bits = 27 B` exact payload, `32 B` aligned record) keyed strictly by `(djb16(persona), djb16(normalized_input))`.
3. **Three-thread T4S Chat and Harbor Almanac (`#205`, `#157`, `examples/harbor_almanac/almanac.s`):** maintains `3 x 64 B` (`192 B` WRAM) independent threads (`Rune #1`, `Mara`, `Rune #2`) with per-thread drafts, carets, integer calculators (`6 * 9 = 54`, `* 2 = 108`, `7 / 2 = 3 rem 1`, `ASK_CLARIFY` when empty), explicitly confirmed notes and point-in-time snapshot sharing, native `#146` ROM Fact Card verification (`$C2` bank), and `256 B` CRC-16 battery SRAM tray checkpoints (`$B0:6000`) on both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24). See [Wave 18A dual-core receipts](verification.md#quill-keyboard-typing-overlap-three-thread-chat-and-harbor-almanac-148-147-205-157). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Context ledger, RKV1 prefix binding, 512-position HiROM 64 KiB SRAM lane, and Super Midnight Desk (#18, #24, #25, #26, #1, #6)

`src/bench_terminal_512.s`, `examples/midnight_desk/desk.s`, `tools/tokens4snes-cli/src/context_policy.rs`, `terminal512.rs`, and `midnight_desk.rs` formalize and verify the Wave 18B context, SRAM layout, and character-desk bounds (Mode-7 safe, zero HDMA targeting `$210D-$2114` or `$211B-$2120`):

1. **Explicit 256-position context ledger and `RKV1` binding (`#26`, `#25`, `#18`, `#24`):** allocates `4` sink + `24` stable prefix + `24` authoritative state card + `16` keyed query/evidence + `164` recent turns + `24` protected output reserve = `256` exact, trimming only `recent_turns` on overflow so neither the authoritative state card nor the output reserve is truncated. `RKV1` headers bind model hash, tokenizer hash, quantization/position rule versions, scene ID, prefix length, and prefix token CRC-16 (`340 B/pos` lineage, `544 B/pos` flagship -> `34,816 B` for 64 flagship positions), rejecting `5/5` mutated/stale negative controls back to the honest cold path. Execution accounting strictly separates `ColdFill`, `ResidentWramHit`, and `PostResetSavedIdReplay` so post-reset token replay is never reported as a warm WRAM hit.
   The synthetic continuation uses 16 prefix positions plus 32 output positions, or `48 x 340 = 16,320` active KV bytes. For a separate 240-ID dialogue the 24-position output reserve leaves 232 input slots. If 28 fixed anchors are resident, rebuilding the rest costs `24 + 16 + 164 = 204` positions. The window experiment keeps `min(length, sinks + width)` positions. Width 256 plus four sinks therefore needs 260 records and exceeds the stock cap.
2. **Optional 512-position 64 KiB SRAM lane (`#1`, `src/bench_terminal_512.s`):** at `340 B/pos`, `512` KV positions require `174,080 B` (`6,144 B` gross slack against `112 KiB WRAM + 64 KiB SRAM`). Because `< 2 MiB` LoROM 64 KiB SRAM aliases `$71` onto `$70` in Mesen-S (dropping `80` slots), the lane uses plain **4 MiB FastROM HiROM (`$31`, `$FFD8 = $06`, `$B0-$B7:$6000-$7FFF`)**, placing `144` slots in `$7E:$4000..$FF3F` (`48,960 B`, low `16 KiB` untouched), `192` in `$7F:$0000..$FEFF` (`65,280 B`), `7 x 24 = 168` in `$B0..$B6:$6000..$7FDF` (`57,120 B`, `32 B` slack/bank), and `8` in `$B7:$6000..$6A9F` (`2,720 B`), leaving `5,472 B` contiguous untouched save SRAM in `$B7:$6AA0..$7FFF` with zero bank crossings.
3. **Super Midnight Desk (`#6`, `examples/midnight_desk/desk.s`):** budgets `12` persona positions (`12 x 340 = 4,080 B` KV) + `0..244` history positions = `256` hard cap (`W_CTX_FULL = 1` at `256/256`), persists a `48 B` CRC-16 + `BUILD_HASH`-bound (`$4D44`) persona/state record in battery SRAM `$70:0000`, and rejects valid-CRC snapshots from foreign builds fail-closed. See [Wave 18B dual-core receipts](verification.md#context-policy-512-position-sram-lane-and-super-midnight-desk-18-24-25-26-1-6). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Assistant recipes, recurrent-state two-copy SRAM runtime, and Morning Ferry (#142, #143, #145, #76, #149, #150, #90, #158)

`examples/morning_ferry/ferry.s`, `tools/tokens4snes-cli/src/assistant_recipes.rs`, and `morning_ferry.rs` implement the Wave 18C host recipe gates, recurrent-state SRAM checkpointing, and Morning Ferry 4M/6M overnight correspondence cartridge (Mode-7 safe, zero writes to `$211B-$2120` or `$4202/$4203`):

1. **SFT & post-training gates (`recipes-check`, `#142`, `#143`, `#76`, `#149`, `#150`, `#90`):** defines the promotion rules and tests them on planted fixtures. No trained model has been scored against them. E1 adopts a nonzero prompt weight only when it gains at least `3` points on both seeds. E2 passes a known-fact filter only when confident-wrong answers fall by at least `30%` relative and known-fact accuracy moves by at most `2` points. E3 requires at most `10%` of swapped results answered from memory and at least `90%` of true results copied. E5 adopts a post-training stage only when its win rate is at least `55%` with the interval above `50%`, it beats the random-reward control by `5` points, call accuracy does not drop and replies grow by less than `20%`. The dense-letter rule allows only slips the player supplied and requires `70%` blind matching against shuffled controls. `19` fixtures confirm that each rule accepts and rejects as planted. The card guard returns the stored fact on `16/16` paired questions (Wilson 95% lower bound about `0.806`), which checks the lookup and not a model. The 4M and 6M byte ledgers (`2,750,000 B` and `5,250,000 B` at four weights per byte, `2.09M` active, `2,560 B` WRAM mirror) are planning arithmetic `[estimate]`.
2. **Morning Ferry (#145, #158).** The 16-byte test recurrence is `(rotl8(s[i], 1) XOR s[(i+5) mod 16] XOR step) + bias[i] + correspondent` modulo 256. A 16-byte anchor per sender and four 16-byte undo snapshots feed a 120-ID journal. IDs run from 1 to 128. These are fixture IDs. Authored text is separate.
3. **MF01.** Two 164-byte records begin at `$B0:6000` and `$B0:7000`. Byte offsets 0, 4, 6, 7, 8, 24 and 40 hold the magic, little-endian epoch, sender (0 to 2), count (positive multiples of 16 through 112, or 120), state, fixed slips (topic 0 or 1 at offset 32) and ID array. CRC-16/CCITT over 160 bytes starts at $FFFF, with byte update `(crc << 8) XOR table[(crc >> 8) XOR byte]` masked to 16 bits, polynomial $1021. The 512-byte table is in ROM. Invalidate both marker bytes before writing the body, CRC and final $CAFE. A has odd epochs, B even. With adjacent writes, the newer page has a positive signed 16-bit difference, including $FFFF to 0. Parity rejects equal and half-range ties. This uses the wrap principle of [RFC 1982](https://www.rfc-editor.org/rfc/rfc1982.html).
4. **Display and tracing.** The 50 glyphs and 192 harbor tiles consume 3,872 bytes of 2bpp patterns. The tilemap is 2,048 bytes. A diagnostic build adds a 16-bit count at $04B0 and 166 offset/readback pairs at $0500 through $064B. [Recovery trials](verification.md#assistant-recipes-recurrent-state-sram-and-morning-ferry-142-143-145-76-149-150-90-158) reboot the ordinary image.
5. **Digest-bound recurrent-state runtime (`recurrent-runtime-check`, `src/bench_recurrent_runtime.s`, `#145`):** folds a system/persona line on the `d=96`, 2L integer ternary recurrent reference (`recurrent_bench.rs`) into an `RSTA` ROM anchor bound to 32-byte model and tokenizer SHA-256 digests, shape `(n_layers, dim)`, prompt CRC-16, and record CRC-16/CCITT (6/6 planted stale/corrupt bindings rejected; 16/16 greedy continuation tokens and all logits match cold prompt prefill bit for bit). A 4-slot WRAM word-boundary snapshot ring preserves exact rollback (`5` pushes + `2` byte-copy undos match word boundary 3 and its next `16/16` tokens bit for bit). The two-copy atomic SRAM journal (`T4RJ`, RFC-1982 signed 16-bit modular epoch wraparound `$FFFF -> $0000`, CRC-16/CCITT + commit word `$CAFE` written last) pairs with an untrusted `T4SS` snapshot cache (rejected on stale model/tokenizer digest, 1-bit CRC error, or lagging sequence with transparent journal-tail replay) and player-owned versioned notes (`key`, `active`, `version`, `value`, `crc16`) plus runtime-written state cards that survive model digest upgrades. WRAM and 32 KiB SRAM budgets after `4 KiB` notebook/recency reserve (`capacity-math.md` section 9.3) + `1 KiB` two-copy journal overhead: `ref-d96-2L` `[measured]` `773 B` raw / `848 B` framed (`3,092 B` 4-slot ring, `18,713 B` total WRAM `< 112 KiB`, `32` snapshots / `16` two-copy sessions in 32 KiB); `compact-d96-1L-comparator` `[measured]` `389 B` raw / `464 B` framed (`1,556 B` ring, `16,793 B` WRAM, `59` snapshots / `29` two-copy sessions; shrinks state by 49.7% without granting verified factual recall outside exact slots and versioned notes); `flagship-d160-8L` `[estimate]` `5,836 B` raw / `5,911 B` framed (`23,344 B` ring, `44,028 B` WRAM `< 112 KiB`, `4` snapshots / `2` two-copy sessions in 32 KiB). Parity tier: host integer reference + Rust `cpu::Cpu` T0 65816 bench (`src/bench_recurrent_runtime.s`, 32 KiB SlowROM LoROM, Mode-7 safe); trained Harbor-2 weights and dual-core libretro live-turn timing remain open under `#145`.

## Low Water Village (#10)

The ledger path starts at 1. Append one bit with `2 * path + open` only when path is below 16. After n choices the high bit is at n, so the valid range is 1 through 31. Bit zero selects the latest landscape. For a nonempty year bit n minus one recalls spring. The 32-entry text table uses three 32-byte lines per entry, 3,072 bytes including the unused index zero. No model writes the path. The [eight-byte save layout](save-format.md#low-water) carries an independent wrapping serial number.

BG1 in Mode 1 uses up to 512 shared 4bpp tiles (16 KiB), with blank tile zero. Each 512 by 80 pixel panorama occupies 64 by 10 tile pairs, 1,280 bytes across two screens. Three maps occupy VRAM word bases $4800, $5000 and $5800. BG3 uses a 1,792-byte visible map at $3800 and 1,536 bytes of 2bpp ASCII patterns at $4000. Five positions at intervals of 64 pixels give a 0 to 256 pixel pan, stepping by four pixels per field. The diagnostic readbacks occupy $0300 through $0311.


## Night School, Fair Copy, Night Line, and The Sealed Storybook (#163, #164, #166, #167)

`examples/night_school/school.s`, `examples/fair_copy/faircopy.s`, `examples/night_line/nightline.s`, `examples/sealed_storybook/storybook.s`, and their Rust build/check harnesses implement the four Wave 18D 4 MiB FastROM HiROM (`$31`) and 6 MiB FastROM ExHiROM (`$35`, D24) cartridges (all Mode-7 safe, zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Night School (`#163`, `school.s`):** maintains a 5-box Leitner spaced-repetition schedule (`intervals = [1, 2, 4, 8, 16]` days) plus per-card confusion counters across `16` Kana cards (`48 B` schedule + `16 B` header/CRC = `64 B` two-copy battery SRAM alternating `$B0:6000` / `$B0:7000` on monotonic `epoch`). Build-time hint slot auditing rejects any card hint citing out-of-slot facts.
2. **Fair Copy (`#164`, `faircopy.s`):** provides a 16-word poet's vocabulary with symmetric ROM rhyme-partner chips (`X` stages opt-in chip without inserting, `L` stages explicit before/after diff rewrite, `A` commits, `B` cancels) and persists up to `32` token IDs in a `48 B` CRC-16 battery SRAM record (`$B0:6000`) with exact plain-text PC export round-trip.
3. **Night Line (`#166`, `nightline.s`):** compiles every spoken operator script (`100` Speaking Clock, `204` Harbor Baker, and unknown-number Operator fallback) at build time through the `#77` integer speech front end (`>= 75%` direct lexicon hit audit, `27/31 = 87.1%` achieved), streaming `<= 48` Option A phone events (`phone_id in 0..=23`, `dur_ticks in 3..=12`, `f0_idx in 8..=58`) to `formant_voice.spcasm` (`<= 4 KiB` ARAM) with live captions, instant `B` hang-up (`$FE` cancel/flush), `SELECT` captions-only mute (`$FD`), and `32 B` CRC-16 call-log SRAM (`$B0:6000`).
4. **The Sealed Storybook (`#167`, `storybook.s`):** stores `4` instant ROM-memoized picture books (`16` 9-bit `tok512` IDs per book in cold ROM `$C3:0000` / `$41:0000`) and verifies all `16/16` tokens live on the 65816 via `state_next = ((state << 3) ^ (state >> 5)) + weight[pos] + (pos * 17 + $0029)` (`tok = state_next & $01FF`), persisting verified seals (`W_SEAL_MASK`) and proof CRCs in two-copy `32 B` CRC-16 battery SRAM (`$B0:6000` / `$B0:7000`) and triggering `CRACKED SEAL` (`W_SEAL_STATUS = 2`, exact `W_CRACK_POS`, seal bit held `0`) on any mismatch. See [Wave 18D dual-core receipts](verification.md#night-school-fair-copy-night-line-and-the-sealed-storybook-163-164-166-167). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Reusable 65816 Wait Companion kit and Signal Watch second maker genre (#15, #3, #20, #97)

`src/wait_companion.inc`, `src/bench_wait_companion.s`, `examples/signal_watch/watch.s`, `tools/tokens4snes-cli/src/wait_companion.rs`, and `signal_watch.rs` extend the relocatable direct-page 65816 story kit (`D = $1200`) and offline Game Maker (all Mode-7 safe, zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Wait Companion kit (`src/wait_companion.inc`, `#97`, `#15`):** occupies direct-page offsets `$20..$2F` alongside `story_runtime.inc` (`$00..$1B`) with zero overlap, stages a 4bpp `16x32` metasprite (`2` stacked `16x16` hardware sprites in `544 B` OAM buffer) plus a `64 B` BG3 status row (`10` fixed labels `IDLE`, `THINKING L1/5..L5/5`, `SAMPLING`, `COMMITTED`, `POKE! STILL ON`, `CANCELLED`), and transfers both inside VBlank NMI via the inline `wc_vblank_dma` macro (zero `JSR`s, staying inside the `256 B` NMI preflight window). Measured PPU `SLHV`/`OPVCT` VBlank NMI peak rose from `0` scanlines (`COMPANION_OFF`) to `4` scanlines (`COMPANION_ON`) with `56` vs `56` frames (`0` extra frames) and identical 8-token T2 CRC `$8318` on both cores.
2. **Signal Watch second genre (`examples/signal_watch/watch.s`, `#20`, `#3`):** standalone 32 KiB SlowROM LoROM + 8 KiB battery SRAM (`16 B` CRC-16 watch ledger at `$70:0000`) consuming both `story_runtime.inc` and `wait_companion.inc` on `D = $1200`, scaffolded and verified offline by `game-maker scaffold --genre signal-watch` / `game-maker verify` under the same `admit_project` path/symlink/link-config sandbox. See [Wave 19A dual-core receipts](verification.md#wait-companion-kit-signal-watch-genre-and-notice-board-regeneration-15-3-20-97). Parity tier: emulator (T2 exact on Snes9x and Mesen-S; scanlines are emulator results, not physical hardware).

## The Bell Below integer witness-juxtaposition model and SPC700 bell motif (#222)

`examples/bell_below/bell.s`, `src/audio/bell_motif.spcasm`, and `tools/tokens4snes-cli/src/bell_below.rs` implement the Mode-7-safe Wave 19B mystery cartridge (32 KiB SlowROM LoROM + 8 KiB battery SRAM, zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Integer witness-juxtaposition classifier (`t4s-pkg-v1` family `5` `decision-policy`, `40 B` weights+bias):** encodes an 8-dimensional signed binary feature vector `x in {-1, +1}^8` over (`target_is_witness`, `verb_is_pair`, `pair_ledger_bell`, `pair_key_ledger`, `pair_key_bell`, `has_ledger`, `has_key`, `has_bell`) and computes 4 signed 16-bit class logits (`0 = IDLE`, `1 = CHECK`, `2 = CONFRONT`, `3 = UNLOCK_SEAL`) via `y_c = b_c + sum_{j=0..7} w_{c,j} * x_j` using signed 8x8 shift-add multiplication (`mul_s8_s8`). With `|w_{c,j}| <= 127`, `|x_j| = 1`, and `|b_c| <= 127`, every logit is bounded by `|y_c| <= 8 * 127 + 127 = 1,143 <= 32,767` (and `accum_bound = 130,000` for general `i8 x i8` inputs). Fitted deterministically to 6 labeled clue-action rows, the integer classifier reproduces those `6/6` rows and classifies `2/2` pairings that are absent from them. Two cases cannot estimate generalization. It matches the 65816 cartridge logit and top-2 margin bit for bit at T0 (`score = 18`, `margin = 19` on `PAIR LEDGER + BELL -> UNLOCK_SEAL`).
2. **SPC700 bell motif (`src/audio/bell_motif.spcasm`, `<= 256 B` driver + 16-sample periodic BRR waveform):** plays distinct S-DSP pitched chime motifs keyed by visit state (`0 = dusk opening`, `1 = dawn bell return`, `2 = unsealed tower`, `3 = silence/B-mute`) over `$2140/$2141`, with zero 65816 audio service cost and deterministic zero-crossing separation (`seal = 72 < open = 105 < dawn = 209`). See [Wave 19B dual-core receipts](verification.md#the-bell-below-and-wave-19b-catalog-second-visit-audit-222-2-4-9-10-11). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Route Finder, Idea Machine pitch critic, and Bindery (#70, #69, #79, #165)

`tools/tokens4snes-cli/src/route_finder.rs`, `examples/idea_machine/idea.s`, `tools/tokens4snes-cli/src/idea_machine.rs`, `examples/bindery/bindery.s`, and `tools/tokens4snes-cli/src/bindery.rs` implement the Wave 19C screen-only route finder, on-console pitch agent, and 4M/6M sound-novel maker (all cartridges Mode-7 safe, zero writes to `$211B-$2120` or `$4202/$4203`):

1. **Public-screen Route Finder (`#70`, `route_finder.rs`):** hashes the configured active UI band quantized to 5-bit SNES RGB555 (`r >> 3, g >> 3, b >> 3`) paired with a sorted `BTreeSet` observation-history digest so partially observable clue pickups deduplicate cleanly without ever reading WRAM (`emu::SearchCore` exposes zero RAM accessors). Minimizes discovered routes frame by frame via binary-searched inter-pulse gap shrinking, pulse-width trimming, and exact goal-frame truncation, then re-verifies from a fresh cold boot with zero savestates.
2. **Idea Machine 116-byte integer coherence critic and `21x21` hand-off matrix (`#69`, `#79`, `examples/idea_machine/idea.s`):** packs `w_gh[4][8]` (`32 B`), `w_ht[8][8]` (`64 B`), `w_gf[4][4]` (`16 B`), and `b_g[4]` (`4 B`) = `116 B` `i8` weights (`t4s-pkg-v1` family `3` `Critic`) evaluated purely by signed 16-bit addition (`total = b_g[g] + w_gh[g][h] + w_ht[h][t] + w_gf[g][f]`, strictly bounded in `[-384, +384]`, zero multiplications). A 2-round anytime `PLAN -> CRITIQUE -> REVISE` loop (with live `B`-cancel between rounds 1 and 2) raises the critic's own score from a mean of `14.7` to `72.4` on `32/32` probe seeds (the search maximizes an authored table, so this is not a quality measure), persists `ItemType::IdeaPitch = 4` records into `8 KiB` `T4S Slot v1` battery SRAM (`src/save_slots.inc`), and draws a `21x21` tile matrix with three `5x5` finder corners and a `12 B` CRC-16 CCITT payload (`IP1-<24 hex>`) decoded strictly from RGB pixels.
3. **Bindery 5-scene sound-novel proof checker and atomic two-copy SRAM (`#165`, `examples/bindery/bindery.s`):** stores `5 x 20 B` scene cards inside a `128 B` `"BN01"` record (`CRC-16 CCITT` over bytes `0..116`, commit word `$CAFE` written LAST alternating Page A `$B0:6000` and Page B `$B0:7000` on both `4 MiB` FastROM HiROM and `6 MiB` FastROM ExHiROM D24), looks up `#73` planner backdrop IDs (`(kit << 4) | (time << 2) | min(items, 3)`) from cold bank `$C3`/`$41`, and runs a native 65816 fixed-point forward reachability (`$1F`), backward ending (`$1F`), and flag-consistency proof checker refusing all three planted fault classes (`ERR_UNREACHABLE = 1`, `ERR_NO_ENDING = 2`, `ERR_BAD_FLAG = 3`) before any SRAM write. See [Wave 19C dual-core receipts](verification.md#route-finder-idea-machine-pitch-critic-and-bindery-70-69-79-165). Parity tier: emulator (T0 exact on Snes9x and Mesen-S).

## Extended SNES preflight and 3-way 65816 hardware cross-check (#16, #17)

`tools/tokens4snes-cli/src/sfc.rs`, `tools/tokens4snes-cli/src/cpu.rs`, `src/bench_cpu_audit.s`, and `tools/tokens4snes-cli/src/cpu_audit.rs` extend static preflight and 3-way CPU verification across Rust `cpu::Cpu`, Snes9x 1.63, and Mesen-S:

1. **Extended static preflight (`#16`, `preflight-check`):** adds read-only LoROM `< 2 MiB` 64 KiB+ SRAM aliasing rejection (`$00:FFD8 >= $06`, proven on Mesen-S in `#1`), bounded reset-window far-bank (`$40-$7D`/`$C0-$FF`) board-bounds checking, static D3 HDMA `BBADx` (`$210D-$2114` / `$211B-$2120`) + `HDMAEN` (`$420C`) hazard rejection, and range-manifest bank-straddle + header-overlap validation (`check_range_bank_bounds`), each backed by a recomputed-checksum planted failing twin with exact bank/address evidence.
2. **3-way 65816 cross-check (`#17`, `src/bench_cpu_audit.s`, `cpu-audit-check`):** verifies `8` hardware/instruction vectors (`32 B`, `CRC-16 CCITT $e9f7`) identically across analytical expectations, Rust `cpu::Cpu`, Snes9x 1.63, and Mesen-S: `SEP/REP` width switching with hidden `B` preservation (`XBA`, `TCD/TDC`), signed `ADC/SBC` `V`/`C` corners, relocated direct page (`D = $0250`) 24-bit indirect long indexed (`LDA [dp]`, `LDA [dp],Y`, `STA [dp],Y`), `BIT #imm` (`$89`) updating `Z` while preserving `N`/`V`, PPU signed 16x8 multiply (`-32768 * -128 = +4,194,304`, `-127 * 127 = -16,129`), S-CPU unsigned multiply (`255 * 255 = 65,025`) and divide (`1000 / 7 = 142`, `42 / 0 -> $FFFF rem 42`), `$7E:0300 == $00:0300` WRAM mirror, and a native 65816 parent-escape byte scanner, plus a separate post-`HVBJOY` VBlank auto-joypad timing bench (`$0080 -> $0040` across 22 NMIs). See [Wave 20A cross-check receipts](verification.md#extended-snes-preflight-and-3-way-65816-cross-check-16-17). Parity tier: emulator (T0 exact across Rust `cpu::Cpu`, Snes9x, and Mesen-S).
