# Can a 260K chat model answer from 64 cards?

**Keep candidate D as the chat control.** The strongest two fine-tunes each reproduced 10 of 32 requested facts on independently written questions. They also produced 20 and 23 completed responses other than the required refusal on 32 unsupported questions. Both lost conversational accuracy by the reply loss measure. The [Quick cartridge](chat-v1.md#quick-mode) keeps its deterministic tool on X. None of these six experimental checkpoints is a selectable chat release.

## Two ways to test recall

Each model saw the [same facts](../../test/assist/quick-cards.tsv) in training. The first screen holds out entire request patterns. It asks for two rewordings per fact, one unsupported attribute per fact and two requests each about 31 unseen topics. These 254 development requests test word order and refusal. High recall can come from recognizing a single topic word.

The [second screen](../../test/assist/quick-questions.tsv) has 32 supported questions about distinct cards and 32 outside the deck. It was written separately after training, from the cards alone. No question exactly repeats a generated request. It includes questions about familiar topics that ask for an unavailable fact. For example, knowing the material in Saturn's rings does not explain why it has rings. Overlap with prior general conversation data is unknown. Both screens are public development data.

Score a supported request only if decoding stops with the exact canonical card sentence, including the `Bot: ` prefix and punctuation. On unsupported requests require exactly `Bot: I don't know.`. An unfinished response never passes. A different completed response fails even if it contains a correct paraphrase. This measures adherence to a fixed answer set. It cannot measure general factual accuracy or the usefulness of open conversation.

### Host integer results

All six trials started at [D](chat-v1.md#controller-replays) with 260,032 parameters. Replay is the number of general conversation windows per 128-row batch. Other rows come from generated dialogs. All trials took 640 steps with the same settings except replay count and seed. Increasing replay also reduces the number of card examples seen. The 96 and 112 row trials followed inspection of the 32 row trials. Only the last checkpoint of each run was scored here.

| Replay | Seed | Forms exact /128 | Forms refusal /126 | Questions exact /32 | Questions refusal /32 | Unsupported other /32 | Unsupported unfinished /32 | Chat BPB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| D | control | 0 | 0 | 0 | 0 | 2 | 30 | 1.62179 |
| 32 | 138 | 118 | 54 | 10 | 10 | 20 | 2 | 1.79712 |
| 32 | 139 | 127 | 15 | 10 | 9 | 23 | 0 | 1.79462 |
| 96 | 138 | 76 | 26 | 7 | 7 | 24 | 1 | 1.72570 |
| 96 | 139 | 59 | 48 | 4 | 16 | 14 | 2 | 1.72610 |
| 112 | 138 | 19 | 34 | 1 | 5 | 25 | 2 | 1.71603 |
| 112 | 139 | 16 | 33 | 1 | 8 | 22 | 2 | 1.71728 |

The host screen uses the incremental int8 reference, legacy rounding, 11 fraction bits at each rescale, greedy decoding, a 64-position window and the assistant probe stopping rules. The separate conversation loss uses the original 639 development documents at sequence length 256. Lower BPB is better. More conversation replay recovered some of the loss but sharply reduced recall. Even the best loss here among the adapted models is 0.094 BPB worse than D.

### Native controls

T0 matched on both Snes9x and Mesen-S for all 64 independently written questions using Quick mode on candidate D. X selected six correct cards, declined 26 supported requests, displayed no wrong cards and declined all 32 unsupported questions. Each result appeared two emulated fields after X, excluding entry. The 64 fixed positive keyword tests in the normal regression suite are easier than natural queries.

For each new checkpoint, MARS, LIME and HELLO ran as separate 65816 sequence probes on both emulators in both FastROM and SlowROM. All 72 T1/T2 runs matched generated IDs, KV bytes, final logits and layer checks. The host supplied the prompt IDs and chose when to stop. These are native inference probes. The full panels above were scored on the host. Neither new panel is an interactive neural replay or a physical console measurement.

Both 32-row models correctly generated "Mars has rust red dust." They both answered LIME with "A tadpole is a young frog." Parity reproduces the mistake. For the next experiment, test whether a phrase index can recover more supported questions without increasing false answers. Keep the existing search as a control. Measure the first useful words separately from the role marker.

## Reproduce

Use a fresh directory, the pinned tokenizer and candidate D. Build the Rust CLI and [CUDA trainer](training-playbook.md) locally. Set `$chat` to the same corrected conversation corpus as D. Set `$rows` to 32, 96 or 112, `$seed` to 138 or 139 and `$run` to a fresh location per trial. Generate the data once. The [Rust generator](../../tools/tokens4snes-cli/src/int_replies/quick_study.rs) emits only project-authored dialogs and family tags. The command refuses to overwrite an existing file.

```sh
"$cli" quick-study --out dialogs.txt
"$cli" quick-study --native-prompts native.tsv
"$trainer" corpus --input dialogs.txt --out cards --tokenizer models/tok512.bin \
  --source "Project Quick cards and original request forms" --revision 820749c/cards-v1 \
  --license project-made --teacher none --teacher-license n/a --role development
"$trainer" train --backend cuda --corpus cards --tokenizer models/tok512.bin \
  --run "$run" --init parent --parent models/chat-v1.bin --seed "$seed" \
  --steps 640 --batch 128 --seq 64 --lr 0.0006 --wd 0.01 --eval-every 160 \
  --eval-docs 254 --loss-on replies --prompt-weight 0.1 \
  --replay-corpus "$chat" --replay-rows "$rows"
model="$run/step0000640.bin"
sha=$(sha256sum "$model" | cut -c1-64)
"$cli" quick-study --model "$model" --model-sha256 "$sha" --show
"$cli" eval-int --model "$model" --model-sha256 "$sha" --rounding legacy \
  --fraction-bits 11,11,11 --corpus "$chat" --seq 256 --offset-docs 0 \
  --eval-docs 639 --threads 4 --loss-on replies
for i in 0 1 2
do
  "$cli" probe-cart --model "$model" --model-sha256 "$sha" --probes native.tsv --index "$i" --tokens 64
done
"$cli" quick-check --core "$core" --card-probes test/assist/quick-questions.tsv
```

Repeat the last command with each core. The native probes use a 256-position harness and a 64-decision ceiling. The original probes were rows 254, 258 and 261 in a larger file. The three-line export preserves those inputs. The corpus contains 3,166 training dialogs and 254 development dialogs. It has no sealed split. The generated UTF-8 text SHA-256 is `6bc83fb236b95d8cb2e75553a018fc89dc044e2f6ba8dcd4fc0e1fc85f275fd1`. The corpus manifest also contains the input path.

| Replay | Seed | Recorded final checkpoint SHA-256 |
| --- | --- | --- |
| 32 | 138 | `41ee263db81f7bb3286d66f9a54215cd02142655154a68234e5c5d8ab4e7354c` |
| 32 | 139 | `9ebdc3ecfb71c3ab36597ba87e3a16ba4bb7f94ce8cc64caa330eb8bae1d1404` |
| 96 | 138 | `4500b863a60da4b4eeb713b7e7ac49351f97389eddf3fdc0cfecbafd41cb460a` |
| 96 | 139 | `fd0f4ca5255302104ec705c5997c05deb3312ad6f194f7cfd0c870c8b06b8df4` |
| 112 | 138 | `5aca885706a0924ffcfe68c085db85b6185b191e57f02dab1010bc5f148fa99c` |
| 112 | 139 | `06ae04823b7439c3383e81d60d515144d070d60a13897f90f741b38ae7fe7998` |
