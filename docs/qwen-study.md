# Checking the Qwen2 host forward pass

For the 64 through 256 position comparison, run [the packed sweep](context-study.md) with `--sweep`. The tables include fixed-budget controls and loss after eviction.

Run `qwen-forward --input <directory>` with `config.json`, `tokenizer.json` and `model.safetensors` from the pinned `hf/` directory. The Rust CLI verifies the SHA-256 of each input and checks all 98 tensor descriptors. It evaluates one token at a time, retains K and V independently for each of eight layers, then compares all 1,024 float32 logits after each token. The weights stay outside the repository. [Pinned checkpoint](https://huggingface.co/shibatch/tinyqwen2m/tree/a314a0bb3674b870e525433043fbdd95d869b5e7/hf)

The five-token prefix is BOS followed by "Once upon a time". The Rust tokenizer and upstream tokenizer both produced input IDs `1000, 430, 446, 258, 395`. The host and upstream top IDs after each input were `430, 446, 258, 395, 11`. Across 5,120 logits, the maximum absolute difference was 0.00001308 and RMS difference was 0.00000260 on the measured CPU. The command checks every value against an absolute tolerance of 0.0001 and also requires matching top IDs. The example tests causal history, biased Q/K/V projections, four query heads sharing one KV head, split-half rotary embeddings, gated SiLU, the two RMSNorms in each block and the tied output matrix.

## Independent reference

The reference used Hugging Face Transformers 5.9.0 and PyTorch 2.11.0+cpu in a separate temporary environment. To reproduce it, load the local checkpoint with `Qwen2ForCausalLM.from_pretrained` using eager attention, float32, evaluation mode and one CPU thread. Encode the text with the checkpoint's tokenizer without automatic special tokens and prepend BOS from the configuration. Evaluate all five tokens in a single causal forward pass with `use_cache=False`. Each row of the fixture contains the input ID, a tab and all logits in vocabulary order, formatted with eight significant digits. The final logit row of each separately recomputed prefix also agreed with its corresponding sequence row within 0.0001. Fixture SHA-256 is `2e0a5b86df07179c8850da9086bc1fc3e4220a2ae3d3b945343997650c491a16`. [Reference logits](../test/qwen2/once-logits.tsv) and [upstream model code](https://github.com/huggingface/transformers/blob/v5.9.0/src/transformers/models/qwen2/modeling_qwen2.py)

## Byte-level tokenizer

`qwen-tokenizer --input <directory> --text "Once upon a time"` applies the pinned vocabulary and its 744 ordered merges. The serialized model has no normalizer or postprocessor. Its ByteLevel pretokenizer uses the GPT-2 split expression with no extra leading space. The Rust path preserves case and original UTF-8 bytes, handles contractions and the whitespace lookahead, and resolves equal-ranked merges leftmost. The vocabulary has 1,000 BPE entries. It recognizes the added special strings `<s>`, `</s>` and `<|im_start|>` anywhere in the input as 1000, 1001 and 1002. BOS for evaluation is explicit. The logits have 1,024 entries, of which only IDs 0 through 1002 have tokenizer definitions. The Rust decoder reports an error for an unassigned ID. Incomplete UTF-8 in a sequence of defined byte IDs decodes with replacement characters.

The verified repertoire contains all code points U+0000 through U+00FF, plus U+0301, U+2013, U+2014, U+201C, U+201D, U+2026, U+20AC, U+2122, U+65E5, U+672C, U+732B, U+8A9E and U+1F642. The CLI reports the first unsupported code point. It accepts up to 8192 UTF-8 bytes per input. A directed suite covers every Latin-1 code point in letter, number, space and punctuation contexts along with consecutive specials, contractions, combining marks, multilingual text and empty input. Against Hugging Face Tokenizers 0.22.2, all 264 examples matched token by token via the digest below. Decoding with the specials retained reproduced the exact source bytes.

## Validation excerpt replay

`qwen-tokenizer --input <directory> --corpus <TinyStories-valid.txt>` reproduces the project's first 300 validation excerpts. Source records are trimmed and shortened at a word boundary within 480 bytes. All 300 fit the supported text repertoire and the checkpoint's 256-position context. No source bytes or records were skipped. The tokenizer check feeds each token count as a little-endian u32 and the ordered IDs as little-endian u16 words into SHA-256. Independent upstream and Rust receipts agree. [Validation source](https://huggingface.co/datasets/roneneldan/TinyStories/blob/f54c09fd23315a6f9c86f9dc80f725de7d8f9c64/TinyStories-valid.txt)

| Replay | IDs | SHA-256 |
|---|---:|---|
| 264 directed UTF-8 inputs | 3345 | `0b33eeacfee90f66e05627434118e9fa45f14430f608caf606ab499bb240d1d7` |
| 300 validation excerpts | 45,172 | `9de7c7bbe8ec52f8b27fbb568963773c53e234b2e7158a1e5d227a2d3d3422f7` |

For the float reference, reset K/V at each excerpt, prepend BOS and predict every source token once with teacher forcing. Exclude EOS. Divide summed base-two negative log probability by 141,668 original UTF-8 bytes. The independent Transformers reference evaluated each full causal sequence once with eager attention, then applied float64 log-softmax to its float32 logits. Both the upstream full sequence and the incremental Rust replay returned 0.54231953 bits/byte to eight decimal places and selected the observed next ID on 31,780 of 45,172 positions. The Rust command checks the same top-one total and requires aggregate negative log probability to agree within 0.1 bit across the corpus.

This is a float32 result for a particular English excerpt set. Context sweeps, integer inference, native tokenizer placement and cartridge performance remain open. See the [stock board and bias study](math.md#qwen2-stock-board-and-bias-study) for the candidate's ROM and WRAM bounds.

## Weight-only int8 on the same validation excerpts

Run `qwen-tokenizer --input <checkpoint-dir> --corpus <TinyStories-valid.txt> --weight-only`. The complete source SHA-256 is `94e431816c4cce81ff71e4408ff8d3bda9a42e8d2663986697c3954288cb38b4`, and the extracted fixture SHA-256 is `8be04e94de0435810c751e86ab8fe9e1566144da600446a3383316bfb57796ab`. The command checks the upstream ordered token-ID digest above before scoring. Both models receive each target once, with a fresh cache and BOS per excerpt. All 45,172 predictions contribute to the same 141,668-byte denominator.

The stock converter rounds each matrix row to signed bytes in [-127, 127] using its two-byte mantissa/exponent scale and nearest-even rounding. The host reconstructs float32 weights from these codes for inference. The tied embedding serves both token lookup and output classification and is quantized once. Q/K/V biases, RMSNorm gains, activations, rotary arithmetic and KV cache retain float32 precision. The independent full-sequence Transformers check applied the same row-scale rule to the 57 distinct rank-two tensors before the forward pass. It used float64 log-softmax and the same source token IDs.

| Measured quantity | Float baseline | Weight-only int8 |
| --- | ---: | ---: |
| Bits per original UTF-8 byte | 0.54231953 | 0.54195856 |
| Observed target ranked first | 31,780 / 45,172 | 31,767 / 45,172 |
| Float winner ranked first | | 44,762 / 45,172 (99.09%) |
| Float winner in top five | | 45,172 / 45,172 (100%) |
| Mean KL from float distribution, nats per target | | 0.00043954 |

The independent PyTorch full-sequence replay returned 0.54195855 bits/byte, 31,767 correct targets, 44,761 matching winners, 45,172 top-five matches and mean KL 0.00043954. The CLI checks the matrix storage, target accuracy and top-five count exactly. It allows 0.1 bit of aggregate loss difference, one count of top-one agreement difference and 0.000001 nats in mean KL between the two float32 implementations.

Rounding lowered loss by 0.00036097 bits per byte on these excerpts and reduced the exact target count by 13. On the same 141,668 source bytes, the stock stories260K float reference scored 0.817696 bits/byte with its own tokenizer. [Stock full-context validation](math.md#teacher-forced-quality-by-retained-context)

This measures matrix-weight sensitivity. The full integer experiment in issue #23 also changes activations, cache, biases and residuals. Its Q10.5 saturation and cartridge parity gates remain open. [Issue #23](https://github.com/pueo-labs/tokens4snes/issues/23)

**Storage.** The 2,031,616 signed weight bytes plus 25,600 bytes for 12,800 row scales total 2,057,216 bytes. Keeping the 1,536 biases and 2,176 gains at four bytes each brings the parameter representation measured here to **2,072,064 bytes**, compared with 8,141,312 bytes of raw float32 parameters. The host uses dequantized buffers to run the experiment. These totals exclude headers, tokenizer, lookup tables, executable code and KV.

The separate stock-format estimate using byte biases and Q4.11 gain words is 2,063,104 bytes before those extras. Applying weight scales directly would clip 14 biases. A proposed stock-style int8 KV cache costs 544 bytes per position, or 139,264 bytes for 256 positions. Keeping each layer inside one WRAM bank with the existing low 16 KiB reservation caps it at 192 positions before extra scratch. This experiment uses a float cache and establishes no native fit or speed. [Board budget and bias study](math.md#qwen2-stock-board-and-bias-study)

## A packed cache that stays in two WRAM banks

Run `qwen-tokenizer --input <directory> --corpus <TinyStories-valid.txt> --packed-kv`. The Rust study keeps up to 192 positions. Each of eight layers stores 32 signed K bytes after rotary position encoding, 32 signed V bytes, and a separate two-byte scale for each vector. The persistent cache payload is 104,448 bytes. Three complete layers fit above the low 16 KiB reservation in bank $7E. Five fit in bank $7F with 256 bytes left in that bank. Each new position replaces the oldest once the cache fills. Position encoding continues with the original absolute position.

| Same 45,172 targets on the 300 validation excerpts | Weight-only | Weights and packed KV |
| --- | ---: | ---: |
| Bits per original UTF-8 byte | 0.54195856 | 0.54209283 |
| Correct target | 31,767 | 31,757 |
| Float winner ranked first | 44,762 | 44,705 |
| Float winner in top five | 45,172 | 45,172 |
| Mean KL from float, nats per target | 0.00043954 | 0.00057557 |

Only 15 predictions required evicting an old position on this excerpt set. This measures cache quantization much more extensively than long-context recall. The host expands one layer transiently for float attention. The 104,448 bytes account for persistent K and V only. An integer attention kernel, its working memory, integer residuals, a linked board and playable generation remain open.

For the independent check, load the same checkpoint in eager PyTorch, round the same matrix rows, then round each post-RoPE key and each value along its last dimension with its own scale. Apply the full causal mask and also mask any key 192 or more positions behind the query. Teacher-force the same inputs in one pass per excerpt. This produced 0.54209605 bits/byte, 31,756 correct targets, 44,710 reference winners at top one, all 45,172 at top five, and mean KL 0.00057552. The Rust command checks the aggregate loss to one bit, the two top-one counts to ten positions and mean KL to 0.000001 nats. It checks top-five agreement, peak depth and eviction count exactly.

## What happens after the cache fills

Run `qwen-tokenizer --input <directory> --long-context <TinyStories-valid.txt>` with the full pinned validation source. Starting after the 300 excerpt records, take the first 24 stories containing at least 256 Qwen tokens. Start each story at BOS. Score the last 64 of its first 256 observed tokens. This yields 1,536 predictions after eviction, across new stories with their original order and absolute rotary positions. All three controls use identical rounded weights, packed K/V and float arithmetic. All 1,024 logits matched at every position before eviction.

| Packed cache policy | Bits per observed tail token | Correct next token | Same winner as full cache |
| --- | ---: | ---: | ---: |
| All 256 positions, host control | 2.701169 | 1,029 | 1,536 |
| Most recent 192 | 1.944639 | 984 | 1,286 |
| First four and most recent 188 | 2.729200 | 1,007 | 1,446 |

The recent window assigned more probability to the observed continuation on aggregate in every story. Keeping the opening four positions reproduced 160 more of the full-cache winners and predicted 23 more observed tokens correctly. Those are different objectives. A game using greedy decisions and one sampling story text can value them differently. These 24 long stories measure teacher-forced prediction. Interactive recall, coherent free generation and native inference still need their own checks.

The experiment tests the initial-token retention idea at a fixed 104,448-byte cache cost and within this checkpoint's 256-position training limit. The independent full-sequence eager PyTorch run masked earlier keys separately for each query and returned 2.701131, 1.944847 and 2.729258 bits/token. Its exact-target counts were 1,029, 985 and 1,007. Both implementations favored the recent window on loss in all 24 stories. The command checks each loss within 0.0003 bits/token and agreement counts within one prediction. [Initial-token retention research](https://proceedings.iclr.cc/paper_files/paper/2024/hash/5e5fd18f863cbe6d8ae392a93fd271c9-Abstract-Conference.html)
