# Picture planner relation binding

Run the existing planner recipe with `--relation-study` to evaluate generated development captions and held-pair development captions. The study rejects `--final-test`. Keep the data seed, model weights, tokenizer features and integer logits fixed within an arm comparison. Report each model seed separately and keep the original greedy int8 decode as the control. See [#73](https://github.com/pueo-labs/tokens4snes/issues/73).

## Read the relation table

The unit is a directed source concept, relation kind, and target concept. Exact matches require all three. Each missed edge increments the omission count and each unmatched predicted edge increments the extra count. The denominator for recall includes every expected edge, including edges whose subjects are absent from the prediction. A wrong edge can contribute to both counts. The wrong-kind and wrong-target columns compare unmatched expected edges to predicted edges from the same source. Reversal requires the same relation kind with endpoints swapped. Missing-source and missing-target counts refer to predicted subject presence. These error columns can overlap. Near-water is tracked by the original planner's separate side-relation score.

Exact relation sets count captions with identical edge sets, including captions where both sets are empty. The exact-with-required-edges column reports the subset where the reference specifies at least one edge. The paired table counts exact relation sets repaired or broken on the same captions. Exact complete plans and legality provide separate checks, since changing relations may also change which objects can carry a near-water flag. Results describe generated development data. Paraphrases of the same plan are related observations.

## Constrained alternative

Keep the original subject, count, kit, time and gallery predictions. The alternative uses the same highest-scoring positive-margin relation and the same masked target choice for each source as greedy. It changes which of those edges survive the no-chain rule.

At most six subjects yield at most 64 target-role masks and 384 edge checks. For a fixed mask, keep every candidate edge whose source is outside the mask and target is inside it. Such edges cannot chain. Every legal subset is covered by the mask containing its targets. Adding the other consistent edges for that mask increases the objective because each candidate has a positive margin. The search therefore maximizes the sum of the original relation-versus-none margins on this restricted candidate set. Keep greedy on ties and use ascending mask order for other ties.

Both predictions use the same weight tensors and one integer forward pass in the paired study. The search needs no learned bytes or reference labels. The ceiling is a work count, with native instruction cost and scratch still unmeasured. This comparison tests chain-conflict resolution. Missing subjects and edges whose preferred type or target is wrong remain possible.
