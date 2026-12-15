# Picture planner relation binding

Run the existing planner recipe with `--relation-study` to evaluate generated development captions and held-pair development captions. The study rejects `--final-test` and stops before training if either development split contains an exact caption from training. The canonical plan and held-pair splits provide the structural separation. Caption checks compare exact strings, so wording variants and feature collisions can still occur. Keep the data seed, model weights, tokenizer features and integer logits fixed within an arm comparison. Report each model seed separately and keep the original greedy int8 decode as the control. See [#73](https://github.com/pueo-labs/tokens4snes/issues/73).

## Read the relation table

The unit is a directed source concept, relation kind, and target concept. Exact matches require all three. Each missed edge increments the omission count and each unmatched predicted edge increments the extra count. The denominator for recall includes every expected edge, including edges whose subjects are absent from the prediction. A wrong edge can contribute to both counts. The wrong-kind and wrong-target columns compare unmatched expected edges to predicted edges from the same source. Reversal requires the same relation kind with endpoints swapped. Missing-source and missing-target counts refer to predicted subject presence. These error columns can overlap. Near-water is tracked by the original planner's separate side-relation score.

Exact relation sets count captions with identical edge sets, including captions where both sets are empty. The exact-with-required-edges column reports the subset where the reference specifies at least one edge. The paired table counts exact relation sets repaired or broken on the same captions. Exact complete plans and legality provide separate checks, since changing relations may also change which objects can carry a near-water flag. Results describe generated development data. Paraphrases of the same plan are related observations.

## Constrained alternative

Keep the original subject, count, kit, time and gallery predictions. The alternative uses the same highest-scoring positive-margin relation and the same masked target choice for each source as greedy. It changes which of those edges survive the no-chain rule.

At most six subjects yield at most 64 target-role masks and 384 edge checks. For a fixed mask, keep every candidate edge whose source is outside the mask and target is inside it. Such edges cannot chain. Every legal subset is covered by the mask containing its targets. Adding the other consistent edges for that mask increases the objective because each candidate has a positive margin. The search therefore maximizes the sum of the relation-versus-none margins on this restricted candidate set. Each Q24 logit is widened to a signed 128-bit integer before subtraction, and the search sums the resulting integer margins exactly. Keep greedy on ties and use ascending mask order for other ties.

Both predictions use the same weight tensors and one integer forward pass in the paired study. The search needs no learned bytes or reference labels. The ceiling is a work count, with native instruction cost and scratch still unmeasured. This comparison tests chain-conflict resolution. Missing subjects and edges whose preferred type or target is wrong remain possible.

## Bounded integer pairwise source-target relation scorer

`tools/tokens4snes-train/src/planner/pair_rel.rs` trains a bounded integer scorer over legal directed `(source, target)` pairs and five relation classes (`0=NONE, 1=ON, 2=BY, 3=IN, 4=UNDER`) using caption-anchored directional span features (order, token distance, intervening present concepts, intervening unigrams and bigrams, trailing reversed-clause tokens) plus quantized base-planner margins. Inference is exact integer arithmetic (`i8` weights, `i64` accumulators, `i128` margins) at a fixed payload of **2,680 bytes** (`2,560 B` sparse, `60 B` dense, `60 B` bias and Q24 scale). Run `planner --plans 40000 --paraphrases 4 --epochs 8 --ternary-epochs 0 --pair-epochs 6 --threads 8 --buckets <8192|8128> --dim 32 --hidden 128 --votes --relation-study --seed <1|2>` (no WordNet directory, development-only, zero caption overlap with training). Reducing the base table from `8,192` to `8,128` buckets saves `3,520 B`, making the combined `8,128 + pairwise` payload (`622,968 B`) `840 B` smaller than the `8,192` compact control (`623,808 B`).

**Held-pair paraphrases (`dev-combo paraphrase`, 6,804 captions, 8,417 expected edges, 5,773 captions with required edges; host integer arithmetic, no sealed run):**

| Variant and seed | Payload B | Matched | Missed | Extra | Reversed | Wrong kind | Wrong target | Required exact / 5,773 | Exact plans | Paired wins / losses vs greedy |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| keyword baseline | n/a | 833 | 7,584 | 774 | 0 | 28 | 543 | 387 | 152 (2.2%) | n/a |
| compact-8192 s1 int8 greedy | 623,808 | 4,209 | 4,208 | 2,809 | 124 | 124 | 1,703 | 1,995 | 2,488 (36.6%) | control |
| compact-8192 s1 int8 pairwise+constrained | 626,488 | 6,226 | 2,191 | 975 | 10 | 36 | 514 | 3,694 | 3,841 (56.5%) | 1,818 / 127 |
| compact-8192 s2 int8 greedy | 623,808 | 4,237 | 4,180 | 2,688 | 110 | 108 | 1,589 | 2,033 | 2,442 (35.9%) | control |
| compact-8192 s2 int8 pairwise+constrained | 626,488 | 6,137 | 2,280 | 971 | 9 | 35 | 506 | 3,592 | 3,746 (55.1%) | 1,640 / 76 |
| equal-payload-8128 s1 int8 greedy | 620,288 | 4,345 | 4,072 | 2,771 | 92 | 132 | 1,663 | 2,028 | 2,428 (35.7%) | control |
| equal-payload-8128 s1 int8 pairwise+constrained | 622,968 | 6,432 | 1,985 | 834 | 6 | 38 | 368 | 3,868 | 3,978 (58.5%) | 1,919 / 95 |
| equal-payload-8128 s2 int8 greedy | 620,288 | 4,142 | 4,275 | 3,034 | 161 | 108 | 1,654 | 1,820 | 2,213 (32.5%) | control |
| equal-payload-8128 s2 int8 pairwise+constrained | 622,968 | 5,711 | 2,706 | 779 | 4 | 28 | 427 | 3,346 | 3,437 (50.5%) | 1,644 / 115 |

Across both seeds at strictly smaller total payload (`622,968 B` vs `623,808 B`), the pairwise scorer cut wrong targets by 73% to 78%, cut reversals by 93% to 97%, cut wrong kinds by 71% to 74%, and raised exact complete plans on held-pair paraphrases from `32.5%-36.6%` to `50.5%-58.5%` (every plan 100% legal). Add `--export-pkg <dir>` to export the trained model and pairwise scorer as a validated `t4s-pkg-v1` family `2` (`picture-planner`) package.
