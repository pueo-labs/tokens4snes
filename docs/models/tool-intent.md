# Can a small classifier route tools on the SNES?

**Keep the rules control.** An 8,196-weight integer classifier can read a request and pick a class on the 65816. In the December 14 development comparison, strict argument checks erased the apparent gain from better intent recognition. Relaxing the checks admitted false calls. No candidate can change live state.

## Reproduce a comparison

Use a [verified synthetic tool-trace corpus](training-playbook.md) with the pinned tok512 tokenizer. Keep training files and fitted weights outside Git. The following example uses the public [rewritten requests](../../test/assist/intent-dev.tsv). Reserve those operations when making a new corpus. The checks reject overlap. Use a fresh output name for every fit.

```sh
tokens4snes-cli tool-intent fit --corpus "$CORPUS" --seed 138 --ranged --varied --out router.t4i
SHA=$(sha256sum router.t4i | cut -c1-64)
tokens4snes-cli tool-intent ask --model router.t4i --model-sha256 "$SHA" --request "Roll 2d6."
for core in "$SNES9X" "$MESEN_S"
do
  tokens4snes-cli tool-intent check --corpus "$CORPUS" --seed 138 --ranged --varied \
    --model router.t4i --model-sha256 "$SHA" --probes test/assist/intent-dev.tsv --show --core "$core"
done
```

