# Should Jackdaw alternate practice after every two examples?

Keep the current tutorial. In 576 paired schedules, switching actions after
every two examples improved the median by six correct answers out of 40.
The tenth percentile was **four fewer** correct answers. That fails the
[advance rule](https://github.com/pueo-labs/tokens4snes/issues/290) of
at least two more at the median and no loss at the tenth percentile.

## What lesson order changes

The original bench cycles four correct actions. A rule that simply repeats
the last praised action gets zero correct in its last 40 teaching events.
Group the same examples by action and that rule nearly catches up to the
learner. The live learner lost to repetition in 3,801 grouped schedules and
tied in another 3,627. Those cases are easy to miss in the total score.

| Order | Schedules | Answers scored | Live | Majority | Last praised | Authored rule | Frozen |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original | 1 | 40 | 37 | 1 | 0 | 40 | 37 |
| Shuffled | 100 | 4,000 | 3,477 | 639 | 915 | 4,000 | 3,402 |
| Grouped | 13,824 | 552,960 | 504,769 | 127,872 | 501,120 | 552,960 | 301,368 |

Each schedule starts from the same clean state. The live model predicts
before receiving feedback. Majority counts praised actions, breaking ties
in favor of the higher action index. The authored rule knows the target
mapping. Frozen stops updating after event 80. Score events 81 through
120, excluding the reversal. Continued updates help particularly when
the next action often repeats. This comparison alone cannot establish
what the bird retained from earlier lessons.

## Test retention without feedback

Split the original lessons into three blocks of 40. Keep each observation,
action and reward together, including examples with zero reward. In each
block, group the ten examples for each action in their original relative
order. The 24 possible action orders give 24 cubed schedules.

For the separate practice comparison, use only the first two blocks to
teach. For each group order A, B, C, D, compare ten of each in turn with
five repeats of AABB followed by five of CCDD. Test both trained models
on the original third block, ten questions per action, with learning off.
Count each training pair once, irrespective of test order. Alternating
won 426 pairs, tied 43 and lost 107. Gains are alternating minus grouped.
The median averages ranks 288 and 289. The nearest-rank tenth percentile
is rank 58. These are fixed schedules, not independent human players.

## Reproduce

From the repository root run the Rust tool. No model files are needed.

```sh
cargo run --release --locked --manifest-path tools/tokens4snes-cli/Cargo.toml -- lesson-order
cargo run --release --locked --manifest-path tools/tokens4snes-cli/Cargo.toml -- lesson-order --full --rows
```

The first run checks the original and seeds 1 through 100. Each seed
drives one xorshift32 stream with shifts left 13, right 17, left 5.
Each block uses descending Fisher-Yates, taking the next word modulo the
remaining length. The second run adds the exhaustive panel. Use
`--rows` to append two tables to the full summary. The first gives each
score and live minus each baseline. The second gives each pair of
practice scores. Order IDs index the lexicographic permutations of
actions 0 through 3, starting at zero. The full panel stays outside CI.

Pass `--core <libretro.so>` once per emulator to check three sample traces.
Snes9x and Mesen-S both matched all 200 predictions and the Rust learner
state exactly (T0). Seed 1 keeps the usual reversal. The two practice
replays use ranks 0 and 23, then 40 common questions and 80 neutral
padding events. Neither the questions nor the padding updates the model.

| Sample | Learner state CRC on both cores |
| --- | --- |
| Original separate `learners-check` | `ab8c` |
| Shuffle seed 1 | `76b1` |
| Grouped practice | `b54a` |
| Alternating practice | `d85d` |

Only these sample replays have emulator evidence. The schedule totals
come from the Rust host. The [saved bench receipt](playtest.md#offline-learner-receipt)
still requires the original ROM and its original 200 lessons.
