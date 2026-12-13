# The model program: every model type, both cartridge sizes, and the order of work

> **Status.** Program plan, updated December 13, 2026. The [native lookup diagnostic](../verification.md#native-ternary-projections) has two-core T0 measurements. Custom model sizes and full-token speeds below remain planning estimates without a parity tier unless explicitly labeled. Designs remain proposals until their gates pass. Where this page disagrees with the [start-here page](README.md), the start-here page wins. See the [training playbook](training-playbook.md) for training.

## 1. What we are building

A family of models made for a stock Super Nintendo, each one sized backwards from the console, verified byte for byte on two emulators, and used in a cartridge worth owning. The flagship is a general assistant cartridge: typed conversation, a system line, tools, memory and facts from ROM, on a plain 6 MiB ExHiROM board with a 4 MiB HiROM sibling (D24, D25). Around it sit smaller models for pictures, speech, music, decisions and on-console learning, each with its own cartridge at both sizes.

Three ideas run through everything below.

1. **ROM is cheap and clocks are scarce.** The console reads about 36,000 int8 weights a second end to end with the stock model (259,328 weights in 7.21 s at position 1, T1/T2 parity, FastROM bus model). A cartridge can hold tens of millions of low-bit weights. So a good console model stores far more than it runs per token, and moves everything that can be exact (arithmetic, facts, memory, formatting) out of the weights and into native code and tables.
2. **The token step is the unit of cost.** Reading a token costs as much as writing one. Every design choice is judged by steps per useful turn before it is judged by quality per step.
3. **Determinism is a feature.** The cartridge computes in integers and the Rust reference reproduces it exactly. That makes precomputed states, cached replies and even on-console learning provable, not approximate.

## 2. The machine, in the numbers that bind

| Resource | Size | What it means for a model |
| --- | --- | --- |
| CPU | 65816 at 3.58 MHz; multiplies go through hardware registers | A step is counted in weights read. Lookup kernels need no multiplier. |
| Work RAM | 128 KiB, of which the low 8 KiB mirror holds lookup tables | The mirror holds lookup tables for about 150 to 200 inputs at four weights per byte (340 to 450 at three). Wider matrices keep their tables in a long bank at about 1.5 more clocks per weight, and exact 16-bit sums need chunking past 258 inputs at full int8 range (estimates, [capacity-math.md](capacity-math.md) sections 2 and 3). A recurrent state is about 5.7 KiB; a 256-position KV cache is about 85 KiB. |
| ROM | 4 MiB HiROM, or 6 MiB ExHiROM (D24) | The first 4 MiB can be FastROM. Everything past 4 MiB is SlowROM: put cold data there first, then the least-used experts. |
| Save RAM | 32 KiB typical; 64 and 128 KiB shipped commercially | Journals, snapshots, notes, learner state. Sizes above 32 KiB are an owner decision. |
| Sound CPU | SPC700 with 64 KiB of its own RAM | A second computer. A model that lives there costs the main CPU nothing. |
| Input | Pad, second pad; Mouse and Multitap are period and common | Text entry is the player's bottleneck: about 6 words a minute on a grid. |

Parity tiers are the ladder in [ROADMAP.md](../../ROADMAP.md): T0 kernel, T1 layer, T2 token, T3 model fidelity. A figure marked T1/T2 was matched against the Rust integer reference; a figure marked estimate has no tier.

Sources and derivations: [docs/math.md](../math.md), [language-models.md](language-models.md), [capacity-math.md](capacity-math.md), [cartridge-slate.md](cartridge-slate.md) section 2.

## 3. How many weights fit

The answer depends on how ternary weights are packed into bytes. The kernel loads a code byte straight into an index register and adds a table entry, so the byte must be a table index. [capacity-math.md](capacity-math.md) proves that a directly indexed byte can select among at most 128 sixteen-bit table entries, which caps direct indexing into the 16-bit tables at four ternary weights per byte (81 patterns; five would need 243).

| Format | Bits per weight | Inner loop, clocks per weight (cycle-table estimate with no parity tier, unless marked measured) | Stored on 4 MiB | Stored on 6 MiB | Status |
| --- | ---: | ---: | ---: | ---: | --- |
| int8 | 8 | 313 to 331 per multiply-accumulate in the stock useful loop (measured: FastROM bus model, T1/T2 parity) | 3.4M | 5.5M | Runs today |
| Three ternary weights per byte | 2.67 | 19.3 to 21.3 | 10.2M | 16.5M | Inner-loop estimate. The T0 diagnostic favors three lanes at low table reuse (#87). |
| Four ternary weights per byte | 2.0 | 14.5 to 16.0 | 13.6M | 22.0M | Inner-loop estimate. Recommended storage default, with a larger table setup cost. |
| Five per byte, decoded through two tables | 1.6 | 34.4 | 17.0M | 27.5M | No constraint on the model, but about twice the inner-loop cost |
| Five per byte, 8-bit accumulator | 1.6 | 15.5 to 17.5 | 17.0M | 27.5M | Needs activations limited to about 5.7 bits; a training experiment |
| Five per byte, at least two zeros in every five | 1.6 | 12.8 | 17.0M | 27.5M | Constrains the weights; a training experiment |

Stored counts assume 768 KiB kept for everything that is not a weight code: program, embeddings, tables, lookup memory, cards, snapshots, art and sound. A cartridge that wants real space for cards and lookup memory stores less: a balanced 6 MiB budget is about 18M stored with 2.1M active, 0.75 MiB of n-gram memory and 0.5 MiB of facts ([capacity-math.md](capacity-math.md) section 5.3).

What this means, plainly:

- **Four weights per byte is the storage default.** The ceilings are about 22M stored on 6 MiB and 13.6M on 4 MiB. Three per byte gives 16.5M and 10.2M. The actual fit must count each matrix's chosen packing and padding. At width 192 the four-lane tables use 7,776 bytes, leaving 416 mirror bytes for everything else. A 55-code mixed row fits the diagnostic's 6 KiB table budget. The [T0 comparison](../verification.md#native-ternary-projections) supports sharing one build across routed up projections that read identical inputs. Profile separate builds for down projections. The live display, audio and interrupt cases in #87 remain open.
- **27M on 6 MiB and 17M on 4 MiB are real only if a five-per-byte format survives a training experiment** on the expert matrices, where bytes bind and clocks do not. #133 tracks both experiments and the kernel measurement.
- **The 6 MiB board buys about 60 percent more stored weights** than 4 MiB at the same speed (half again the ROM, with the fixed reserve paid once). Reading weights from the SlowROM area past 4 MiB costs 2 clocks per code byte, at most about 0.02 s per token: negligible, provided the program stays in the fast banks.
- **Speed follows active weights.** At an all-in cost of 40 to 80 clocks per active weight, 2.1M active weights is about 3.9 to 7.8 s per token, and 1.25 times that with the display, sound and interrupts live. This repository's cycle-table estimates have landed 2.3 to 2.5 times optimistic once built, and above about 80 clocks per weight the live figure leaves the 4 to 10 s range, which is also where #87 says the ternary track stops. The kernel receipt (#87) decides, and until it does no shape is locked.

What stored weights are worth: the best published ceiling for facts is about 2 bits per parameter, reached only with about 1,000 exposures per fact, and about 0.7 bits at 4-bit precision; a ternary weight cannot hold more than 1.58 bits. A mixture of experts keeps most of that capacity per stored weight while running a tenth of them, which is the whole case for routing. For facts that can be looked up by key, a ROM byte of card text is denser and exact, so facts that must be right belong in cards ([post-training.md](post-training.md) section 4.1, [capacity-math.md](capacity-math.md) section 5.4). Weights are for language, routing and judgment.

## 4. The model types

Speeds are planning estimates with no parity tier unless a tier is named.

| Type | Job | Shape | Planning speed | What matters most | Issues |
| --- | --- | --- | --- | --- | --- |
| Stock reference | Story text; the baseline for everything | `stories260K` int8 transformer, unchanged | 7.21 s per token at position 1, 27.73 s at 255 (T1/T2 parity, measured) | Stays buildable and verified | #1, #24 |
| Stock-shape student | A trained-for-the-job model on today's kernels | Same shape as stock, our data | Same as stock | Runs now; first parity receipts for our own training | #39 |
| Fast dialogue model | Lines for characters, hints, lyrics, drafts | Ternary recurrent core, about 0.3M to 0.5M active, ROM lookup memory | About 1 token per second | Persona states, slots filled from game facts, never a wrong name | #76 |
| General assistant | Typed questions, tools, notes, facts | Recurrent trunk plus routed experts in the upper layers; about 2M active, 18M to 22M stored on 6 MiB (up to 27M if a five-per-byte format passes) | 4 to 10 s per token | Steps per turn, honest refusal, exact numbers, resume after power-off | #90, #149 |
| Dense overnight model | Long letters and drafts | Many or all stored weights active on every token; first as a wide-routing mode of the assistant's own weights | About 11 to 21 s per token with 32 small experts active (the finer grain in section 6); roughly half a minute to a minute and a half with every weight active | Quality per token, journal every token, plan before writing | #150 |
| Picture stack | Caption to scene plan, critic, shape programs, sketch recognizer | One-pass slot heads; small classifiers | About 1 s per plan | Not autoregressive; judged by strangers naming the picture | #73, #75, #74 |
| Speech front end | Words to phones, stress, timing; formant voice | Lexicon, letter-to-sound tree, duration tree | Inside a field | Intelligibility on a held-out word list | #77, #8 |
| Music models | Song recipes; a generative band inside the SPC700 | Markov or small integer models in audio RAM | On the beat, by construction | Never late; blind listening against authored loops | #83, #152 |
| Decision models | Opponents, helpers, player models | ROM tables, trees, logic-gate networks; 8 to 64 byte player models | Inside a quarter field | Must beat an authored rule in a blind test; visible tells | #78, #151 |
| On-console learners | A creature, a keyboard or a rival that learns in SRAM | Tsetlin clauses, saturating counters, bias tables | Milliseconds per update | Training parity: the Rust reference replays a lesson log to the same bytes | #151 |
| Memo tables and anchors | Instant replies and zero-step personas | Token IDs and recurrent states computed by the integer reference | Instant | Every entry is exactly what the cartridge would compute, and CI proves it | #25, #145, #147 |
| Fact store and guard | Cards, retrieval index, fact filter | Hashed impact-ordered index, binary fuse filter | Tens of milliseconds | Card text only from sources cleared for ROM (Wikidata, CC0; Open English WordNet, CC BY 4.0, is proposed); a stamp only on card-backed statements | #146 |
| Input predictor | Faster typing on a pad | Hashed word n-gram table plus an owner lexicon in SRAM | Inside a frame or two | Presses per word, measured by simulation before any console work | #148 |

The Japanese text model (#80), the pitch model (#79) and the lyrics model (#83) are the fast dialogue backbone with their own data and line families, not separate architectures.

## 5. What each kind of cartridge needs

| Kind of cartridge | Latency class it lives in | Models it leans on | Where its ROM goes |
| --- | --- | --- | --- |
| Assistant and desk utilities | Instant tools and cards first; model composes in a tray | Assistant, fact store, memo, input predictor, intent router | Experts and cards |
| Slow mail and overnight work | A night | Dense model, ledger of player facts, picture stack for enclosures | All of it to one model |
| Characters in a world (village, phone line) | Deliberate speech | Fast model, persona anchors, receipts ledger, speech | Model about 1.5 to 2 MiB, the rest is game |
| Real-time action | A frame | Decision tables, gate networks, player model | Animation and content; models are bytes |
| Raising and teaching | Days of short sessions | On-console learner with readable rules | Animation and content |
| Party and quiz | Instant, with intermissions | Memo host lines, fact store, guard as referee | Cards and questions |
| Creative tools (pictures, writing, a story maker) | About a second per plan; drafts in a tray | Picture stack, fast model, input predictor | Concept library and model |
| Music practice | On the beat | SPC700-resident band, small taste table | Style packs |
| Tutor | Instant lessons, spoken prompts | Scheduler in SRAM, speech, fact store for hints | Decks and voice |
| Stock storybook | Instant pages, live verification behind them | Stock model, memo trees | About a thousand books |

The cartridge proposals, with a 4 MiB and a 6 MiB build for each, are in [cartridge-slate.md](cartridge-slate.md) and tracked in #156:

| Model type | First cartridge | 4 MiB build | 6 MiB adds |
| --- | --- | --- | --- |
| General assistant | Harbor Almanac, a desk almanac with a clerk | Assistant, about 1,000 cards, four personas | More experts or a much larger card library, decided by sealed evaluation |
| Dense overnight model | Morning Ferry, a pen pal by post | Dense model, three correspondents | The larger dense model: the cartridge where stored weights matter most |
| Fast dialogue model | Super Low Water Village (#10); Night Line, a telephone | Model plus about 2 MiB of game | A second village; thirty phone personas |
| Decision models | Riposte, fencing rivals that read your habits | Twelve rivals; models total a few KiB | Sabre, a tournament, spoken remarks |
| On-console learning | Jackdaw, a bird you teach by praise | Learner in 3 KiB of SRAM; ROM is animation | Word mimicry, a second species |
| SPC700 music | Woodshed, a practice trio in the sound chip | Six styles, forty forms | Fourteen styles, spoken count-in |
| Memo and fact store | Lantern Quiz, a host that never stalls | Fast model, cards, 2,000 host lines | 60,000 questions in the slow banks |
| Picture stack | Parlor Sketch, a drawing-room guessing game | Planner, library, recognizer | Shape-program writer, larger library |
| Speech | Night Line; Night School, a tutor that speaks | Voice, lexicon, three decks | Almanac deck, second voice |
| Stock model | The Sealed Storybook | Stock model and about a thousand memoized books | Typed "open doors" from ROM snapshots |

Also proposed: Fair Copy (writing helper), Bindery (sound-novel maker), Singing Telegram (two CPUs, one small song) and Copy Desk (the player checks model copy against the cards). Build order: Harbor Almanac, then Lantern Quiz, then Morning Ferry; Riposte and Jackdaw in parallel because they share nothing with the language track.

## 6. The flagship assistant

Working name for the tier in the design study: **27M-A2M** (stored, active), after the naming of sparse open models. The name states the five-per-byte ceiling; with the default format the same design stores about 21M and runs about 2M. Full design: [agentic-system.md](agentic-system.md). In one page:

**Model.** Width 160, eight recurrent layers (a token-shift gated linear recurrence, no KV cache), a 512-piece vocabulary with an untied head, and one small gated-delta recall head. The lower three layers are dense. Each of the upper five has a small shared feed-forward path plus exactly one routed expert, chosen from a bank of 8 families. About 2.09M weights are active per token. Members per family, and so stored weights, follow the storage format: 4 members on 6 MiB and 2 on 4 MiB with the default four-per-byte code (about 21M and 11M stored); 5 and 3 (about 26M and 16M) if a five-per-byte code passes its experiment. The smaller build is a subset of the larger one, from the same training run, through nested member dropout.

**Two candidate grains for the experts.** The design above uses one large expert per layer (hidden width 256, hard top-1), which keeps routing exact and inspectable. [capacity-math.md](capacity-math.md) section 5 costs the other grain, closer to large sparse models: seven small routed experts plus one shared (hidden width 64) out of about 116 per layer at width 192 and six layers, with a learned router that costs about 5 percent of a layer. Both run about 2.1M active weights. The routing bake-off (#131) compares them at matched active compute and matched ROM.

**Routing that costs almost nothing.** No learned router chooses the family. For four of the eight families the turn machine's state sets it: reading, calling a tool, answering from a result or card, or speaking as a persona pack. For a free reply the model emits one mode token at the first reply position (chat, explain, steps or story) from a legal set the grammar supplies, and that token names the family: it is journaled, replays exactly and can be shown on screen. Only the member within a family is learned, by a tiny frozen router or a token hash. Supervised families cannot collapse, and the heads-up display can show which expert is thinking.

**A fallback ladder, because the small-scale evidence on routing is mixed.** Learned members; hash members; one expert per family; no matrix experts at all, with the ROM spent on lookup memory and cards. Each rung is a complete cartridge. Experiments X1 and X2 pick the rung.

**The runtime around the model.**
- A turn machine with seven states and rules first: closed-form requests (sums, conversions, dates, lookups) never reach the model. The repository's own receipt is the reason: the stock model completed 13 of 80 single-action requests against 80 of 80 for the authored controller (#27).
- A compact wire format: speaker tokens, one token per tool, typed slot tokens for numbers and names. Today's four-line multiply exchange is 72 pieces on the stock vocabulary (4.8 to 12 minutes at 4 to 10 s a step); the compact format carries it in about 21 steps, and numbers are copied exactly because the model never spells them.
- Tools with effect classes (pure, read, write, hardware), validated arguments, at most 24 tool tokens.
- Memory outside the weights: a slot table and a runtime-written state card hold exact items; the recurrent state holds gist. ROM anchor states start a persona with zero prefill. A snapshot ring gives undo. An SRAM journal lets the cartridge resume a sentence after power-off.
- Honesty by construction: numerals only through bound slots; in grounded mode a closed glue vocabulary plus slots; card ids attached by the runtime; abstention from the retrieval score and the action margin, not from introspection.
- Latency as design: tool results and cards within one field; the model reads while the player types; pure tools run speculatively; common first turns come from a reply cache built by the integer reference and re-derivable on demand.

**What "exceptional" means**, measured on a sealed agent benchmark of about 920 scenarios run on the integer model with rules-only and model-off controls ([agentic-system.md](agentic-system.md) 7.2 and 7.3): zero invalid calls executed and zero unsupported numerals shown as hard gates; action accuracy 97 percent; the model adds at least 15 points over rules on requests the rules do not cover; abstention 95 percent when the fact is not in the store; exact resume after a power cut; and open chat within half a rubric point of a 135M-class model. The ship floor is lower and is listed beside each target.

## 7. Approaches the constraints make possible

Few of these are standard practice on large machines; each exists because of a limit of this one.

1. **Store ten times what you run.** Sparse routed experts and lookup memory turn megabytes of ROM into quality without adding clocks.
2. **Let the program route the model.** The runtime state, or one mode token the model emits, picks the expert family exactly and at no cost per step.
3. **A conversation that survives the power switch.** A 5.7 KiB state journaled to SRAM resumes mid-sentence.
4. **System prompts with zero tokens.** Personas are recurrent states precomputed into ROM.
5. **Provable caching.** A cached reply is exactly the model's own output, proven on the host and re-derivable on the cartridge. The Sealed Storybook turns that proof into play.
6. **Thinking while the player types.** Pad typing is slow, so the model reads the prompt while it is being typed, and the model's own scores rank the next-word chips.
7. **Numbers the model cannot get wrong.** Slot tokens carry every numeral; the model arranges, native code computes.
8. **A second computer for sound.** The SPC700 runs a generative band or prosody on its own timers while the main CPU thinks.
9. **Models with no multiplications.** Logic-gate networks evaluate sixteen gates per word operation when the wiring is lane to lane or one circuit is bit-sliced over sixteen instances (not with random wiring); Tsetlin learners update by increment.
10. **Learning on the console with a receipt.** A lesson log replayed by the Rust reference gives the same SRAM bytes: training parity, not only inference parity. For the assistant, the useful learning is literal: a notebook of facts and a recency cache change behaviour after one exposure, while a learned bias needs about an hour of pad typing and an adapter needs days ([capacity-math.md](capacity-math.md) section 9, estimates).
11. **Waiting as fiction.** A tray and a bell at 4 to 10 s a token; the post at a minute a token; deliberate speech at one a second.
12. **Training that is the cartridge.** A design, not yet a result: a bit-exact quantization contract would make the trainer's forward pass equal the integer cartridge pass, with a CI check that allows zero mismatches (#122).
13. **One run, two cartridges.** Nested member dropout yields the 6 MiB build and its 4 MiB sibling together.
14. **One model, two speeds.** If training samples the number of active experts, the same ROM can answer in seconds per token with a few experts and write overnight with many or all of them. Dense evaluation of a model trained only on sparse routing is out of distribution, so this has to be trained for ([capacity-math.md](capacity-math.md) section 8.3).
15. **Retrieve and show, do not retrieve and read.** Reading a two-sentence card through the model costs minutes of steps; showing it costs milliseconds. The model writes a short frame and the card supplies the facts verbatim.

## 8. Tooling: what is strong, what is missing

Detail and sources: [rust-tooling.md](rust-tooling.md). Commands: [training-playbook.md](training-playbook.md).

**Strong today.** One Rust workspace from corpus to cartridge. An integer reference that the cartridge matches token for token on two emulators. A vendor-neutral GPU trainer (Burn and CubeCL) with deterministic resume and checkpoint digests. Teacher, judge and corpus verbs with fingerprints. A tokenizer trainer and scorer. Measured host training rates of about 143K tokens per second for a 1.1M model and 129K for 3.5M at batch 256 by 256 (host GPU rates, not console speeds): about 12B tokens per GPU-day.

**Missing, in order of value.**

| Gap | Why it matters | Issue |
| --- | --- | --- |
| Integer development scoring covers checked tok512 students. Integer held-out generation and generic native parity remain open | Promotion needs integer task outcomes and a cartridge receipt | #121 |
| No quantization-aware training | The largest quality gap between what we train and what the cartridge runs | #122, #123 |
| The serial Rust queue needs resource preflight and verified recovery | Keep one heavy job active on the training machine | #124 |
| The training loop is overhead-bound | A plausible 2 to 5 times more tokens per GPU-day | #125 |
| The corpus loads into RAM | Caps corpus size and slows starts | #126 |
| No run manifest, model card or runs table | Evidence is assembled by hand; publication needs it | #127 |
| One schedule, no cooldown branches, no learning-curve fits | Each size costs a full run; we cannot extrapolate | #128 |
| One model per process | Small models leave the GPU mostly idle | #129 |
| No recurrent, ternary or routed model family in the trainer | The console architectures cannot be trained yet | #130, #131 |
| No host reference of the agent runtime, no agent benchmark | Nothing about the assistant can be claimed without it | #139 |

## 9. Order of work

**Gates that decide everything after them.**

| Gate | Decides | Owner of the work |
| --- | --- | --- |
| Kernel receipts (#87), including the storage format (#133) | Whether ternary models go ahead and at what speed. With the training experiments in #133, whether 6 MiB holds about 16.5M, 22M or 27M. #87 measures, the experiments test the five-per-byte formats, and the owner confirms the format (section 12) | Cartridge side and trainer |
| Single rounding (#94) | When a quantization-aware export may be trusted | Cartridge side |
| Sealed sets (#88) and the agent benchmark (#139) | What any claim is measured on | Both |
| Model package (#104) and boards (#105, D24) | How a model reaches a cartridge | Cartridge side |

**Tracks.** A, B and C do not depend on the gates and can start on today's trainer and kernels. D needs trainer work but no console work. E waits for the gates. The tracks are dependency order, not a calendar: [ROADMAP.md](../../ROADMAP.md) files track C's cartridge side under Waves 17 and 18.

| Track | Work | Issues |
| --- | --- | --- |
| A. Trainer foundation | Integer reference for any shape and integer scoring; the bit-exact contract; job queue; loop overhead; memory-mapped corpus; manifests; schedules and curve fits; packed training | #121, #122, #124, #125, #126, #127, #128, #129 |
| B. Data and teachers | Clean assistant corpus; quality weighting and teacher rewrites; a same-vocabulary big-brother teacher with logit distillation; tokenizer version 2; judge validation; verified tool traces | #134, #135, #136, #137, #138 |
| C. Assistant on today's kernels | Host reference of the turn machine and the sealed agent benchmark; wire format and codec; tool catalog; chat fine-tuning recipe; rule router; the first playable Harbor Almanac on the 512 KiB board with a stock-shape student | #139, #140, #141, #142, #144, #157 |
| D. Architecture decisions | Recurrent ternary family in the trainer; ROM capacity study; routing bake-off; then freeze the shape | #130, #123, #132, #131 |
| E. Flagship build | The frozen shape trained to data exhaustion, post-training, memory and grounding runtime, both boards, parity | #149, #143, #145, #146, #147, #148 |
| F. Other families | Pictures, speech, music, decisions, learners, the dense model: mostly independent of A to E | #73 to #80, #83, #151, #152, #150 |
| G. Release readiness | Model cards, rights manifest, license chain, publication dry run | #49, #153 |

Architecture stays unlocked until #87 reports, and no quantization-aware export is trusted until #94 lands.

## 10. Compute: one RTX 4090, used well

- **One heavy job at a time.** Training, evaluation, a teacher server, a dataset download and an emulator bench never overlap on this machine. The queue verb (#124) will enforce it.
- **What a GPU-day buys today.** About 12B training tokens for a 1M to 4M model. The first pretraining mix has about 3.5B training tokens, so a console-sized student reaches data exhaustion (3 to 4 passes) in about a day. Data, not compute, is the next limit once the loop is fixed.
- **Spend order.** Fix the loop (free tokens); weight and rewrite data (quality per token); train a same-vocabulary teacher of 30M to 100M once and distill from its logits (the best single use of GPU-days, [pretraining-and-distillation.md](pretraining-and-distillation.md)); branch cooldowns from one trunk instead of rerunning; pack small models into one process for sweeps.
- **Renting.** Not approved. Decision D23 allows no hosted or paid teacher calls for now and caps any later approved hosted teacher use at 50 US dollars in total. Any rented compute is a new spend that needs the owner's explicit approval, and it should be asked for only after the recipe is validated locally, for a single run that will not need repeating. #154 holds the kit and the conditions.

## 11. Publication readiness

The owner would like these models to be shareable on Hugging Face at some point. Nothing is published without the owner's explicit go. To keep that door open from the first run:

- Every run writes a manifest: sources with revisions and digests, teacher and its revision and quantization, tokenizer digest, trainer revision, seed, backend, checkpoints by SHA-256.
- Every source is in the rights manifest (#49) before a model that used it is called a candidate. Teachers are Apache-2.0 open weights only. No NC, ND or GPL data.
- Share-alike text (Wikipedia) never ships inside a ROM. ROM fact cards come from Wikidata (CC0) restricted to stable relations, with a snapshot date.
- **Open: share-alike training text.** The first pretraining mix (`pre-mix1`) includes Wikipedia-derived text under CC BY-SA 4.0 and GFDL, and chat data under openmdw-1.1. The repository rule bars share-alike material from the ROM and no decision yet says whether weights trained on it may ship or be published. Until the owner decides, every model trained on that mix is a host experiment and says so on its card (section 12).
- A model repository would hold the model card, the integer checkpoint, the tokenizer, digests, the rights manifest entry and the eval receipts with their parity tiers. ROM images are never published.
- This is engineering diligence, not legal advice; the owner reviews the manifest before any release. Tracked in #153.

## 12. Owner decisions

**Made.**
- D24: ExHiROM up to 6 MiB counts as a period board; 4 MiB HiROM stays the fallback build.
- D25: a general assistant cartridge is the flagship text product, at both board sizes; any claim about its competence is gated by a sealed evaluation. Slow, ambient and overnight use are supported ways to play, so power-off must never lose more than minutes of work. The assistant's training text is not filtered by topic.

**Open**, each with a recommended default, tracked in #171:

| Decision | Recommended default |
| --- | --- |
| Storage format for ternary weights | Four per byte by default, three per byte if its kernel measures poorly. Adopt a five-per-byte format for the experts only if its training experiment passes and its measured cost is under about 10 percent of a step |
| Mouse and Multitap as optional inputs | Yes, never required |
| A clock chip | No; count sessions and optionally ask the date at boot |
| Save RAM above 32 KiB | 64 KiB for the maker, pen pal and tutor, citing period boards |
| A visible "forget me" control wherever a cartridge learns about its owner | Yes |
| Word lists for family cartridges | Closed vocabularies and curated memo sets on those cartridges. That the assistant corpus is not filtered by topic is already decided (D25) |
| Share-alike training text (Wikipedia and its rewrites) | Decide before any release candidate. Either accept it as training text with attribution in the rights manifest, or pretrain release candidates on a mix without it. Until then such models are host experiments |
| Fact sources | Wikidata (CC0) and Open English WordNet (CC BY 4.0), stable relations only |
| Closed tool catalog, extended only at build time | Yes; out-of-catalog requests are refused honestly |
| One shared setting for the cartridges | Yes: the same original coast, so characters and letters can cross |
| Rented compute | Not now; revisit after a locally validated recipe |
| Publishing models | Not now; keep every run publication-ready |

## 13. The research behind this page

| Page | Covers |
| --- | --- |
| [capacity-math.md](capacity-math.md) | Packing formats and the direct-index limit, the lookup kernel's cost model, overflow and rounding bounds, recurrent numerics, routing load, six ROM budgets, n-gram memory and fact storage, time per token, what on-console learning is worth per SRAM byte, integer sampling and the replay record, the ten numbers #87 must measure, and the formats and bounds to add to `docs/math.md` |
| [agentic-system.md](agentic-system.md) | The flagship design: routing, runtime, memory, grounding, latency, benchmark, experiments X1 to X8 |
| [cartridge-slate.md](cartridge-slate.md) | Period precedents, peripherals, pad text entry, slow generation as design, fifteen cartridges at two sizes |
| [pretraining-and-distillation.md](pretraining-and-distillation.md) | Data, schedules, the big-brother teacher, tokenizer choices, compute plan |
| [post-training.md](post-training.md) | Chat fine-tuning, preference and reward stages, tool use at small scale, knowledge capacity, retrieval, judges |
| [quantization-and-cores.md](quantization-and-cores.md) | The bit-exact contract, ternary and 2-bit training, recurrent cores, lookup memory, multiplication-free models |
| [rust-tooling.md](rust-tooling.md) | The state of Rust training tools and the trainer's gaps |
| [training-playbook.md](training-playbook.md) | The operating guide: tools, stages, defaults, commands, checks, experiment queue |
