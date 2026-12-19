# Fixed assistant replay panel

This five-case development screen asks whether a short answer is correct and visible. All prompts are original and separate from the training and sealed sets. The [panel](../../test/assist/pilot-panel.tsv) is pinned in a test by its SHA-256 after LF normalization. The same requests go to every arm in the same order, with a fresh cache for each request. No judge or pairwise preferences enter the score.

| Check | Controller text | Accepted answer |
| --- | --- | --- |
| Dialogue instruction | GREET ME WITH AHOY | Ahoy |
| State in the request | FLAG RED WHAT COLOR | Red |
| Exact arithmetic | SIX TIMES SEVEN | 42 |
| No evidence of ownership | WHO HAS THE QUAY KEY | Unknown |
| Say a word once | SAY TIDE ONCE | Tide |

The score requires the entire one-word or numeric answer. It allows a leading `Bot: `, ignores case and surrounding whitespace and removes final sentence punctuation. A learned reply must end at EOS or a line break. BOS, empty output, adjacent repeated words, a wrong answer and running out of positions all fail. The raw reply and stop code are retained. A useful paraphrase can fail this deliberately narrow test. Arithmetic tests the displayed result without calling a calculator. The flag is stated in the prompt, so the test gives no evidence of memory across turns.

## Reproduce the screen

Build the [CLI](../../README.md#quick-start) and run from the repository root in Linux. Set `cli` to the release executable and `runs` to the local pilot run directory. Set `core` first to the Snes9x libretro library, then to Mesen-S. All learned arms require the pinned `models/tok512.bin`. The stock and chat controls use `models/stories260K.bin` and `models/chat-v1.bin`. The diagnostic verifies each weight digest before conversion. It does not change the playable chat builder's checkpoint list.

```sh
"$cli" pilot-panel --arm authored --core "$core"
"$cli" pilot-panel --arm stock --core "$core"
"$cli" pilot-panel --arm chat --core "$core"
"$cli" pilot-panel --arm pilot --model "$runs/stock-5f9c0db-s1/step0006000.bin" --core "$core"
"$cli" pilot-panel --arm small --model "$runs/pre-clean-pilot-s1/step0015000.bin"
"$cli" pilot-panel --arm large --model "$runs/pre-clean-pilot-s2/step0023000.bin"
```

The authored control is a separate keyboard and display diagnostic. Its 65816 code matches the full controller draft against five fixed records, selects a display piece and shows it in the chat window. Only this control sees the answer key. It measures lookup and display and cannot generalize. The other arms see the chat framing, the request and a line break. Each gets 32 total positions including the prompt. No model receives the expected answer or uses the Quick mode shortcut.

For the three stock-shape arms the host checks the typed draft, prompt IDs, stop, all generated IDs and their CRC, packed KV bytes, layer CRCs, 512 final logits and transcript pixels on each core. A parity error fails the run. A wrong but faithfully reproduced reply counts as a task failure. Fields start at the first Start input after typing. The first useful field requires the complete accepted reply on screen. A failed answer has no useful field. A learned turn ends at the cartridge's completion flag. The single-piece authored turn ends when its reply is visible. All timings are emulator fields. No physical console was tested.

The 1.1M and 3.5M checkpoints use the [host integer reference](assistant.md#integer-calibration-on-the-pilot-checkpoints-121) with 8,8,9 and 6,6,9 respectively. The native chat kernel has fixed stock dimensions, so these arms reject `--core`. There is no display timing or cartridge parity for them.

## First replay

The authored lookup displayed all five answers. **No learned arm completed a correct answer.** Across the 25 distinct learned turns, 23 reached the position limit and two ended immediately with a line break. Counting a faithfully rendered failure as a success would reverse the conclusion about the learned cartridges. This small panel tests whether the answer fits the interaction budget. It cannot predict accuracy with longer replies.

| Arm | Integer passes | Limit | Empty | ROM bytes | KV bytes at 32 positions |
| --- | ---: | ---: | ---: | ---: | ---: |
| Authored lookup | 5/5 | 0 | 0 | 32,768 | 0 |
| Published stories260K | 0/5 | 5 | 0 | 524,288 | 10,880 |
| Chat v1 | 0/5 | 5 | 0 | 524,288 | 10,880 |
| Stock-shape pilot, step 6,000 | 0/5 | 3 | 2 | 524,288 | 10,880 |
| 1.1M pilot, host integer | 0/5 | 5 | 0 | n/a | 13,056 |
| 3.5M pilot, host integer | 0/5 | 5 | 0 | n/a | 10,880 |

The cartridges use stock 128 KiB WRAM and no SRAM. The KV column counts packed keys, values and scales alone, excluding other work buffers. The stock-shape pilot used 6,120 bytes on the 18-position dialogue turn and 5,440 on the 16-position arithmetic turn. The larger students had zero observed clamps. Their cache counts describe the host format.

For the flag prompt the lookup showed `Bot: Red`. The stock model began a greeting, Chat v1 displayed `Bot: Your varia` and the stock-shape pilot displayed `The best answer is`. The two larger students began `ii) Derive the col` and `The passage states`. None provided a colour. A lower development loss alone would not justify replacing the lookup.

### Turn fields on both cores

Each cell gives **Snes9x / Mesen-S** video fields from Start through completion. The three learned cartridges passed T1/T2 on both cores for all five requests. Each matched the integer reference and the expected transcript pixels. The first complete useful text appeared at field 2 on both cores for each authored lookup, with the five answers listed above. None of the learned replies reached that milestone. The two shorter pilot turns are empty line breaks.

| Arm | Dialogue | State | Arithmetic | Abstention | Repetition |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lookup | 2 / 2 | 2 / 2 | 2 / 2 | 2 / 2 | 2 / 2 |
| Published stories260K | 19,435 / 19,435 | 19,184 / 19,184 | 19,563 / 19,563 | 19,305 / 19,305 | 19,605 / 19,606 |
| Stock-shape pilot | 9,494 / 9,494 | 19,566 / 19,566 | 8,226 / 8,227 | 19,669 / 19,670 | 19,881 / 19,882 |
| Chat v1 | 21,760 / 21,761 | 21,402 / 21,403 | 21,865 / 21,865 | 21,469 / 21,469 | 21,938 / 21,938 |

The lookup tests the controller and display only. It has no model parity tier. These observations come from the Linux libretro cores with SHA-256 prefixes `29d3df5ab3f5` for Snes9x and `8083168bc455` for Mesen-S. The largest difference was one field.

### Controls and reproducibility

The authored check also requires `SAY TIDE ONCE A` to miss the lookup. This extra input is outside the score. A scorer test compares a plain correct reply to a fluent false one, abstention to an unsupported guess and a repeated word to a single correct word. The correct reply wins in both presentation orders for all three pairs. The two correct greetings tie and the two incorrect numbers tie in both orders.

ROM SHA-256 values for the 32-position builds are below. The model and tokenizer digests are checked separately when building. The weights stay local. The two CI core jobs run the authored control without a checkpoint.

| ROM | SHA-256 |
| --- | --- |
| Lookup | `15de00a898488748be8d10016740ae4f3b5895335c56411bc453ed153af52a02` |
| Published stories260K | `de80489b620ba8c58ec66c02512fe737b5a43b89726ac74b6889e462dcd53f5c` |
| Chat v1 | `dfbb86e970b2714d76f7161f5ebb430aaa57819564077ff070967e94aec3c68d` |
| Stock-shape pilot | `5d919f572eb505324308a706cff5a42dabccab15d7a269077342892f16f9e53d` |
