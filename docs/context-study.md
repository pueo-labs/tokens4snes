# What fits in the cache?

For [#24](https://github.com/pueo-labs/tokens4snes/issues/24) and [#26](https://github.com/pueo-labs/tokens4snes/issues/26), the useful comparison is **at the same byte budget within a checkpoint**. At 64 slots, retaining four early positions reduces packed Qwen loss from 0.64363163 to 0.57752789 bits per byte. On the stock integer model it increases loss from 0.845003 to 0.846892. Buying four extra slots improves both. Keep the stock default. Test the four anchors on longer Qwen inputs before choosing a layout.

## Repeat the measurements

Use the [pinned validation text](https://huggingface.co/datasets/roneneldan/TinyStories/blob/f54c09fd23315a6f9c86f9dc80f725de7d8f9c64/TinyStories-valid.txt), the stock model and tokenizer, and the three [tinyqwen2m files](https://huggingface.co/shibatch/tinyqwen2m/tree/a314a0bb3674b870e525433043fbdd95d869b5e7/hf) with the [study pins](qwen-study.md). The source hash starts with `94e431816c4c`. The 300 excerpts total 141,668 UTF-8 bytes, fixture SHA-256 `8be04e94de0435810c751e86ab8fe9e1566144da600446a3383316bfb57796ab`. Start each excerpt at BOS. Teacher force the same bytes with each model's own tokenizer. Run these release CLI commands, substituting local paths.

```text
eval --corpus TinyStories-valid.txt --window full --sinks 0
eval --corpus TinyStories-valid.txt --window 60 --sinks 4
eval --corpus TinyStories-valid.txt --samplers
qwen-tokenizer --input hf --corpus TinyStories-valid.txt --sweep
```

For stock, repeat the second command for each recent+sinks pair below. The [attention sink experiment](https://arxiv.org/abs/2309.17453) motivates preserving the earliest positions. Both runs use absolute positions. Keep the union of the newest W and earliest S positions once each. Compare W+0 with (W minus 4)+4 first, then W+4. KV payload excludes scratch and allocator overhead. BPB is negative log likelihood in bits divided by bytes. Top columns count float argmax agreement with the approximate top one or five. KL is mean float-to-approximate divergence in nats per target. Compare BPB across tokenizers, never per-token loss or hit counts.

## stories260K, current single-round integer path

Model `b0a507e7ad0f`, tokenizer `037cb335abb2`, 66,296 targets. Each row compares float and integer under the **same window**. Sat counts residual saturations. The first 19,200 targets (positions 0 to 63) give 1.489627 integer bits per token throughout. Subsequent bins contain 19,144, 18,892, 9,029 and 31 observations. The final bin is sparse. Full integer BPB has a 95% excerpt bootstrap interval of 0.806145 to 0.839855. The CLI reports per-run intervals. Small differences across rows lack paired intervals.

| W+S | KV bytes | Float BPB | Integer BPB | Top 1 | Top 5 | KL | Sat | Integer bits/token in 64-position bins starting at 64 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| full+0 | variable | 0.817696 | 0.822662 | 96.0058% | 99.9940% | 0.006405 | 4 | 1.828809 / 1.910743 / 1.860036 / 1.332506 |
| 64+0 | 21760 | 0.840433 | 0.845003 | 95.9922% | 99.9925% | 0.006150 | 5 | 1.868217 / 1.992768 / 1.954610 / 1.561603 |
| 60+4 | 21760 | 0.842440 | 0.846892 | 96.1280% | 99.9879% | 0.006042 | 5 | 1.870418 / 1.999158 / 1.966429 / 1.499116 |
| 64+4 | 23120 | 0.838830 | 0.843465 | 96.1189% | 99.9940% | 0.006097 | 5 | 1.862928 / 1.988013 / 1.951746 / 1.529680 |
| 112+0 | 38080 | 0.822749 | 0.827336 | 96.1491% | 99.9909% | 0.006294 | 4 | 1.829354 / 1.926733 / 1.898553 / 1.390632 |
| 108+4 | 38080 | 0.822658 | 0.827436 | 96.1114% | 99.9925% | 0.006284 | 4 | 1.830173 / 1.928494 / 1.894587 / 1.424596 |
| 112+4 | 39440 | 0.821819 | 0.826751 | 96.1400% | 99.9970% | 0.006249 | 4 | 1.829534 / 1.925080 / 1.892474 / 1.387901 |
| 144+0 | 48960 | 0.819118 | 0.824114 | 96.0827% | 99.9925% | 0.006385 | 4 | 1.828809 / 1.916052 / 1.871322 / 1.443489 |
| 140+4 | 48960 | 0.818935 | 0.823887 | 96.1446% | 99.9940% | 0.006369 | 4 | 1.828809 / 1.913513 / 1.873178 / 1.413701 |
| 144+4 | 50320 | 0.818834 | 0.823703 | 96.0948% | 99.9894% | 0.006327 | 4 | 1.828809 / 1.913680 / 1.869902 / 1.424561 |
| 206+0 | 70040 | 0.817779 | 0.822745 | 96.0329% | 99.9925% | 0.006398 | 4 | 1.828809 / 1.910743 / 1.861211 / 1.371320 |
| 202+4 | 70040 | 0.817756 | 0.822807 | 96.0164% | 99.9925% | 0.006403 | 4 | 1.828809 / 1.910743 / 1.862330 / 1.327818 |
| 206+4 | 71400 | 0.817750 | 0.822720 | 96.0179% | 99.9940% | 0.006400 | 4 | 1.828809 / 1.910743 / 1.860887 / 1.350118 |
| 256+0 | 87040 | 0.817696 | 0.822660 | 96.0058% | 99.9940% | 0.006405 | 4 | 1.828809 / 1.910743 / 1.860036 / 1.322107 |
| 252+4 | 87040 | 0.817696 | 0.822659 | 96.0088% | 99.9940% | 0.006405 | 4 | 1.828809 / 1.910743 / 1.860036 / 1.319293 |
| 256+4 | 88400 | 0.817696 | 0.822660 | 96.0088% | 99.9940% | 0.006404 | 4 | 1.828809 / 1.910743 / 1.860036 / 1.322154 |

## tinyqwen2m, host packed weights and KV

45,172 targets. Compare against full float for top one, top five and KL. The packed full-history BPB is 0.54208957. Changed counts top-one changes versus that packed control. Evicted counts targets after the first missing position. All eight layers share a prefix until eviction. The sweep forks each cache only at divergence and cross-checks the first overflowing example for each active policy against a fresh replay. It retains the original 192-position and upstream float checks. Attention and residual math remain floating point.

The first bin has 19,200 observations and 1.502870 bits per token. Remaining bins have 18,973, 6,984 and just 15 targets. Only **one** target exceeds 206 positions. The 256 rows exercise no eviction. Use the separate [longer story control](qwen-study.md) for sustained eviction. The 256+0 row requires 139,264 bytes of KV alone, beyond all 128 KiB of WRAM.

| W+S | KV bytes | Evicted | Changed | Packed BPB | Top 1 | Top 5 | KL | Packed bits/token in 64-position bins starting at 64 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| 64+0 | 34816 | 25972 | 6300 | 0.64363163 | 38671 | 44027 | 0.24101725 | 2.342560 / 2.556096 / 1.982347 |
| 60+4 | 34816 | 25972 | 3169 | 0.57752789 | 41809 | 44696 | 0.08048930 | 1.992208 / 2.168500 / 1.276852 |
| 64+4 | 36992 | 24776 | 2834 | 0.57206333 | 42126 | 44775 | 0.07055510 | 1.964867 / 2.131805 / 1.334574 |
| 112+0 | 60928 | 11679 | 2025 | 0.56405934 | 42807 | 44968 | 0.05843739 | 1.904790 / 2.131097 / 2.059206 |
| 108+4 | 60928 | 11679 | 742 | 0.54653736 | 44070 | 45112 | 0.01306625 | 1.858081 / 1.903643 / 1.555115 |
| 112+4 | 63104 | 10502 | 625 | 0.54560220 | 44156 | 45126 | 0.01089390 | 1.855912 / 1.890454 / 1.608368 |
| 144+0 | 78336 | 2817 | 351 | 0.54483137 | 44372 | 45145 | 0.00929885 | 1.854276 / 1.879632 / 1.435613 |
| 140+4 | 78336 | 2817 | 88 | 0.54235051 | 44627 | 45169 | 0.00165222 | 1.854276 / 1.829664 / 1.269871 |
| 144+4 | 80512 | 2037 | 58 | 0.54218814 | 44655 | 45170 | 0.00127581 | 1.854276 / 1.826354 / 1.277783 |
| 206+0 | 112064 | 1 | 0 | 0.54209188 | 44705 | 45172 | 0.00056804 | 1.854276 / 1.824127 / 1.405258 |
| 202+4 | 112064 | 1 | 0 | 0.54208958 | 44705 | 45172 | 0.00056753 | 1.854276 / 1.824127 / 1.383505 |
| 206+4 | 114240 | 0 | 0 | 0.54208957 | 44705 | 45172 | 0.00056753 | 1.854276 / 1.824127 / 1.383403 |
| 256+0 | 139264 | 0 | 0 | 0.54208957 | 44705 | 45172 | 0.00056753 | 1.854276 / 1.824127 / 1.383403 |
| 252+4 | 139264 | 0 | 0 | 0.54208957 | 44705 | 45172 | 0.00056753 | 1.854276 / 1.824127 / 1.383403 |
| 256+4 | 141440 | 0 | 0 | 0.54208957 | 44705 | 45172 | 0.00056753 | 1.854276 / 1.824127 / 1.383403 |

## Stock sampler controls

Twenty prompts, seed `0x1234`, 96 generated IDs per prompt, 1,920 per policy. Dictionary and sentence scores and the composite rubric are automated proxies. Greedy with DRY reduces repeated trigrams with a smaller change in word trigram perplexity than the repetition-penalized top-four run. No listener or reader preference is implied.

| Policy | Distinct pairs | Repeated triples | Dictionary | Sentence | Word trigram PPL | Rubric | ID SHA-256 prefix |
|---|---:|---:|---:|---:|---:|---:|---|
| greedy | 0.8495 | 0.0888 | 1.0000 | 0.8667 | 61.44 | 0.9259 | `a3b0bccb697a` |
| greedy+DRY | 0.9163 | 0.0207 | 0.9990 | 0.8681 | 66.37 | 0.9488 | `ecd4a29db45a` |
| top4 t0.7+rep | 0.9726 | 0.0053 | 0.9989 | 0.8065 | 139.93 | 0.9334 | `ed8fc8b5a410` |
| top4 t1.0 | 0.8547 | 0.0915 | 1.0000 | 0.8374 | 69.70 | 0.9153 | `fe558bf7cfee` |
| MinP0.08+DRY | 0.9237 | 0.0319 | 0.9809 | 0.8131 | 238.32 | 0.9207 | `c86ef3249d56` |

This is host evidence. Fully integer Qwen, matched Qwen generation, interrupted native KV reuse, longer tails and blinded quality comparisons remain separate gates.