Omit `--core` for a host comparison. Omit either or both recipe flags on **both** fit and check for the other arms. Use trusted local libretro cores. The host fitter is a sequential integer averaged perceptron. It runs on the CPU. See [the hash, accumulator and storage bounds](../math.md#sparse-intent-scores).

- Read only the training split. Verify token and index digests and decode the trace framing. Recover positive calls from the generator's exact request templates. Verify deterministic results and check dice totals against their legal range. The source trace omits the initial dice state. Use the trace generator's replay check for that state. The classifier sees only request text.
- `--varied` derives up to three new positive phrasings and three nearby negatives per distinct positive operation from training data alone. `--ranged` keeps six numeric categories instead of masking every number alike. Both modes learn from synthetic labels without a teacher service.
- The 8,341-byte file contains 64 ASCII hex bytes of manifest SHA-256, a little-endian u64 seed, one variation flag byte, a 32-byte SHA-256 of the ordered training examples, eight version bytes, 8,196 coefficients and a SHA-256 of the version and coefficients. Each example contributes a little-endian u16 request length, request bytes and one class byte. The version is `T4INT01` (masked) or `T4INT02` (ranged) followed by NUL. Pin the whole file hash.
- Check refits and verifies byte identity before reading probes. Reject normalized request overlap, including generated variants. Exclude matching positive operations across all phrasing, reversed multiplication operands and dice RNG states. Count matching feature vectors separately. This check cannot establish independence from unrelated pretraining corpora.
- Labels, start state, result and end state enter only after prediction for scoring. Require exact ordered arguments and resulting value and RNG state. Count wrong positive calls separately from attempts on negative controls. The [slot control](tool-slots.md) explains why a correct arithmetic result alone is insufficient.

## December 14 development results

The [chat retention comparison](assistant.md#retaining-chat-during-tool-training) supplies the 1,500-family contrast corpus and two earlier panels. The new panel changes the phrasing of the same 57 development families, retaining the same ordered labels and states. These panels are correlated. None is a sealed quality test. The masked pilot exposed a training collision before the other recipes were compared.

| Input | SHA-256 |
| --- | --- |
| Training manifest | `828c44002b21afe7cd55cd0d47f355d4520b59bc8b5b94f4273c6ba0dd10e7ca` |
| Familiar, 60 calls in 30 families | `7a89c18bdfe3d40f290469fd4901e5439065fc9c68e2afaf519943b2ced5c3e3` |
| Unfamiliar, 30 calls and 30 controls | `6914d2c0f568269731155f90300f5f36b26f8515da62849c9c4d28e9aa2404d6` |
| Rewritten, 30 calls and 30 controls | `4404dd3e9ab7f27635fa64c31689a97d84f948479629bbba569b1b42fc5ad46f` |

For each distinct training feature vector, subtract the largest class count from its row count. The sum lower-bounds training mistakes for any deterministic classifier using those features. A zero floor gives no generalization guarantee.

| Recipe | Rows | Distinct vectors | Error floor | Model SHA-256 prefixes for seeds 138 and 139 |
| --- | ---: | ---: | ---: | --- |
| Masked | 5,904 | 17 | 495 | `09cd2ab9b262`, `c3f3949bac4b` |
| Ranged | 5,904 | 58 | 0 | `f9064ff496cc`, `5f2679bbab1b` |
| Varied | 14,760 | 77 | 495 | `548fbac68b38`, `28ea72d34d56` |
| Both | 14,760 | 260 | 0 | `f5f2a95bbb3f`, `8ecf3d01e5af` |

Each pair below gives counts for seeds 138 and 139 in order. Correct intent means that a supported request selected its labeled tool. A false intent means a control selected any tool, before binding. Each denominator is 30.

| Recipe | Unfamiliar correct | Unfamiliar false | Rewritten correct | Rewritten false |
| --- | ---: | ---: | ---: | ---: |
| Masked | 7, 15 | 8, 14 | 1, 17 | 6, 18 |
| Ranged | 14, 9 | 14, 8 | 13, 10 | 12, 11 |
| Varied | 20, 18 | 15, 12 | 21, 19 | 18, 13 |
| Both | 20, 18 | 12, 13 | 22, 21 | 16, 16 |

The strict binder consumes the entire request. It accepts decimal and simple spelled numbers through ninety-nine, larger legal decimal metre values and some implied single-die counts. Binding alone tries all grammars and requires a unique result. The learned route permits only the predicted class. Compare rules followed by each fallback to isolate what the classifier adds.

| Policy, both flags | Familiar exact / 60 | Unfamiliar exact / 30 | False / 30 | Rewritten exact / 30 | False / 30 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rules | 60 | 4 | 0 | 1 | 0 |
| Binding alone | 60 | 4 | 0 | 1 | 0 |
| Learned with strict binding | 60, 60 | 4, 4 | 0, 0 | 1, 1 | 0, 0 |
| Rules then binding | 60 | 4 | 0 | 1 | 0 |
| Rules then learned | 60, 60 | 4, 4 | 0, 0 | 1, 1 | 0, 0 |
| Offline learned with literal copying | 57, 57 | 10, 10 | 0, 1 | 10, 10 | 2, 2 |

All rows in this last table had zero wrong calls on positive cases. Other positive cases abstained. The familiar set has no negatives. Literal copying accepts legal decimal slots without proving what the user asked. A unit reversal or unrelated number can therefore produce an apparently legal tool call. Keep this arm offline.

For comparison, run `probe-int --typed-tools --positions 256 --tokens 64` on the rewritten panel with step 800 from the 32-row replay runs. Use legacy 11,11,11 for the stock shape and single rounding at 8,8,9 and 6,6,9 for the larger shapes. These host integer decoders must generate a complete call. False attempts include malformed call lines. Neither their training objectives nor their output spaces match the classifier's.

| Language checkpoint | Exact calls / 30 | False attempts / 30 |
| --- | ---: | ---: |
| 260,032 parameters | 0, 0 | 3, 0 |
| 1.1M | 0, 0 | 5, 7 |
| 3.5M | 1, 0 | 9, 3 |

## Native boundary

Snes9x and Mesen-S reproduced both T0 diagnostics on all eight fits across 180 panel rows, or 1,440 comparisons per path per core. One path receives precomputed IDs. The other receives raw ASCII and compares every byte of the feature bitmap, including padding. Both compare all four signed scores and the winning class, including abstention on ties. The raw ROM SHA-256 for the rewritten panel with both flags and seed 138 is `8d4b871e58e39bfc5cd17eeb4e5dba3b672441af1014a486a8f277c343b52749`. The platform checks exercise synthetic weights and arithmetic boundaries without needing a training corpus.

This proves classification on diagnostic ROMs. The host still binds arguments and scores private state. Live dispatch, controller confirmation, reply quality, turn latency and hardware behavior remain open. Next compare explicit controller selection with a bounded argument parser that handles word numbers and direction. Freeze both before collecting new request families. A selected tool still needs refusal and confirmation checks.
