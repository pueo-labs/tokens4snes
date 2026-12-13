# Tokens4SNES cartridge slate: one game or utility for every model type

> **Status.** Design study, December 12, 2026. Nothing here has been built, run on a 65816 or playtested, and nothing changes the ROM or the parity ladder. Every cartridge below is a proposal; names, fiction and scope are the owner's to change. Each cartridge that goes ahead gets its own issue with its own evidence gates. Where this page disagrees with the [start-here page](README.md), the start-here page wins. The plan that uses this study is [model-program.md](model-program.md). **Capacity figures here predate [capacity-math.md](capacity-math.md).** That page proves a directly indexed code byte holds at most four ternary weights, so wherever this page says 27M stored on 6 MiB or 17M on 4 MiB, read: about 22M and 13.6M with the default four-per-byte format, and 27M and 17M only if a five-per-byte format passes its training experiment.

**Speed and size figures.** Every figure for a custom model in this report is an estimate with no parity tier. Stock `stories260K` figures (7.21 s per token at position 1, 27.73 s at position 255) are the repository's measured T1/T2 parity figures on the FastROM host bus model. Nothing here is a real-hardware number. Model-type costs are the planning figures of [model-program.md](model-program.md).

**Evidence labels.** [source] means a web page fetched or searched today, with its URL. [repo] means a repository document or issue. [derived] means arithmetic on those. [estimate] is a planning figure. [unverified] means from memory or a single weak source.

## 0. What already exists, and what this report adds

Read before designing: README, `docs/games.md`, `docs/feature-parity.md`, PRINCIPLES, AGENTS, `docs/models/README.md`, `docs/models/model-design-spec.md` sections 0, 1 and 6 to 8, `docs/models/assistant.md`, `docs/model-game-design.md`, `docs/native-agent-research.md`, `docs/models/decision-models.md` sections 0, 1 and 6, the summaries of `speech.md`, `language-models.md` section 3.2 and `pulse-deck-fun.md`, the `examples/` tree, and issues #6 to #14, #20, #40 to #43, #52, #55, #68, #69, #82, #83, #90, #97, #102, #104 and #105, and decision D24.

Carts that exist or are already planned, and how this report treats them:

| Existing or planned | State [repo] | This report |
| --- | --- | --- |
| Story terminal, Action Desk, Agent Studio (#1, #14) | playable or partial | The assistant cartridge (5.1) is the product; Agent Studio stays the bench. |
| Super Midnight Signal, Midnight Desk (#2, #6) | playable; Desk planned | Untouched. Night Line (5.11) shares the voice stack but is a different fiction. |
| Notice Board, Low Water Village (#3, #10) | playable; Village planned | The living village (5.7) is Super Low Water with the fast model, not a new cart. |
| Ferry Post | playable | The pen pal (5.2) lives in the same harbor and reuses its mail fiction. |
| Picture Letters, Scene Composer, Prompt Painter (#7, #73 to #75) | playable or partial | Parlor Sketch (5.13) and Bindery (5.10) consume the same planner, critic and composer. |
| Vanishing Act (#55), Station Shift | playable | Riposte (5.4) is the real-time sibling; #55's Regatta and Lantern Sweep stay as alternates on the same engine. |
| Pulse Deck, Afterimage Sessions, A Good Measure (#13, #52, #40 to #43, #83) | playable | Woodshed (5.5) is a practice utility on a shared SPC700 engine; Singing Telegram (5.14) is the small first product of the #83 song writer. |
| Voice Workshop, Signal Voice, Nowhere AM (#8, #11) | partial or planned | Night Line (5.11) is the first cart where speech is the main channel. |
| Idea Machine, game maker (#69, #79, #20) | planned; host maker partial | Bindery (5.10) is the on-console maker; an Idea Machine pitch can seed it. |
| Wait companion (#97), save slots (#82) | open | Used by almost every pitch below. |

Model types that no earlier repository document covers: the dense overnight model, the memoized model, the fact guard, logic-gate networks, on-console learning, and a generative model resident on the SPC700. The carts below give each one a first home.

### 0.1 ROM and time arithmetic used throughout

- **Two boards.** 4 MiB HiROM (#105) and 6 MiB ExHiROM (D24). Per D24 the space past 4 MiB is SlowROM only. [repo]
- **What that means for the 6 MiB build.** A data byte fetched from a slow bank costs 8 master clocks instead of 6. For the group-of-3 ternary kernel (one code byte per three weights, 19.3 to 48 clocks per weight planned) that is about 0.7 extra clock per weight, 1.5 to 3.5 percent, if the code itself runs from a fast bank. [derived from `language-models.md` 3.2, unmeasured] So the upper 2 MiB can hold either cold data (fact cards, memo tables, prefix states, lexicons, art, samples, all read by lookup or DMA) or rarely routed experts. #105 already asks for this measurement.
- **A check the owner should see.** The kernel in `language-models.md` 3.2 stores one byte per three ternary weights, 2.67 bits per weight. At that density 17M weights need 5.4 MiB and 27M need 8.6 MiB. The planning figures of 17M and 27M stored weights fit 4 and 6 MiB only with a denser code: five trits per byte (1.6 bits, 3.2 and 5.2 MiB) or group-of-4 (2 bits, 4.05 and 6.4 MiB), and group-of-4 tables do not fit the 8 KiB low mirror above width 128. [derived] The kernel receipt (#87) should measure the format that will actually ship. Since this study: [capacity-math.md](capacity-math.md) section 1 shows that four per byte is the densest code a byte can index directly, holding about 13.6M and 22M after a 768 KiB reserve, so 17M and 27M need a five-per-byte format that must first pass a training experiment. The builds below were written assuming the denser code: a big model fills most of its board and leaves roughly 0.5 to 0.8 MiB for program, text, art and sound.
- **Rule of thumb for builds.** 4 MiB holds one big model (assistant or dense) plus a thin shell, or one fast model (1 to 2 MiB with its ROM memory) plus about 2 MiB of content. 6 MiB holds a 27M-weight big model, or a big and a fast model together, or one model plus 2 MiB of cold content. Carts whose models are bytes (decisions, learners) spend the ROM on animation, sound and content.
- **Mode 7 during inference.** The stock chain owns the PPU multiplier, so Mode 7 is barred during stock inference (D3). The ternary lookup kernel uses no multiplier and is described as Mode 7 safe in `language-models.md` 3.2. [repo, unmeasured] Custom-model carts may therefore use Mode 7 while thinking, once #87 confirms it.
- **Text rates.** About 2.1 bytes per token [repo]. One token per second is about 2 characters per second, 25 words per minute. Four to ten seconds per token is 2.5 to 6 words per minute. One to two minutes per token is 240 to 480 tokens in an eight-hour night, a letter of about 85 to 180 words. [derived]

## 1. Period precedents and what each teaches

### 1.1 On the Super Famicom and SNES

| Precedent | Checked facts | Lesson for this project |
| --- | --- | --- |
| Mario Paint and the SNES Mouse | Mouse bundled with Mario Paint: Japan July 14, 1992, North America August 1992; the bundle passed 1 million by March 1993; Wikipedia lists 131 mouse-compatible titles, 40 of them outside Japan. [source: https://en.wikipedia.org/wiki/Super_NES_Mouse] | A creative utility can be a system seller if every tool has a toy inside it. The mouse is the one extra input device that is both period and common. Support it everywhere as an option, never as a requirement. |
| SimCity (SNES, 1991) and Dr. Wright | Nintendo's own redesign added the advisor Dr. Wright, named after Will Wright; Japan April 26, 1991. [source: https://gamehistory.org/simcity/ , https://simcity.fandom.com/wiki/SimCity_(SNES)] | An advisor is loved when its advice is tied to the player's actual state and it has a face. The assistant should speak about what is on the desk, not about the world. |
| Wonder Project J (Enix, Almanic, December 1994) | Raise the robot boy Pino through a fairy cursor; teach by praise and scolding; Pino experiments on his own; late game requires scolding away behaviors that were once rewarded. Day of release is given as December 4 or 9 by different sources. [source: https://en.wikipedia.org/wiki/Wonder_Project_J , https://tvtropes.org/pmwiki/pmwiki.php/VideoGame/WonderProjectJ] | The pupil must act on its own and the player only responds. Un-teaching is real gameplay. A real learner gives this for free. |
| RPG Tsukuru: Super Dante (ASCII, March 31, 1995) | 8 Mbit ROM, battery, 256 Kbit (32 KiB) SRAM. [source: https://superfamicom.org/info/rpg-tsukuru-super-dante , https://www.giantbomb.com/rpg-tsukuru-super-dante/3030-42377/] | A maker on a pad is viable when the output is small and structured. |
| Sound Novel Tsukuru (ASCII, Success, May 31, 1996) | 24 Mbit ROM, 512 Kbit (64 KiB) battery SRAM, accepts Satellaview memory paks, extra stories were broadcast. [source: https://superfamicom.org/info/sound-novel-tsukuru , https://giantbomb.com/wiki/Games/Sound_Novel_Tsukuru] | The closest period ancestor of an on-console story maker, and commercial precedent for 64 KiB SRAM on a creation cart. |
| Dezaemon (Athena, September 20, 1994) | Shooter construction kit; the boot check demands exactly 128 KiB of SRAM; header lists 1024 Kbit. [source: https://tcrf.net/Kaite_Tsukutte_Asoberu_Dezaemon , https://superfamicom.org/info/dezaemon-kaite-tsukutte-asoberu] | Commercial precedent for 128 KiB SRAM. Creation carts were where the period spent save memory. |
| Otogirisou (Chunsoft, March 7, 1992) and Kamaitachi no Yoru (November 1994) | Otogirisou opened the Sound Novel line. Kamaitachi's Super Famicom sales are given as 700,000 to 820,000 depending on source. [source: https://en.wikipedia.org/wiki/Otogirisou , https://en.wikipedia.org/wiki/Kamaitachi_no_Yoru] | Text over a still picture with sound was a mass-market form on this console. Silhouette art is period-correct and forgiving, which suits a picture planner. |
| Derby Stallion (Super Famicom entries 1994 to 1996) and Princess Maker: Legend of Another World (Gainax, Takara, December 15, 1995) | Derby Stallion II February 18, 1994; III January 20, 1995; 96 on March 15, 1996; fan-wiki sales of 1.1 to 1.2 million each are unverified. [source: https://en.wikipedia.org/wiki/Derby_Stallion , https://en.wikipedia.org/wiki/Princess_Maker] | Long-horizon raising worked on this console: short sessions, a schedule, and a result weeks away. That is the frame for overnight and multi-day models. |
| Satellaview and SoundLink | Hardware April 23, 1995; service ended June 30, 2000; BS Zelda (August 1995) ran in one-hour slots with streamed voice over the game. [source: https://en.wikipedia.org/wiki/Satellaview , https://en.wikipedia.org/wiki/Satellaview_games_from_The_Legend_of_Zelda_series] | Appointment play: players accepted that the game happened at a set hour and a voice could run beside the game. Two processors, one experience. |
| EarthBound (Mother 2, August 27, 1994; North America June 5, 1995) | The Japanese script is almost entirely kana because, in Itoi's reported view, kana is closest to how people speak; lines were recited aloud before being keyed in. [source: https://en.wikipedia.org/wiki/EarthBound , https://legendsoflocalization.com/comparisons/earthbound/saturn-valley/] | Text voice comes from short spoken-register lines, not vocabulary. A small model with a 384-piece vocabulary can have a voice if the line families are written to be said aloud. It also fits the project's kana-only rule for Japanese output. |

### 1.2 Talking to software, off the SNES

| Precedent | Checked facts | Lesson |
| --- | --- | --- |
| ELIZA (Weizenbaum; paper in CACM 9(1), January 1966) | The DOCTOR script let a simple program turn statements into questions; Weizenbaum already noted users were hard to convince it was not human. [source: https://cacm.acm.org/article/lives-of-eliza/] | Choose a frame in which the program's limits read as character. A clerk who only answers from cards is such a frame. |
| Racter (Inrac, Mindscape, 1984) | Sold as "artificial insanity"; the book The Policeman's Beard Is Half Constructed (1983 or 1984 by source) was heavily curated from output. [source: https://en.wikipedia.org/wiki/Racter] | Curation is honest when declared. A memoized model is exactly curated output, and it should be labeled as such. |
| Dr. Sbaitso (Creative Labs, 1991) | Pack-in for Sound Blaster cards; spoke its replies; a SAY command spoke arbitrary text. [source: https://en.wikipedia.org/wiki/Dr._Sbaitso] | A talking program sells the hardware under it. Speech turns a weak conversationalist into a memorable one. |
| Little Computer People (Activision, 1985) | Crane and Gold; you watch a person live in the computer and type requests he may or may not honor. [source: https://en.wikipedia.org/wiki/Little_Computer_People] | Ambient watching is play. Typed requests work when the resident has his own will. |
| Tamagotchi (Bandai, November 23, 1996) | [source: https://en.wikipedia.org/wiki/Tamagotchi] | Real time creates attachment, and also guilt. The carts below take the attachment and forbid the punishment. |
| Creatures (1996) | Norn brains of about 952 neurons learn from Reward and Punish chemicals; words are taught by repetition while the Norn looks at the object. [source: https://en.wikipedia.org/wiki/Creatures_(1996_video_game) , https://www.alanzucconi.com/2020/07/27/the-ai-of-creatures/] | Real learning in a pet was commercially viable in the period. Ours can be far smaller and fully inspectable. |
| Hey You, Pikachu! (N64, December 12, 1998 in Japan) | NEC voice unit; vocabulary of roughly 200 to 256 words by source. [source: https://en.wikipedia.org/wiki/Hey_You,_Pikachu!] | A tiny recognized vocabulary is acceptable when the creature's own will explains the misses. |
| Seaman (Dreamcast, July 29, 1999 in Japan) | Real-time upkeep on the console clock; a missed day can kill it; narrated by Leonard Nimoy in English. [source: https://en.wikipedia.org/wiki/Seaman_(video_game)] | A sardonic, limited conversationalist beats a polite omniscient one. Daily appointments work; death for absence does not belong here. |
| Animal Crossing (N64, April 14, 2001) | A battery clock in the Game Pak gave real time. On GameCube, villagers "read" letters by scoring punctuation, capitals, common trigrams, repeats and spacing, not meaning. [source: https://en.wikipedia.org/wiki/Animal_Crossing_(video_game) , https://jamchamb.net/projects/animal-crossing-letters] | Players loved the letter ritual even though nothing was understood. A reply that actually answers the letter is the thing they imagined. |
| Black and White (2001) | The creature learns from slaps and strokes with decision trees and perceptrons; mislearning was famous. [source: https://www.cs.rochester.edu/~brown/242/assts/termprojs/games.pdf] | Show what was learned. Mislearning is fun only when the player can see and fix it. |
| Facade (Mateas and Stern, July 2005) | Typed text is mapped to about 30 discourse acts. [source: https://eis.ucsc.edu/papers/MateasSternTIDSE04.pdf , https://en.wikipedia.org/wiki/Fa%C3%A7ade_(video_game)] | Free typing collapses to a few acts anyway. On a pad, offer the acts directly. |
| You Don't Know Jack (1995) and the Jack Principles | Pacing; one task at a time; few choices; respond to what the player does, fails to do and did earlier; never repeat. [source: https://gordonbrander.com/notes/jack-principles/ , https://en.wikipedia.org/wiki/Jellyvision] | The best written guide to a host that seems aware. Most of it is achievable with memoized lines keyed to game state. |
| Real Sound: Kaze no Regret (Warp, Saturn, July 1997) | Audio-only branching drama made after fan mail from blind players; chimes mark choices. [source: https://en.wikipedia.org/wiki/Real_Sound:_Kaze_no_Regret] | A cart can be played with the eyes closed. A talking cartridge should aim for that. |
| Speak and Spell (Texas Instruments, 1978) | First self-contained LPC speech chip. [source: https://en.wikipedia.org/wiki/Texas_Instruments_LPC_Speech_Chips] | Rough synthetic speech was a beloved teacher when the task was spelling the word it said. |
| Daisy Bell at Bell Labs (1961) | First computer-sung song; sources disagree on the machine (IBM 704, 7090 or 7094). [source: https://www.historyofinformation.com/detail.php?id=3986] | Singing flatters a formant voice: long vowels, known words, a tune to carry meaning. |
| Carmen Sandiego (1985) | Shipped with The World Almanac; looking facts up was the play. [source: https://en.wikipedia.org/wiki/Where_in_the_World_Is_Carmen_Sandiego%3F_(1985_video_game)] | Retrieval can be the game, with the player doing the verifying. |
| Shannon's mind-reading machine (1953) and Hagelbarger's SEER (1956) | Matching pennies against a machine with eight history states; Shannon's simpler machine beat SEER head to head. [source: https://rclab.de/_media/shannon/mindreader_overview.pdf , https://reference-global.com/2/v2/download/pdf/10.2478/ijasitels-2020-0003] | A player model of a few bytes can out-guess people. This is the ancestor of the 8 to 64 byte player model. |
| Band-in-a-Box (PG Music, 1990), Miracle Piano Teaching System (also on SNES), the Continuator (Pachet, 2002) | Chords and a style produce accompaniment; a console keyboard tutor failed on price; a variable-order Markov model continues a player's phrase in style. [source: https://en.wikipedia.org/wiki/Band-in-a-Box , https://en.wikipedia.org/wiki/Miracle_Piano_Teaching_System , https://www.francoispachet.fr/continuator/] | A practice partner is a utility people use daily. It needs no peripheral if the player brings a real instrument. |
| Leitner boxes (1972) and SuperMemo SM-2 (1987) | [source: https://en.wikipedia.org/wiki/Leitner_system , https://supermemo.guru/wiki/Algorithm_SM-2] | Spaced repetition fits in a few bits per card and is period-correct to the year. |
| Fibbage (2014) and Balderdash (1984) | Players win by spotting the truth among invented answers. [source: https://www.jackboxgames.com/games/fibbage , https://en.wikipedia.org/wiki/Balderdash] | A model that confabulates is an asset in a bluffing game, as long as a referee knows the truth. |

## 2. Period input and peripherals

| Device | Checked facts | Period and common? | Works in the project's two-emulator rule? | Recommendation |
| --- | --- | --- | --- | --- |
| Standard pad | 12 buttons, digital D-pad | Yes | Yes | The baseline for every cart. Every feature must be reachable with it. |
| Second pad | n/a | Yes | Yes | Two-player and pass-the-pad modes at no cost. |
| SNES Mouse | 1992 with Mario Paint; over 1 million bundles by March 1993; 131 compatible titles on Wikipedia's list. [source: https://en.wikipedia.org/wiki/Super_NES_Mouse] | Yes, the most common extra input | Both project cores are believed to emulate it; confirm in the harness [unverified] | Adopt as an optional input for every cart with a cursor or keyboard. No owner decision needed beyond "optional, never required". |
| Super Multitap | Hudson, 1993, with Super Bomberman; sits in port 2 for up to five pads; 54 to about 100 compatible games by source. [source: https://en.wikipedia.org/wiki/Multitap , https://en.wikipedia.org/wiki/Super_Bomberman] | Yes, fairly common | Emulated by the mainstream cores; confirm in the harness [unverified] | Adopt for the party carts (quiz, sketch). Owner decision: accept a new input device in the verification harness. |
| Super Scope | North America February 1992; twelve compatible games. [source: https://en.wikipedia.org/wiki/Super_Scope] | Period, uncommon, needs a CRT | Yes in emulators | Skip. Nothing here needs it and most displays today cannot use it. |
| XBAND keyboard | Catapult's XBAND reached the SNES in June 1995; an optional keyboard sold late in the service at 29.95 dollars. [source: https://en.wikipedia.org/wiki/XBAND , https://en.wikipedia.org/wiki/List_of_Super_Nintendo_Entertainment_System_accessories] | Period, rare | No. None of ares, bsnes, Snes9x or MesenCE emulates it. [source: https://emulation.gametechwiki.com/index.php/Super_Nintendo_Entertainment_System_emulators] | Do not target. It cannot meet the two-emulator rule. Owner decision only if a physical unit is on hand for a labeled side build. |
| NTT Data Keypad (NDK10) | Japan only; a pad with a numeric keypad for the JRA PAT betting service; 16 extra bits after the normal pad stream; no other known software. [source: https://www.raphnet.net/divers/ntt_data_sfc_controller/index_en.php] | Period, rare, Japan only | Only ares and MesenCE emulate it. [same wiki] | Not in the stock track. A numeric keypad would suit a telephone cart, so list it as a curiosity for a labeled side build. |
| Satellaview | 1995 to 2000, Japan, satellite broadcast. [source: https://en.wikipedia.org/wiki/Satellaview] | Period; unusable today | n/a | No hardware target. Borrow its design ideas: appointment play, voice beside the game, downloadable stories. |
| Super Game Boy | Japan June 14, 1994. [source: https://en.wikipedia.org/wiki/Super_Game_Boy] | Period, common | n/a | No role. It is a second console in a cartridge, outside the spirit of the stock track. |
| Real-time clock chips | The S-RTC appears only in Daikaijuu Monogatari II (1996). An Epson RTC-4513 appears only behind the SPC7110 in Tengai Makyou Zero (1995). [source: https://en.wikipedia.org/wiki/List_of_Super_NES_enhancement_chips , https://snescentral.com/chips.php?chiptype=RTC-4513] | Period but rare: one board each | S-RTC emulation exists in major cores [unverified for the project's pinned cores] | **Owner decision.** A clock is not compute, but it is hardware beyond memory and mapping. Recommended default: no clock. Count sessions, and optionally ask the date at boot the way clockless IBM PCs did [source: https://www.minuszerodegrees.net/5150_5160/rtc_type_examples/5150_5160_rtc_type_examples.htm]. An S-RTC build could be a separately labeled option for the pen pal and tutor. |
| Battery SRAM size | 8 KiB typical; 32 KiB (RPG Tsukuru), 64 KiB (Sound Novel Tsukuru) and 128 KiB (Dezaemon) all shipped. [sources in 1.1] | Yes | Yes | **Owner decision.** 32 KiB stays the default. Allow 64 KiB for the maker and pen pal, citing the Tsukuru boards. #90 already assumes up to 128 KiB. |

Summary: truly period and common are the pad, a second pad, the Mouse and the Multitap. Period but needing an owner decision are a clock chip and SRAM above 32 KiB. Period but not viable are the XBAND keyboard, the NTT keypad, the Super Scope and the Satellaview.

## 3. Text entry on a pad

### 3.1 What has been measured

| Method | Measured result | Source |
| --- | --- | --- |
| Date stamp (scroll through the alphabet) | 4.43 wpm for novices; 6.4 to 10.7 keystrokes per character | https://faculty.washington.edu/wobbrock/pubs/gi-04.pdf , https://www.yorku.ca/mack/hcimobile02.html |
| Selection keyboard (cursor on a grid) | 5.8 to 6.5 wpm for novices on a joystick; 12.9 wpm after twenty 15-minute sessions | https://www.microsoft.com/en-us/research/wp-content/uploads/2016/10/Text-Entry-Using-a-Dual-Joystick-Game-Controller.pdf , https://www.researchgate.net/publication/221474671_TwoStick_Writing_with_a_game_controller |
| Dual-stick split QWERTY | about 7.1 wpm for novices, 22 percent faster than one stick | same Wilson and Agrawala paper |
| TwoStick (two sticks, 9 by 9 zones) | 4.3 wpm rising to 14.9 wpm after five hours | same TwoStick paper |
| EdgeWrite gestures on a stick | 6.4 wpm novice, about 13 wpm practiced | Wobbrock paper above |
| Multitap on a phone keypad | 2.03 keystrokes per character | MacKenzie KSPC paper above |
| T9 (eight ambiguous letter keys plus a dictionary) | 1.007 keystrokes per character | same |
| Word prediction lists | keystroke savings of 40 to 59 percent in simulation, 52 percent observed with a good predictor | https://www.eecis.udel.edu/~mccoy/publications/2008/trnka08at.pdf |
| Next-word guessing with no letters typed | top-3 recall of 22 to 27 percent for a phone keyboard model | https://arxiv.org/abs/1811.03604 |
| Dasher (steer through a language model's probability landscape) | 34 wpm for an expert with a mouse | http://www.inference.org.uk/djw30/papers/uist2000.pdf |
| POBox (pick the next word from predictions; built for Japanese) | CHI 1998 and HUC 1999 | http://www.pitecan.com/papers/HUC99/HUC99.pdf |

Two points for a pad. The SNES has no sticks, so the two-stick designs do not transfer. And the period's own answer to slow text entry was prediction: kana to kanji conversion on word processors, POBox in 1998 and T9 (patent filed 1995) [source: https://en.wikipedia.org/wiki/T9_(predictive_text)]. A language model that predicts the next word is the period-correct fix, not an anachronism.

### 3.2 Designs worth building, with presses per sentence

Reference sentence: six words, 30 characters with spaces.

| Design | How it works | Presses for the sentence | Basis |
| --- | --- | --- | --- |
| A. Grid (what the terminal has today) | D-pad moves, A types, a face button for space | about 105 to 135 | [derived] mean cursor travel on a 6 by 5 or 10 by 3 grid, with and without wraparound, plus one select per letter |
| B. Eight ambiguous letter keys | The four D-pad directions and four face buttons are eight letter groups, T9 style; a shoulder button accepts the top word | about 36 | [derived] from the T9 figure plus one accept per word |
| C. Quill (recommended) | Four D-pad directions are four fixed letter groups. The four face buttons accept four word chips laid out in the same diamond as the buttons. Each letter-group press narrows the chips, which the language model ranks using the sentence so far. L undoes one press, R pages the chips, Select opens exact-letter entry and punctuation, Start sends. | about 18 to 27 | [estimate] each press picks one of four options, about 2 bits; a word costs about 7 to 10 bits under a small model, less in a narrow domain; so 3 to 4.5 presses per word |
| D. Stems and slots | Common requests are stems chosen from a menu ("What is _", "Convert _ to _", "Spell _"), then the slot is filled with Quill or a number pad | about 6 to 12 | [estimate] for requests that match a stem |
| E. Topic and act menus | No typing: choose a collected keyword and a discourse act (ask, thank, tease), as Facade does internally | 2 to 3 per turn | by construction |
| F. Mouse on a soft keyboard with chips | Point and click; chips cut clicks the same way | about 12 to 30 clicks | [unverified] no period measurement found |

Design notes for Quill:

- The predictor is a hashed word n-gram table in ROM, the same kind of table the custom models already use as memory, plus a small owner lexicon in SRAM. Lookups take milliseconds, so chips refresh inside a frame or two. [estimate]
- **The keyboard learns its owner.** Names and favorite words typed in exact-letter mode enter a 512-entry SRAM lexicon with counts. This is the cheapest on-console learning in the whole slate and it has a hard metric: presses per word should fall week over week.
- **Thinking while you type.** A recurrent model can consume each accepted word as it is entered. Prefill is the hidden cost of every reply (about one model step per prompt token [repo]), and typing time hides it. Undo is a state snapshot per word, about 1 KiB each in WRAM. [estimate] When the model keeps up, its own next-token scores can re-rank the chips for free.
- Japanese uses a kana grid and kana chips. Kana-only output is already the project rule.
- Expected speed: 12 to 18 wpm against about 6 on a grid. This is a hypothesis; reading four chips costs time that presses do not show.
- **Measure before building.** A Rust host verb (for example `typing-sim`) can replay held-out sentences through each design with the real predictor and report presses per word and the entropy bound. It needs no console work and settles C against B.

## 4. Designing around slow generation

### 4.1 Match the rate to a human activity

| Model type | Rate (planning figure) | Feels like | Fiction that fits |
| --- | --- | --- | --- |
| Decision models | inside a frame | a reflex | opponents, creatures, band members |
| Memoized answers, retrieval, fact guard | instant | recall | a host who always has the line |
| Planners and critics | about 1 s per plan | a quick sketch | a painter, a party game clock |
| Fast dialogue model | about 1 token per second, about 25 wpm | deliberate speech, a telegraph key | villagers, a phone voice, a wire feed |
| Stock `stories260K` | 7 to 28 s per token, measured | a voice through static | the existing radio and story carts |
| General assistant | 4 to 10 s per token, 2.5 to 6 wpm | setting type by hand | a clerk composing a reply; a tray and a bell |
| Dense overnight model | 1 to 2 minutes per token | the post | a letter by morning |

### 4.2 Techniques

1. **Make the wait asynchronous.** A tray, an answering machine, a mailbox. The player is never asked to watch a cursor. This is the single most important pattern for the 4 to 10 second assistant.
2. **Tier the answer.** Instant layer first (tool router, memo table, card lookup), slow model only for what is left. Most daily requests should never reach the model.
3. **Diegetic clocks.** Animal Crossing's next-day mail, Seaman's daily visit, the Satellaview hour, Derby Stallion's seasons. Players accept a wait that the fiction owns.
4. **Performers and companions.** The repository already has Wren the painter, Matt the guitarist, the lighthouse flash game and the planned kit companion (#97). The Jack Principles add: never dead air, respond to inaction, do not repeat.
5. **Fillers, but only when needed.** Studies of delayed conversational agents find natural fillers help perceived speed mainly at delays of about four seconds and more, not at 1.5 seconds, and context-specific fillers work best. [source: https://arxiv.org/abs/2507.22352 , https://dl.acm.org/doi/abs/10.1145/3472307.3484181] A spoken "let me see" belongs in the talking cart, keyed to the real expected wait.
6. **Show real work.** People value a slower service more when they can see the work being done, the labor illusion. [source: https://pubsonline.informs.org/doi/10.1287/mnsc.1110.1376] Occupied waits also feel shorter (Maister, 1985; no primary text retrieved [unverified]). The repository's own H7 plans to test this on the console. Every indicator must be driven by a true event, as #97 requires.
7. **Play during the wait.** The loading-screen minigame was patented by Namco from 1995 to November 2015 (US 5,718,632), which is why the period has so few. [source: https://www.gamedeveloper.com/business/2015-the-year-we-get-loading-screen-mini-games-back] The patent has expired. The lighthouse game is the house example: one thing worth watching, one small action that can be dropped on any beat.
8. **Ambient and overnight.** Third-party measurements put an original SNES at about 5 to 7 W while running. [source: https://consolemods.org/wiki/Comparison_of_Power_Supplies , https://www.nrdc.org/sites/default/files/consoles.pdf] Leaving it on overnight is cheap, but it must never be required: journal every token to SRAM so power-off loses minutes, not the letter. Dim and drift the picture for CRTs.

### 4.3 Making the computation watchable with period effects

- **A woven strip.** After each token, draw 128 sign bits of the hidden state as a row of two-tone tiles on BG3. It is real data, unique per token, deterministic, and costs one small VRAM write per token.
- **Candidate slips.** Show the top three candidate pieces as paper slips before one is chosen. Real scores, no slot-machine fakery.
- **HDMA sky.** A gradient whose horizon color advances with tokens done over tokens planned: dawn is the progress bar. One direct HDMA channel writing one byte costs about 34 master clocks on a 1,324-clock line, about 2.6 percent. [source: https://snesdev.mesen.ca/wiki/index.php?title=DMA_and_HDMA , https://snes.nesdev.org/wiki/Timing] Run it only while a pad has been touched in the last minute and give the time back to the model otherwise.
- **Color math.** Lamp glow, candle pools, ink that dries from highlight to ink color a few seconds after a word is set.
- **Mode 7.** Barred during stock inference (D3). Available to ternary carts if #87 confirms the kernel leaves the multiplier alone: a slowly turning globe on the almanac desk, the ferry's chart.
- **Mosaic and windows.** A picture that resolves from coarse to fine as the critic passes; a spotlight window on the quiz stage.

### 4.4 When to hide and when to show

- **Show the machinery** when the cart is an instrument or a tool: terminal, assistant, maker, tutor. Honest status lines, the weave, the candidate slips. The player asked for the work.
- **Show the craft, not the math,** when a performer stands in: painter, guitarist, clerk, correspondent. The pen moves on real tokens, but nobody says "layer 3".
- **Hide it** when the model is a person in the fiction: villagers, a fencing rival, the bird. Only diegetic tells (a glance, a stance) and never a progress bar.
- **Never fake it.** No animation that implies progress the model did not make, and no generated claim that something happened. This is already the repository's rule; the carts below keep it.


## 5. The cartridges

### 5.0 Model types to cartridges, and the shared kit

| Model type | Primary cartridge | Also used in |
| --- | --- | --- |
| General assistant (about 2M active, 4 to 10 s per token) | 5.1 Harbor Almanac | 5.15 Copy Desk, 5.9 Fair Copy (6 MiB) |
| Dense overnight model (1 to 2 min per token) | 5.2 Morning Ferry | None by default. Margin notes in 5.9 and overnight drafts in 5.10 would suit it, but a 6 MiB board holds only one big model beside a fast one, and those carts spend that slot on the assistant or on content. |
| Fast dialogue model (about 1 token per second) | 5.7 Super Low Water Village | 5.11 Night Line, 5.9 Fair Copy, 5.14 Singing Telegram |
| Stock `stories260K` (7 to 28 s per token, measured) | 5.12 The Sealed Storybook | existing carts unchanged |
| Planner, picture critic, shape-program writer | 5.13 Parlor Sketch | 5.10 Bindery, 5.2 letter enclosures |
| Decision models: tables, trees, logic-gate networks, player model | 5.4 Riposte | 5.3 Jackdaw, 5.6 quiz seating |
| On-console learning in SRAM | 5.3 Jackdaw | Quill owner lexicon, 5.5 Woodshed taste, 5.8 tutor |
| Speech front end and formant voice | 5.11 Night Line | 5.8 Night School dictation, 5.14 Singing Telegram |
| Generative music or prosody on the SPC700 | 5.5 Woodshed | House band in most carts, 5.14 |
| Memoized model | 5.6 Lantern Quiz | 5.12 Sealed Storybook, greetings everywhere |
| Fact guard and retrieval over ROM cards | 5.6 Lantern Quiz and 5.1 Harbor Almanac | 5.8 Night School, 5.15 Copy Desk |

Shared kit components, named once and referenced below:

- **K1 Quill.** The predictive pad keyboard of section 3.2, with stems, exact-letter fallback, Mouse support and an owner lexicon in SRAM.
- **K2 Card catalog and fact guard.** Fact cards in ROM (a subject, a relation, a value, a one-line text; about 64 to 128 bytes each), a keyed retrieval index, and a Bloom filter over known subject and value pairs. A Bloom filter has no false negatives, so "not in the filter" reliably means "not a known fact"; a positive must still be confirmed against the retrieved card before anything is stamped as checked. About 10 bits per fact gives a 1 percent false-positive rate, so 200,000 facts cost about 250 KiB. [derived] Facts reach generated text through slots that game code fills from the card (the repository's retrieve, rerank and fill pattern), and any number or name outside a slot is shown as unchecked.
- **K3 Tray.** An asynchronous job queue. Each job journals its token IDs to SRAM as they are produced and checkpoints the recurrent state (about 1 KiB [repo estimate]) every few tokens, two-copy, so a power cut loses minutes. Jobs resume with no replay.
- **K4 Personas and memo.** Prefix states precomputed on the host and stored in ROM so a persona starts with zero prefill, and memo tables of replies for common contexts. A memo entry is only what the cartridge's own model would have produced for that context; the host proves it token for token, and the cart can re-derive any entry on demand.
- **K5 Ledger.** Typed receipts in SRAM (who, did what, to what, where, when, who saw it), 16 bytes each, with retrieval by recency, relation and subject. The ledger owns truth; models only talk about it.
- **K6 House band.** A generative music engine that lives entirely in the SPC700's 64 KiB, driven by its own timers and random source. The 65816 sends intent through the four ports at bar boundaries and is otherwise free.
- **K7 Voice.** The speech front end (#77: lexicon, letter-to-sound tree, duration tree, pitch rules) and the formant-wave voice from `speech.md`, with prosody stepped on the SPC700.
- **K8 Tiny learners.** Bias tables, saturating counters and clause automata in SRAM. Updates are integer increments with the visible LFSR as the only random source, so the Rust reference can replay a lesson log to the same bytes: training parity, not only inference parity.
- **K9 Picture stack.** Planner (#73), composer, exact and learned critic (#75), shape programs (#74).
- **K10 Companion, saves and export.** The wait companion (#97), the shared save-slot format and PC reader (#82), QR and password sharing.

### 5.1 Harbor Almanac (the assistant cartridge)

- **Hook.** A desk almanac that answers: drop a question slip in the tray, carry on, and a bell tells you when the clerk has set your reply in type.
- **Fantasy and tone.** The reference desk of a small harbor town after closing. The clerk is an original character: exact, dry, kind, and quick to say "that is not in my cards". It is a tool with a face, never an oracle.
- **Core loop and session.** Write a slip. The instant layer tries first: a 3 KiB intent router sends sums, conversions, dates, spelling, definitions and card lookups straight to tools and answers in under two seconds [estimate]. Anything else goes to the assistant model, which composes at 4 to 10 s per token while you use the instant tools or queue up to four slips. A bell rings; read, file to the notebook, follow up. Two to ten minutes of attention per sitting; it can sit on as a desk appliance.
- **Controls and input.** K1 Quill with stems. L and R switch Tray, Tools (calculator, converter, calendar, timer, dice, lists, notes), Cards and Notebook. Mouse optional.
- **Models and their jobs.** The assistant model reads the slip, chooses between a `Call:` and an answer, and writes the reply in the turn format of `docs/models/assistant.md`. Tool names are chosen by an indexed head over the legal tools and arguments are copied from the slip, so a call costs one to three model steps, not ten [estimate]. K2 supplies cards and stamps. K4 gives four personas (Librarian, Quartermaster, Cook, Navigator) that start instantly, and memoized replies for the most common requests. The router is a bag-of-token linear model. On-console learning: the Quill lexicon, a prior over which tools this owner uses, and sixteen standing facts (name, units, home port) the model reaches through a `note` tool.
- **Time as a feature.** The tray makes every answer mail. Typing-time prefill hides the reading cost. The clerk sets each real token as a piece of type; the bell is an SPC700 sample that can be heard from the next room.
- **Save design.** 32 KiB: four tray jobs with state checkpoints (8 KiB two-copy), notebook of about 60 answers as token IDs (4 KiB), notes and lists (8 KiB), owner lexicon and priors (3 KiB), settings. All journaled per #82. `saves export` turns the notebook into a text file.
- **Audio and visual direction.** Field: deep baize green. Ink: cream paper. Highlight: lamp brass. Mode 1, BG3 text, a clerk metasprite, HDMA lamp falloff, a turning globe in Mode 7 if #87 allows. Type clicks are driven by token events; the room is otherwise quiet.
- **Precedent.** SimCity's Dr. Wright for advice tied to state; ELIZA for a frame that makes limits read as character; Dr. Sbaitso for the pack-in talking program; Carmen Sandiego's almanac.
- **Replayability and use.** The tools are useful with the model off. The notebook grows. Typing gets faster as the lexicon learns. Card packs and personas vary by build.
- **Risks and de-risking.** (1) General competence at this size: keep the claim narrow, answer from cards and tools, refuse otherwise, and gate every claim on the held-out probes (`test/assist/probes.tsv`) and a sealed dialogue set, as PRINCIPLES requires. (2) Kernel speed (#87): the instant layer carries daily use if tokens are slower than hoped. (3) Typing burden: run `typing-sim` first. (4) The assistant corpus is unfiltered by topic [repo]: an owner decision on an output word policy for a cart that families may use. (5) Wrong facts: only slot-filled, card-confirmed statements get the stamp.
- **First playable.** On today's 512 KiB board with the stock-shape assistant student already verified on both emulators: one slip from the grid keyboard, three tools (multiply, convert, lookup over 64 cards), the tray and bell, a power-cut resume. Parity tier T2 on the whole turn including the tool result.
- **Playtest criterion.** Useful if, on twenty everyday tasks (sums, conversions, a spelling, a card fact, a saved note), median time to a correct answer beats a paper almanac plus pocket calculator on at least 60 percent of tasks, and at least half of week-long testers open it again unprompted after day three. Zero stamped falsehoods on the sealed paired-fact set; false refusals reported.
- **4 MiB build.** The 17M-weight assistant, about 1,000 cards, four personas, English.
- **6 MiB build adds.** Decide by sealed evaluation between more experts (27M stored) and a much larger library (about 12,000 more cards, memo answers and eight more personas in the slow banks). The repository's own evidence favors facts from retrieval, so the library is the default recommendation. Spoken answers (K7) and a kana edition fit here too.

### 5.2 Morning Ferry (the slow-mail pen pal)

- **Hook.** Write a letter tonight; a correspondent across the water writes back by hand while you sleep, and the reply is on the mat when the first ferry comes in.
- **Fantasy and tone.** An unhurried friendship by post, set in Ferry Post's harbor. Choose one of three original correspondents (a lighthouse keeper's niece, a retired ship's cook, a field botanist). Each has an authored year of small events, so letters carry news and not only echoes. Warm, never needy: no correspondent ever scolds an absence.
- **Core loop and session.** Evening: read the reply, write 40 to 80 words with Quill (five to ten minutes), choose stationery, post it. Night: the dense model writes at 1 to 2 minutes per token, 240 to 480 tokens by morning. Morning: a ferry horn, a letter of about 85 to 180 words [derived], sometimes with an enclosure. If the console goes off, the letter resumes next time ("fog held the ferry"); three two-hour evenings do the same work as one night.
- **Controls and input.** K1 Quill with letter stems ("You asked about _", "Today I _"). The night scene accepts no required input.
- **Models and their jobs.** A one-pass letter plan first (which two of your topics to answer, which life event to tell, one question to ask back), so structure is fixed before 300 slow tokens are spent. Then the dense model writes, all 17M to 27M weights on every token. K5 holds fact slips pulled from your letters by rules (names, pets, places, dates). Names can only be emitted from retrieved slips or the correspondent's own cards, so the reply cannot invent a memory. K9 draws the enclosure (a pressed flower, a stamp) from a caption in about a second. K8 adapts greeting, length and sign-off to you.
- **Time as a feature.** Mail takes a night; that is the genre. The HDMA sky moves from night to dawn with tokens done over tokens planned. The pen moves only on real tokens, with the page hidden behind the writer's hand unless you choose to read over the shoulder.
- **Save design.** The reply's token IDs are appended to SRAM as they are produced; the recurrent state is checkpointed every 16 tokens, two-copy, so the worst loss is about a quarter to half an hour of writing [estimate]. A 32 KiB board holds about 40 exchanges at roughly 700 bytes each [estimate]; older letters shrink to their fact slips. `saves export` writes the whole correspondence as text, a keepsake.
- **Audio and visual direction.** Field: night blue-grey turning to dawn rose. Ink: letter-paper cream. Highlight: candle amber. One room, one window, the ferry as a sprite; color math for the candle. K6 plays a sparse nocturne that never loops and costs the 65816 nothing. Pen scratch per token; horn on completion.
- **Precedent.** Animal Crossing's letters (ritual without understanding), Seaman and Tamagotchi (real time), the Satellaview hour (appointment), Derby Stallion (long horizon), sound novels (text first).
- **Replayability.** Three correspondents with arcs of 30 to 40 letters each; your letters steer which events unfold; a drawer of enclosures; export.
- **Risks and de-risking.** Prose quality at this size: plan first, retrieve only three to five slips, lean on authored event cards and line families, and compare blind against a template writer. Reliance on overnight power: per-token journaling and the "any powered time counts" rule. Reluctance to type a letter on a pad: Quill, stems, and short letters are fine. No clock chip: nights are counted by finished letters.
- **First playable.** Stock-shape student on today's kernels writes a 120-token reply in the background with the token journal, and a replay cuts power at every sixteenth token and resumes; final token IDs match the Rust reference on both cores (T2). One correspondent, grid keyboard, static room.
- **Playtest criterion.** After a seven-night trial at least 60 percent of testers send a fourth letter unprompted; blind raters match each reply to the letter it answers at 70 percent or better against a shuffled control; zero invented player facts in a ledger audit; testers choose "looked forward to it" over "annoyed by the wait".
- **4 MiB build.** The 17M dense model and all three correspondents (personas are small: a prefix state and about 64 event cards each).
- **6 MiB build adds.** The 27M dense model. This is the cart where extra stored weights matter most, because every weight is active on every token and the slow-bank fetch penalty is irrelevant overnight. Also three more correspondents, a kana correspondent, more stationery, and the 64 KiB SRAM option.

### 5.3 Jackdaw (a trainable creature whose learning is the gameplay)

- **Hook.** Raise a young jackdaw in a clock tower and teach it with praise alone; its mind is a few kilobytes you can read, and what it learns is real, permanent and yours.
- **Fantasy and tone.** Caretaker of a foundling bird. Observational, lightly comic, no death and no neglect penalty. The bird has moods and tries things on its own.
- **Core loop and session.** Set out objects (bell, key, cup, ribbon, coin, mirror) and give cues (whistle rhythms, pointing). The bird acts from its current policy. Praise, discourage or ignore; the update happens at once. Open the "nest of thoughts" to read its strongest rules as picture sentences ("when BELL and not RAIN: fetch KEY"). Each week a fair day sets a trial the bird must pass unaided. Superstitions appear and must be un-taught. Ten to twenty minutes a day over two or three weeks.
- **Controls and input.** D-pad or Mouse to point, A to praise, B for "no", Y to whistle (short and long taps), X to offer an object, L and R to read thoughts. No typing.
- **Models and their jobs.** The learner is a small Tsetlin machine: clauses over about 24 boolean percepts voting for 8 actions, about 3 KiB of automaton states in SRAM. Learning is increments and decrements with no multiplication [source: https://arxiv.org/abs/1804.01508; the increment-only description is from memory of the method, unverified today], and the learned clauses are readable as written. A choice costs a few milliseconds [estimate]. A 16-byte model of the trainer (how fast and how consistently you praise) becomes the bird's trust. Overnight, an optional "dream" replays the day's lesson log for extra passes, which is real training and visibly helps the next morning.
- **Time as a feature.** Nothing here is slow. The horizon is days of short lessons, and the only overnight job is the dream.
- **Save design.** Learner state two-copy (8 KiB), lesson log ring for dreams (8 KiB), trial history, hatch seed. A "ring" exports the bird (temperament and clauses) as a QR code or password so a friend's bird can visit and attempt your trials.
- **Audio and visual direction.** Field: slate and weathered stone. Ink: chalk white. Highlight: verdigris. A 32 by 32 bird with a silver nape and a pale eye, in large readable poses. Thoughts as BG3 pictograms. The bird's chirps come from K7's prosody code: contour rises with its confidence.
- **Precedent.** Wonder Project J (praise, scold, independent pupil, un-teaching), Creatures (reward and punish; word teaching), Black and White (visible mislearning), Hey You, Pikachu! (a creature with its own will).
- **Replayability.** Every bird is its seed plus your teaching. Trials have several solutions. Visiting birds. A mischievous temperament as hard mode.
- **Risks and de-risking.** Opaque or slow learning: show clauses and confidence; tune so the first trick lands within six praises. Degenerate strategies: build the abstract twin the repository already recommends (P17) and search for trivial wins before drawing art. Animation cost: eight actions, three frames each. Frustration at mislearning: an un-teach gesture and gentle decay.
- **First playable.** One room, three objects, four actions, sixteen clauses, praise and "no", the thought viewer. A 200-event lesson log replayed by the Rust reference gives the same SRAM bytes on both emulators. That replay would be the project's first training-parity receipt.
- **Playtest criterion.** Fun if at least 70 percent of fresh players teach "fetch the key when the bell rings" within ten minutes from the control card alone; at least 65 percent predict the bird's next act after reading its thoughts; and, shown this bird and a scripted pet that unlocks tricks after a fixed count, players who are allowed to teach something contradictory identify the real learner well above chance.
- **4 MiB build.** The model is bytes. The ROM goes to animation, 30 trials, 40 objects, the town, English and kana text.
- **6 MiB build adds.** Word mimicry (K7: teach it to say a typed word, badly at first), a second species with other percepts (an owl for night trials), an aviary of sixteen authored temperaments, and a fast dialogue model for townsfolk remarks that read the trial log.

### 5.4 Riposte (real-time action with adaptive logic-network opponents)

- **Hook.** A fencing salle where every rival learns your habits within the bout and shows it in their stance, so the way to win is to notice what you always do and stop.
- **Fantasy and tone.** A provincial fencing club around 1900, woodblock look, sporting and dry. Twelve members on a ladder, each with a temperament.
- **Core loop and session.** Bouts to five touches. Three lines (high, middle, low) and five actions (lunge, parry, feint, beat, retreat); an exchange lasts a second or two. The rival's policy runs every frame. Its read of you is visible before it commits: the blade tip drifts toward the line it expects. Between bouts the master shows your habit card, the model's real counts ("after a parry you lunge low four times in five"). A bout takes two to three minutes, the ladder about forty.
- **Controls and input.** D-pad for line and footwork, B lunge, Y parry, A feint, X beat, shoulders to retreat. Two-player versus on two pads. Ghost bouts against a friend's saved style.
- **Models and their jobs.** Each rival is a decision model compiled on the host: a ROM table when the inputs fit 15 bits, a logic-gate network when they do not. Gate networks are trained with real-valued relaxations and then discretized to plain two-input gates, with no weights or multiplies at inference [source: https://papers.neurips.cc/paper_files/paper/2022/file/0d3496dd0cec77a999c98d35003203ca-Paper-Conference.pdf]. On a 65816 sixteen gates evaluate per word operation, so a 2,000-gate policy is a few thousand CPU cycles, inside the quarter-field budget of spec section 1 [estimate]. The player model is 16 to 64 bytes of saturating n-gram counters in the spirit of Shannon's eight-state machine. It persists per rival, so a rival remembers you next week. Adaptation is always shown and can be reset.
- **Time as a feature.** There is no wait at all. In the 6 MiB build the fast dialogue model composes the rival's one-line remark from the live habit counts during the bout, ready at the salute: thinking while playing.
- **Save design.** Twelve rival memories (64 bytes each), ladder state, your own style as 64 bytes exportable as a password or QR code, and a few best bouts stored as controller logs.
- **Audio and visual direction.** Field: parquet ochre. Ink: black piste lines and white jackets. Highlight: the red scoring lamp. Large 4bpp fencers at 60 Hz, an HDMA shaft of window light. Blade clicks and footfalls; K6 plays salon piano whose tempo follows the score.
- **Precedent.** Shannon's mind-reading machine and SEER; the Vanishing Act's tell before commit (P15); #55's Regatta and Lantern Sweep, which can reuse this engine.
- **Replayability.** Your own habits are the content. Ghost exchange on paper. Rivals differ in how fast they read and how much they bluff. Two-player.
- **Risks and de-risking.** The repository's finding so far is that no learned decision model has beaten authored rules [repo]. So ship authored state-machine rivals as the control build (P1) and require a blind preference before the learned ones become default. Dominant strategies: search the abstract twin first, as the Vanishing Act analysis did. Unfair-feeling adaptation: tells, the habit card, reset. A gate-network trainer is new Rust tooling: start with tables and trees and move to gates only when the input no longer fits a table.
- **First playable.** One rival, three lines, three actions, an eight-state predictor with a visible tell, grey-box art, a Rust twin, frame-exact replays on both cores.
- **Playtest criterion.** The predictor beats chance on held-out human bouts (Wilson lower bound above 0.5, as H5 in `decision-models.md` asks). Players can name one of their habits after reading the card and its frequency then falls. In a blind comparison with a non-adaptive rival, at least 70 percent pick the adaptive one as "felt like a person", with at least 23 paired players [repo power figure].
- **4 MiB build.** Twelve rivals, a large animation set, versus mode, ghost passwords. Models total a few KiB.
- **6 MiB build adds.** Sabre (cuts add a second input alphabet), a tournament with eight more rivals, post-bout remarks from the fast dialogue model, the master reading the habit card aloud (K7), a replay library.

### 5.5 Woodshed (a music companion on the SPC700)

- **Hook.** A practice-room trio that lives entirely in the sound chip: give it a chord chart and it comps, trades fours with you and never plays the same chorus twice, while the main CPU is free for anything else.
- **Fantasy and tone.** The back room of a music shop and three regulars (bass, drums, keys). Encouraging and musicianly. A utility first.
- **Core loop and session.** Pick a form (twelve-bar blues, 32-bar AABA) or enter chords bar by bar, choose style, tempo and key (with transposition for B-flat and E-flat instruments), and press Start. Play along on a real instrument, or on the pad for call and response. Drills: interval and chord-quality ear training, and a click that slowly drops out. Five to thirty minutes.
- **Controls and input.** Chord entry on a wheel (root, then quality). D-pad scale degrees and face-button articulations for pad solos. L and R cue fills and stop-time. No typing.
- **Models and their jobs.** K6 is the product here: a variable-order Markov model, or a few KiB of int8 or gate logic, over degree, rhythm cell and chord-tone class per instrument, held in audio RAM and stepped by the SPC700's own timers. At 120 beats per minute a sixteenth note is about 128,000 SPC700 cycles, so a note decision can use a tenth of that [estimate]. The 65816 only sends the chart and cues through the ports at bar lines, as Pulse Deck already does. K8 keeps a 64-byte table of your tempo drift, weak intervals and the fills you keep.
- **Time as a feature.** Music is the one product that must be on time, and it is. The cart proves the two-CPU pattern in its cleanest form: the acceptance test runs the band while the 65816 is fully loaded with the stock model and requires zero dropped beats.
- **Save design.** Sixteen charts (64 bytes each), a practice log by session, the taste table, tempo records. Song recipes follow #82.
- **Audio and visual direction.** Field: warm wood brown. Ink: chart-paper cream. Highlight: amber valve glow. A scrolling chart with a playhead; three small players whose motions follow note events read back from the SPC700. Eight BRR voices: upright bass, brushes, electric piano, comping guitar, with echo as the room.
- **Precedent.** Band-in-a-Box, the Miracle Piano (a console music teacher that failed on the price of its peripheral; this one needs none), the Continuator, and the repository's own music carts, which it complements: Pulse Deck is a groovebox, Afterimage an arranger, A Good Measure a character piece.
- **Replayability.** It is a tool. Unlimited charts, styles, adaptive drills.
- **Risks and de-risking.** Generated comping that sounds random: rules first, with the model choosing only among idiomatic cells, and the repository's blind listening protocol against an authored loop. The 64 KiB audio RAM budget (driver, about 30 KiB of samples, up to 16 KiB of model, 4 KiB echo): price it in the pack report. Overlap with Pulse Deck: share one engine and say so.
- **First playable.** A blues in F: generative bass and drums from a 2 KiB table on the SPC700, chart display, tempo control. Acceptance: ten minutes with no repeated four-bar bass line (hash of the event log) and no dropped beat under full 65816 load, with audio compared across both cores.
- **Playtest criterion.** Twelve or more musicians practice fifteen minutes with Woodshed and with a fixed loop at equal sound: at least 65 percent prefer Woodshed; blind listeners cannot tell generated choruses from authored ones above 60 percent; half the musicians use it again within a week.
- **4 MiB build.** Six styles, forty forms, drills. The model must fit audio RAM whatever the ROM size; the ROM holds style packs that are swapped in.
- **6 MiB build adds.** Fourteen styles, a spoken count-in and solfege (K7), "lead sheet from a lick" using the #83 lick analysis, and a teacher's note written by the fast dialogue model from the practice log.

### 5.6 Lantern Quiz (an instant-answer quiz host)

- **Hook.** A quiz night for one to five players whose host never stalls: every question is checked against the cartridge's own cards, every quip lands on the beat, and one round lets you catch the machine bluffing.
- **Fantasy and tone.** Quiz night in the reading room of the town institute. An original emcee, quick and dry, kinder than the genre's usual host. All ages.
- **Core loop and session.** Rounds of six. Quick Lamp: buzz in on multiple choice. Sort It: order four things by a number from the cards. The Fib: the host states three facts about a subject, two from cards and one written by the language model in the same voice; find the fib. Lightning to finish. A party session runs 15 to 20 minutes; a solo daily ladder takes five.
- **Controls and input.** Up to five pads through a Multitap, or pass one pad. Face buttons answer. Initials only; no typing.
- **Models and their jobs.** K4 memo tables carry the host: lines for the couple of thousand most common game states (streaks, ties, comebacks, categories), written offline by the cart's own fast model, curated, and shipped as token IDs. Live inference handles rare states and names during intermissions. K2 does the rest: questions are templates over card triples with a unique answer by construction, distractors are same-type values, and the guard referees the Fib round by requiring that the fib contradicts a card. A 16-byte skill estimate per player per category sets question difficulty and optional handicaps. A small decision table chooses whom the host teases.
- **Time as a feature.** Memoization makes the host instant. The model's slowness is confined to intermissions, where K6 vamps and scores animate. In the Fib round the player is the verifier and the model's confabulation is the content.
- **Save design.** Eight player profiles, a seen-question bitmap so nothing repeats for months (20,000 questions is 2.5 KiB), scores, and a fib hall of fame.
- **Audio and visual direction.** Field: bottle green. Ink: ivory. Highlight: lamp yellow. A spotlight window on the stage, a buzzer lamp per player, stings and a generative vamp. Host voice as text blips, or K7 speech in the 6 MiB build.
- **Precedent.** You Don't Know Jack and the Jack Principles for pacing and awareness; Fibbage and Balderdash for the bluff; Super Bomberman for the Multitap as a party device; Carmen Sandiego for facts as play.
- **Replayability.** About 20,000 generated questions in 4 MiB at roughly 32 bytes each [estimate], parties, the daily ladder, seating by skill.
- **Risks and de-risking.** Dull or ambiguous generated questions: curate templates, not instances, and check uniqueness automatically. Wrong or dated facts: restrict cards to stable relations (historical dates, physical geography, the sciences), show the snapshot date in the credits, record sources in the #49 manifest (Wikidata is CC0, per spec section 3). A fib that is accidentally true: the referee demands a contradiction, not mere absence. Tiny-model humor: the memo set is curated on the host. Multitap in the harness: verify on both cores early.
- **First playable.** No model at all: 200 questions from 500 cards, one round type, two pads, authored host lines, guard check. Then memo patter, then the Fib round.
- **Playtest criterion.** Groups of three or four play twenty minutes: at least 75 percent ask for another round; no dispute upheld against the card set in a 500-question audit; fibs are found 40 to 70 percent of the time; no silence over two seconds outside intermissions.
- **4 MiB build.** The fast dialogue model (about 1 to 1.5 MiB with its memory) and about 2.5 MiB of cards, questions, 2,000 host lines and 600 precomputed fibs.
- **6 MiB build adds.** Two more MiB of cards in the slow banks (about 60,000 questions), fibs written live between rounds, a spoken host, and a kana pack.

### 5.7 Super Low Water Village: The Remembered Year (a living village)

This is the planned Super Low Water (#10) with the fast dialogue model, not a new cartridge.

- **Hook.** A tidal village of twelve neighbors who remember what you actually did, tell each other, and bring it up in their own words a season later.
- **Fantasy and tone.** A year on a tide-bound shore. Choices with two defensible sides (open the gate for the ferry or keep it shut for the seed beds). Quiet, specific, never a quest list.
- **Core loop and session.** Walk, help, choose, talk. Talking uses a collected topic plus one of eight acts (greet, ask, thank, apologize, tease and so on). A neighbor's line of 16 to 24 tokens streams at about a token a second while you keep moving. Four seasons of seven days; twenty to thirty minutes a day; about ten hours a year.
- **Controls and input.** Pad only. Topic and act menus (design E). No typing.
- **Models and their jobs.** The fast dialogue model writes each line from a persona prefix state (K4, one per neighbor per season, about 1 KiB each) and two receipts chosen from the ledger (K5) by recency, relation and subject. Names and objects come only through slots filled from those receipts, so a neighbor cannot mention something that did not happen. Gossip spreads by rule: each night receipts travel one step along the social graph. Each neighbor keeps an 8-byte model of you (do you keep promises, whom do you favor) that shifts greetings and trust. Daily schedules are small trees. First greetings for common situations are memoized.
- **Time as a feature.** A neighbor notices you from four tiles away and starts composing, so the first words are ready as you arrive. The stream is slower than reading and close to deliberate speech; character blips carry it, as in EarthBound.
- **Save design.** Ledger of about 750 receipts two-copy (24 KiB), world state (4 KiB), and remembered quotes as token IDs so a neighbor can repeat exactly what they once said (4 KiB).
- **Audio and visual direction.** Field: tidal grey-green. Ink: sand cream. Highlight: lantern orange. A scrolling Mode 1 map with the tide as an HDMA water line; seasons by palette. K6 plays shore music that follows the tide.
- **Precedent.** Animal Crossing, the NES Low Water Village, EarthBound's spoken-register text, Facade's acts, Derby Stallion and Princess Maker for the year-long arc.
- **Replayability.** Two-sided choices, twelve relationships, gossip paths that differ each year.
- **Risks and de-risking.** The repository found its two-word consumers gave the same words for different evidence [repo]. So publish counterfactual-sensitivity receipts (H3) before any art: change one receipt and the right slot must change. Every receipt type has an authored line, and the model-off edition is the whole game. Keep scope to twelve people, one village screen and three interiors.
- **First playable.** Extend the Notice Board consumer: three neighbors, one dilemma, 32 receipts, authored lines throughout, and a live line from the stock-shape student under slot constraints. Sixteen minimal pairs: the changed receipt changes the line in the right slot at least 90 percent of the time.
- **Playtest criterion.** After two sessions at least 80 percent of players can cite, unprompted, something a neighbor said about a specific thing they did; shown the real build and one with shuffled memories, at least 70 percent pick the real one; day-three return.
- **4 MiB build.** About 1.8 MiB of model (core, n-gram memory, experts, snapshots, line bank) and 2.2 MiB of game.
- **6 MiB build adds.** A second village across the water in the slow banks, double the line bank and snapshots, a kana edition, voices for three elders (K7), and letters to and from Morning Ferry's correspondents.

### 5.8 Night School (a tutor)

- **Hook.** Evening classes on a cartridge: a tutor that knows which cards you are about to forget, says each word aloud, and never teaches a fact it cannot back with a card.
- **Fantasy and tone.** Adult evening classes at the institute. Patient, plain, a little proud of you.
- **Core loop and session.** A ten-minute lesson: 15 to 25 reviews chosen by a Leitner or SM-2 style schedule, plus five new cards. Decks done well instead of many: kana for English speakers, English spelling and vocabulary by dictation, mental arithmetic, and an almanac deck. Miss a card and the tutor writes a short hint from the card. "Ask the tutor" answers questions within the course.
- **Controls and input.** Mostly choice buttons; Quill's exact-letter mode for spelling; a number pad for sums.
- **Models and their jobs.** The schedule is three bits per card plus a four-parameter mastery estimate per skill group in SRAM, which is the player model that adapts. K7 speaks every prompt; dictation is Speak and Spell on a console. The fast dialogue model writes hints with card-filled slots (K2), so hints cannot be wrong. A per-student confusion table (which letters or kana you mix up) picks the distractors. K4 memoizes the common hints.
- **Time as a feature.** Lessons are instant. A hint streams during the pause after a miss, before the retry. Without a clock, a "day" is a completed lesson; entering the date at boot enables true spacing.
- **Save design.** Three students: 20,000 cards at three bits is 7.5 KiB each, 22.5 KiB in all, plus mastery and confusion tables. 32 KiB is tight; 64 KiB is comfortable.
- **Audio and visual direction.** Field: blackboard green-grey. Ink: chalk. Highlight: brass bell. Chalk strokes for kana with stroke order; K6 off during lessons.
- **Precedent.** Leitner boxes (1972), SuperMemo (1987), Speak and Spell (1978), the Miracle Piano as the SNES's own teaching system.
- **Replayability.** Daily use over months; user decks in the larger build.
- **Risks and de-risking.** Voice intelligibility is the lesson: dictation uses a validated word list that excludes confusable pairs until the voice reaches the repository's 75 percent rhyme-test bar. Curriculum sprawl: four decks. Japanese voice quality: the Kokoro-based plan in `japanese-support.md`.
- **First playable.** The kana deck with the existing Japanese timing model and authored units, a Leitner schedule in SRAM, no language model.
- **Playtest criterion.** Learners with no kana reach 80 percent recognition of 46 hiragana after seven ten-minute lessons and do no worse than a paper-flashcard group given equal time; fresh listeners score 90 percent on the validated dictation list; day-seven return.
- **4 MiB build.** Three decks (about 6,000 cards), the voice, the fast model for hints.
- **6 MiB build adds.** The almanac deck (12,000 or more cards in the slow banks), user-made decks on 64 KiB SRAM, a second voice.


### 5.9 Fair Copy (a writing helper)

- **Hook.** A pad-only writing desk where the cartridge finishes your words, offers the next phrase, finds the rhyme, and leaves pencil notes in your margin overnight.
- **Fantasy and tone.** A writer's attic room. The helper is a second hand in the margin, not a character who talks over you.
- **Core loop and session.** Write diary entries, letters, poems and short pieces of up to about 600 words with Quill. Ask for help when you want it: Continue (three next phrases as chips), Rhyme, Another Word, Scan (meter check for poems), Title, and in the larger build Tighten (rewrite one sentence shorter) and Margin Notes (left overnight: one thing praised, one questioned, one cut suggested). Ten to thirty minutes.
- **Controls and input.** K1 Quill is the whole instrument here; Mouse optional. Help is always a chip to accept, never an automatic insertion.
- **Models and their jobs.** The fast dialogue model suggests phrases. Rhyme and stress come from the speech lexicon (CMUdict is permitted with notice [repo]); synonyms from a WordNet-derived table (CC BY 4.0 [repo]). The assistant model rewrites a sentence in the tray and shows a before and after to accept or reject. The same model writes margin notes overnight (the dense model would suit that job, but a 6 MiB board holds only one big model beside the fast one, and Tighten needs the interactive one). K7 reads a piece aloud for proofreading by ear. K9 draws a title vignette from the title in about a second. The Quill lexicon makes this the cart that learns its owner fastest.
- **Time as a feature.** A person writes on a pad at about ten words a minute, and one token per second is about twenty-five. This is the first cart where the model is faster than the player, so the fast model is never the bottleneck. Slow tools go through the tray; notes arrive with the morning.
- **Save design.** Text as token IDs costs about half a byte per character, so 32 KiB holds roughly 10,000 words [derived]. `saves export` writes plain text; a page can be shown as a QR code.
- **Audio and visual direction.** Field: warm paper. Ink: blue-black. Highlight: red pencil for the helper's marks. A page, a pen, a window. Ink dries by color math. K6 optional rain.
- **Precedent.** RPG Tsukuru and Sound Novel Tsukuru (long text entered on a pad), Mario Paint (a creative tool with toys inside), POBox and T9 (prediction as the period's answer), Racter as the caution against overselling machine prose.
- **Replayability.** It is a notebook. Forms (haiku, limerick, letter) give prompts; pieces can feed Bindery and Morning Ferry.
- **Risks and de-risking.** Few people will write long text on a console: design for short forms and measure presses per word. Suggestions that steer the writer: opt-in chips and an acceptance-rate target. A rewrite that changes meaning: show the difference and require a press to accept.
- **First playable.** Quill, one page, the rhyme tool and export; five testers write a four-line poem and presses per word are logged.
- **Playtest criterion.** Median time for a 50-word diary entry is under six minutes with Quill against twelve or more on the grid, within subjects; "these felt like my words" scores four of five or better; 20 to 40 percent of phrase chips are accepted (useful, not steering); half of testers keep at least one margin note.
- **4 MiB build.** The fast model, lexicons, rhyme and synonym tables, forms, export.
- **6 MiB build adds.** The assistant model beside the fast one for Tighten and Margin Notes, read-aloud, and a kana edition.

### 5.10 Bindery (a game-maker utility)

- **Hook.** Make a sound novel on the console itself: you outline the scenes, the cartridge drafts the prose, paints each backdrop from its caption in about a second, scores the mood, and binds a playable story you can hand to a friend.
- **Fantasy and tone.** A bookbinder's bench. Craft, patience, pride in a finished object.
- **Core loop and session.** Outline scene cards (a caption of up to twelve words, a mood, exits). Draft: write the text yourself or ask for a draft of 40 to 80 tokens, which takes a minute or so while you outline the next card. Paint: the planner and composer draw the backdrop. Score: choose a mood and the House band supplies the bed. Proof: a rules checker walks every route (all scenes reachable, every path ends, flags consistent). Bind: save, play, export. A play mode reads finished novels, including ten built with the tool and shipped on the cart.
- **Controls and input.** Quill for captions and text; a card table with D-pad or Mouse; no free drawing.
- **Models and their jobs.** K9 planner in about a second per caption, the critic naming what is missing, shape programs for subjects outside the library (6 MiB). The fast dialogue model with a narrator expert drafts text. The Idea Machine pitch model (#79) can supply a premise. K6 turns a mood into a music recipe. K7 can narrate. Branch conditions compile to a small table.
- **Time as a feature.** A maker tolerates queues: the repository's PLAN, WRITE, CRITIQUE, REVISE strip shows the pipeline. "Leave the manuscript with the binder" drafts a whole outline overnight.
- **Save design.** A 40-scene novel is about 11 KiB (caption, plan, about 150 tokens of text, links, flags and a music recipe per scene) [estimate]. 32 KiB holds two, 64 KiB five, 128 KiB ten. The `.srm` exports through `saves export`, and a new host path (for example `game-maker new --from-save`) can turn a console-made novel into a standalone ROM project, joining the on-console maker to #20.
- **Audio and visual direction.** Field: bench brown. Ink: bone paper. Highlight: binder's red thread. Backdrops lean on silhouette, the sound novel's own period style and the kindest one for a planner.
- **Precedent.** Sound Novel Tsukuru (64 KiB SRAM, broadcast stories), RPG Tsukuru: Super Dante, Dezaemon (128 KiB), Mario Paint, Kamaitachi no Yoru for the form.
- **Replayability.** Making, sharing, and ten shipped novels as proof that the tool is enough.
- **Risks and de-risking.** Scope: it is a tool plus content, so the shipped novels must be made with the tool. Draft quality: short, editable, and structure stays with the author. Picture coverage: silhouettes and the concept library. SRAM size: an owner decision.
- **First playable.** A five-scene novel: outline, backdrops from typed captions through the #73 planner, hand-typed text, play mode, and a round trip through `.srm` on the host.
- **Playtest criterion.** A fresh author binds a six-scene branching story in 45 minutes or less, and a second person plays it to an ending without help, in at least 80 percent of pairs. Authors keep at least half of drafted sentences after editing and none reports that the tool wrote the story instead of them.
- **4 MiB build.** Planner tables and concept library (about 1.5 MiB), the fast model (about 1.5 MiB), the tool and three sample novels.
- **6 MiB build adds.** The shape-program writer and a larger concept library in the slow banks, ten novels, narration, the premise button.

### 5.11 Night Line (a talking cartridge)

- **Hook.** A telephone to a town that talks back: dial a number, hear a voice answer in its own character, and leave a message for the ones who only call back in the morning.
- **Fantasy and tone.** Late evening, one lamp, a telephone and a growing phone book. Twelve original voices on the line: a baker, a night porter, a tide-table service, a storyteller. Companionable and a little strange.
- **Core loop and session.** Dial a number from the phone book (numbers are found in other calls, on notices, by wrong numbers). The other end picks up at once: the persona's prefix state and a memoized greeting are already in ROM. You answer by choosing among three or four predicted replies, or type a short line. The voice thinks aloud briefly, then speaks a sentence. Three to six exchanges; hang up with B. Services: a speaking clock for the session or entered date, Dial-a-Story, the town's tide report. Some numbers reach an answering machine: leave a message and the phone rings back when the reply is ready. Five to ten minutes.
- **Controls and input.** A keypad on screen; reply chips on the face buttons; Quill when you want your own words. Every menu also has a chime pattern, so the cart can be used with the eyes closed.
- **Models and their jobs.** K7 is the star: lexicon and letter-to-sound for any word the model can emit, the duration tree, pitch rules, and the formant-wave voice with per-persona settings (pitch range, formant scale, rate). The fast dialogue model writes each sentence of 10 to 14 tokens, restricted to words the lexicon covers so everything can be said (the repository's speech H5). A sentence takes 10 to 14 seconds to compose and about 4 to speak, so the voice speaks sentence by sentence with a spoken filler only when the wait passes about four seconds, as the filler studies suggest. Prosody and hold music run on the SPC700 beside the 65816. K4 supplies personas and stories; K5 remembers what you told whom.
- **Time as a feature.** Telephones come with rings, holds, "let me see" and "I will call you back". Every wait the hardware needs already has a name here.
- **Save design.** Phone book, relationships and receipts, and a call log as token IDs. Because synthesis is deterministic, any past call can be replayed exactly from about a hundred bytes.
- **Audio and visual direction.** Field: dark teal. Ink: cream. Highlight: amber dial lamp. Almost nothing on screen: the keypad, a caption line (exact text, on by default at first), a silhouette whose mouth follows SPC700 events as Signal Voice already does. Three DSP voices for speech, the rest for the band.
- **Precedent.** Dr. Sbaitso (a program that speaks its replies), Seaman (a voice with attitude), Real Sound: Kaze no Regret (play by ear, chimes at choices), Speak and Spell, SoundLink (a voice beside the game).
- **Replayability.** Twelve relationships that develop, numbers to discover, daily services, stories.
- **Risks and de-risking.** Intelligibility: captions, lexicon-covered output, and the repository's listener tests before any claim. A tiring voice: three well-tuned voices before twelve. Names the lexicon lacks: a "spell it as it sounds" entry, as talking programs of the period expected.
- **First playable.** One number that is a speaking clock and one persona with authored lines spoken by the formant voice with captions; B cuts the audio at once. Then live sentences.
- **Playtest criterion.** Fresh listeners transcribe spoken replies without captions at 75 percent word accuracy or better; with eyes closed, 70 percent complete "call the baker and ask about the order" within three minutes; fillers shorten the perceived wait against silence in an A and B test; 60 percent dial a second number unprompted.
- **4 MiB build.** The fast model, twelve personas, the lexicon and units, half a MiB of memoized stories.
- **6 MiB build adds.** Thirty personas, more stories in the slow banks, answering machines that write longer replies overnight, and a kana line with the Japanese voice.

### 5.12 The Sealed Storybook (the stock model, memoized, with the player as verifier)

- **Hook.** A thousand bedtime tales with thirty-two endings each, every page exactly what the cartridge's own model would write, and you can watch it prove any page while you read.
- **Fantasy and tone.** A shelf of small odd tales, honest about their author: a 260,000-parameter storyteller with a child's vocabulary. The charm is their strangeness and the wax seal that says the machine really wrote them.
- **Core loop and session.** Choose a book by its opening line. A page of about 40 tokens appears at once from ROM. Pick one of two continuations (the model's own top-two samples, shown by their first words). Six pages reach one of 32 endings. Meanwhile the cart recomputes the page live at the stock speed and presses a dot of wax under each word it confirms; a fully confirmed page earns a seal that is kept. A bedtime read takes five minutes. Sealing one path of 240 tokens takes about 67 minutes of live inference, and a whole book of 63 pages, walked depth first so the cache is reused at each fork, takes about 15 hours, or two nights [derived by interpolating between the two measured stock figures, 7.21 s at position 1 and 27.73 s at position 255, T1/T2 parity]. Sealing all thousand books would take most of two years of continuous running, so the full shelf is a collector's horizon and never a requirement.
- **Controls and input.** A and B choose; Y toggles the proof view; at an "open door" (6 MiB) you may type one word and let the model continue live.
- **Models and their jobs.** Stock `stories260K` int8, unchanged and already at T1/T2 parity. K4 memo trees built by the Rust integer reference: 63 pages per book is about 2.8 KiB, so roughly a thousand curated books fit beside the model in 4 MiB [derived]. Sampling uses the visible LFSR with a per-page seed so both branches are reproducible.
- **Time as a feature.** The memo tree makes a 7 to 28 second model feel instant, and the sealing turns the same slowness into a visible act of verification. The project's core rule, prove every token, becomes something a player does.
- **Save design.** One bit per sealed page (63,000 pages, about 7.7 KiB for the library), bookmarks, favorite endings as path bits.
- **Audio and visual direction.** Field: nursery blue-grey. Ink: storybook cream. Highlight: sealing-wax red. One page, one vignette, one candle. A soft tick per confirmed word.
- **Precedent.** Otogirisou (branching text with sound, replayed for new routes), gamebooks, the project's own terminal and its cache inspector.
- **Replayability.** A thousand books, 32,000 endings, and seals to collect.
- **Risks and de-risking.** The stories are odd: curate on the host, keep the most coherent tenth, and say plainly what wrote them. A memo entry that differs from live output would be a broken promise: the build verifies every page, and a planted mismatch must show a cracked seal in CI.
- **First playable.** Four books on today's 512 KiB board, with sealing on one page; a replay on both cores shows sealed tokens equal memo tokens and the planted mismatch fails.
- **Playtest criterion.** Readers finish at least two books in a sitting; half try the proof view and can say in their own words what the seal means; at least 80 percent prefer instant pages with sealing to live generation alone.
- **4 MiB build.** The stock model and about a thousand books.
- **6 MiB build adds.** About 150 open doors: cache snapshots at the end of a first page (340 bytes per position [repo], about 13.6 KiB each) copied from the slow banks by DMA, so a typed word continues the story live with no prefill. Also a picture plan per page and read-aloud.

### 5.13 Parlor Sketch (planner, critic and shape programs as a party game)

- **Hook.** A drawing-room guessing game where the console both draws and guesses: it sketches a secret caption stage by stage for the room, then tries to name what you draw before the sand runs out.
- **Fantasy and tone.** A parlor evening with an easel. Wren, the painter from the Scene Composer, hosts.
- **Core loop and session.** It Draws: the planner turns a secret caption into a scene plan in about a second, then reveals it in stages (wash, far layer, near layer, each subject stroke by stroke) while players buzz and choose among six captions; earlier is worth more. You Draw: one player sketches for 40 seconds with the Mouse or pad while a recognizer posts its top three guesses each second and the other players race it. Fix It: the critic's complaint about a flawed scene ("no moon") is the clue, and players race to repair it. Fifteen minutes for a party; a solo gallery mode.
- **Controls and input.** Mouse in port one for drawing, pads on a Multitap in port two for buzzing, or one pad passed around.
- **Models and their jobs.** The fast planner (#73) and composer; the exact and learned critic (#75); the shape-program writer (#74) for subjects outside the library; and one new small model, a sketch recognizer: a gate network or small ternary classifier over a downsampled drawing, 64 to 128 classes, trained from Quick Draw or the TU Berlin sketch set (both CC BY 4.0 [repo]; Quick Draw is approved so far only as a drawing prior and for concept frequency, so training a classifier on it is a new use for the owner to confirm). A per-player skill byte sets the reveal speed.
- **Time as a feature.** Everything answers in about a second, so the compose time itself (0.8 to 7.3 s by the repository's cycle-model estimate, no parity tier) becomes the game clock through the staged reveal.
- **Save design.** A gallery as recipes (64 to 128 bytes each), scores, and players' sketches kept for export so the recognizer can be improved from real pad and mouse drawings.
- **Audio and visual direction.** Field: parlor wallpaper green. Ink: charcoal on cream. Highlight: gilt frame. Mosaic to resolve the picture; K6 plays parlor piano.
- **Precedent.** Mario Paint and the Mouse; parlor drawing games; the project's Picture Letters and Scene Composer.
- **Replayability.** Thousands of captions, friends' drawings, a machine to beat.
- **Risks and de-risking.** A recognizer trained on Quick Draw may not transfer to pad drawings: collect playtest sketches early. Pictures strangers cannot read: the repository's naming test is the ship bar.
- **First playable.** It Draws with the eight existing Scene Composer captions and multiple choice; then typed captions when #73 lands.
- **Playtest criterion.** Strangers name the subject before the last stage in 60 percent of rounds; the recognizer's top three contains the answer for 70 percent of fresh players' sketches; three in four groups ask for another round.
- **4 MiB build.** Planner tables, the concept library, the recognizer, 2,000 captions.
- **6 MiB build adds.** The shape-program writer with its fast-model backbone, 6,000 captions, a larger library.

### 5.14 Singing Telegram (two CPUs writing and singing one small song)

- **Hook.** Type a name and an occasion; the cartridge writes a four-line verse, sets it to a tune and sings it, and the whole telegram is forty bytes you can replay or pass on.
- **Fantasy and tone.** A telegraph office with a singing messenger. Light, brief, a gift.
- **Core loop and session.** Enter a name (a few presses) and pick an occasion from a list. The band vamps an intro on the SPC700 while the 65816 writes four lines under a meter and rhyme grammar, about 30 to 40 tokens. Then the messenger sings them with the words lit karaoke style. Keep it, replay it for the person, or show its code. Two minutes each.
- **Controls and input.** Quill's exact-letter mode for the name, with a "spell it as it sounds" option; menus for the rest.
- **Models and their jobs.** The fast dialogue model with the lyrics expert of #83, constrained for meter and rhyme. K7 supplies syllables and stress; the House band fits a melody to the stresses and vamps until the last line is ready; the formant voice sings, which flatters it because sung vowels are long and the tune carries the phrase. This is the smallest complete product of the song-writer pipeline and it needs no persistence decision for A Good Measure.
- **Time as a feature.** "Vamp till ready" is what accompanists have always done. The wait is the intro.
- **Save design.** A recipe of name tokens, occasion and seed, about 40 bytes; two hundred fit in 8 KiB; shareable as a short password or QR code and rebuilt exactly on any copy of the cart.
- **Audio and visual direction.** Field: telegraph-office green. Ink: telegram cream. Highlight: brass buttons. One character, one counter, bouncing lyric marker.
- **Precedent.** Daisy Bell at Bell Labs in 1961; Mario Paint's composer; A Good Measure's planned sung lines.
- **Replayability.** A new telegram per person and occasion; a book of kept ones.
- **Risks and de-risking.** Mispronounced names: the phonetic entry. Weak verse: authored line families with the model choosing and filling, compared blind against templates, as #83 already requires. Sung intelligibility: the lit lyrics.
- **First playable.** One authored verse with a name slot, a rule melody and the sung voice; no language model.
- **Playtest criterion.** The recipient, not the typist, understands the name and occasion (90 percent with lyrics on screen, 60 percent by ear alone) and visibly smiles or laughs in 70 percent of deliveries; typists make three or more in a first sitting.
- **4 MiB build.** The fast model with the lyrics expert, the voice, six occasions, four musical styles.
- **6 MiB build adds.** Twenty occasions, duets, a kana edition, longer songs that hand off to A Good Measure.

### 5.15 Copy Desk (the player as verifier)

- **Hook.** You are the night editor: the wire machine files plausible copy all evening, some of it wrong, and you must catch every error against the clippings file before the presses roll.
- **Fantasy and tone.** A small-town paper's night desk. Ink, deadlines, dry humor.
- **Core loop and session.** Wire items of two or three sentences arrive at about two characters a second, the pace of a tired teleprinter. Each asserts a few facts. Look things up in the clippings file (the card catalog, searched by keyword with Quill), strike what is wrong, pass what is right, and send the page before the deadline, which is the number of tokens left in tonight's feed. The morning edition scores misses and false strikes. A shift takes fifteen minutes.
- **Controls and input.** Cursor over the copy, A to strike, X to open the file, Quill to search.
- **Models and their jobs.** The fast dialogue model, or the assistant between shifts through the tray, writes the copy. Its natural confabulations are the puzzle, topped up with planted swaps so difficulty is tunable. K2 is the answer key: the guard decides which statements are card-backed. A small player model tracks which error types you miss and feeds you more of them. Memoized items fill the first shifts.
- **Time as a feature.** The stream speed is the fiction, and the unreliable author is the game. This is the one cart where a model that makes things up is exactly what is wanted, with a strict referee beside it.
- **Save design.** Career record, error-type table, front pages kept as token IDs.
- **Audio and visual direction.** Field: newsprint grey. Ink: black. Highlight: editor's red. Teleprinter clatter per token, a clock, a spike for killed copy.
- **Precedent.** Carmen Sandiego and its almanac; newsroom games; the Fib round of 5.6 made into a whole game.
- **Replayability.** Endless copy, a difficulty that follows you, beats (shipping, weather, sport) with their own card sets.
- **Risks and de-risking.** Errors that are too subtle or too silly: tune the mix with the planted swaps. Lookup friction: Quill plus one-press lookup of any highlighted name. It shares almost everything with 5.1 and 5.6, so it is cheap once they exist.
- **First playable.** Twenty authored wire items with planted errors over the quiz's first 500 cards; no model.
- **Playtest criterion.** After the tutorial players catch 50 to 80 percent of errors with under 20 percent false strikes, open the file at least three times a shift, and ask for another shift.
- **4 MiB build.** The fast model and about 6,000 cards.
- **6 MiB build adds.** 20,000 cards in the slow banks, more beats, a weekly long feature written overnight.

## 6. Which three to build first

Ranked by impact per unit of work, counting what each leaves behind for the others.

1. **Harbor Almanac (5.1).** It is the owner's stated centerpiece, and building it creates Quill (used by eight of the fifteen carts), the card catalog and guard (four, plus two more that use the same retrieve-and-fill pattern over SRAM receipts), the tray (six) and persona snapshots with memo tables (seven); see 7.2. Its first playable runs today on the stock board with the stock-shape assistant student that is already verified on both emulators, so it does not wait for the ternary kernels (#87), the runtime (#104) or the new boards (#105).
2. **Lantern Quiz (5.6).** It needs no model for its first playable and no slow-model quality for its fun, so it is immune to the largest technical risk. It forces the catalog, the guard and memoization to be good, adds the Multitap to the harness, and is the build that shows best to a room. Its card pipeline then feeds the Almanac, Night School and Copy Desk.
3. **Morning Ferry (5.2).** Given Quill and the tray, what remains is a room, a ledger and a letter plan. It is the only home for the dense model, the most original use of the time constraint, and the cart least hurt if kernels come in slow: a slower model means a shorter letter or a second night. It can be prototyped now with the stock-shape student.

Suggested order of work: start the quiz's card pipeline and the Quill simulation in the same sprint; ship the model-free quiz first; bring up the Almanac on the stock board; then the Ferry. In parallel, a second agent can take the non-language track, which shares nothing with the above and hedges it: Riposte (5.4) and Jackdaw (5.3), in the same way the roster already treats #78 as independent work. Jackdaw's training-parity receipt is the cheapest new headline in the slate.

## 7. Dependency map

### 7.1 Cartridges to model types

P is the primary model, S a supporting one, 6 means only in the 6 MiB build. In the last column, S for 5.2 and 5.7 means the same retrieve-and-fill pattern over SRAM receipts instead of ROM cards. The dense model has one home because a 6 MiB board holds only one big model beside a fast one, and the other carts spend that slot on the assistant or on content.

| Cartridge | Assistant | Dense | Fast | Stock | Picture | Decision | Learning | Speech | SPC700 gen. | Memo | Guard and cards |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 5.1 Harbor Almanac | P | | | | | S | S | 6 | | S | P |
| 5.2 Morning Ferry | | P | | | S | | S | | S | | S |
| 5.3 Jackdaw | | | 6 | | | P | P | 6 | | | |
| 5.4 Riposte | | | 6 | | | P | S | 6 | S | | |
| 5.5 Woodshed | | | 6 | | | | S | 6 | P | | |
| 5.6 Lantern Quiz | | | S | | | S | S | 6 | S | P | P |
| 5.7 Low Water Village | | | P | | | S | S | 6 | S | S | S |
| 5.8 Night School | | | S | | | | S | P | | S | P |
| 5.9 Fair Copy | 6 | | P | | S | | S | 6 | | | |
| 5.10 Bindery | | | P | | P | S | | 6 | S | | |
| 5.11 Night Line | | | P | | | | | P | S | S | |
| 5.12 Sealed Storybook | | | | P | 6 | | | 6 | | P | |
| 5.13 Parlor Sketch | | | 6 | | P | S | S | | S | | |
| 5.14 Singing Telegram | | | P | | | | | P | P | | |
| 5.15 Copy Desk | S | | P | | | S | S | | | S | P |

### 7.2 Cartridges to kit and tooling

| Cartridge | Kit it needs | Repository work it waits on | First playable can start now? |
| --- | --- | --- | --- |
| 5.1 Harbor Almanac | K1, K2, K3, K4, K10 | Full build: #87, #104, #105, the assistant model (#39, #71, #90). | Yes, on the stock board with the stock-shape student. |
| 5.2 Morning Ferry | K1, K3, K5, K6, K8, K9, K10 | Full build: #87, #104, #105, the dense model, #82. | Yes, same route. |
| 5.3 Jackdaw | K8, K10 | A Rust learner reference and twin; #82. No language-model dependency. | Yes. |
| 5.4 Riposte | K8, K6 | #78 tooling (tables, twin, exploit search); a gate-network trainer later. | Yes. |
| 5.5 Woodshed | K6, K8 | #13 engine and mailbox, #99 S-DSP model for audio checks, #82. | Yes. |
| 5.6 Lantern Quiz | K2, K4, K6 | A `cards` pipeline, #49 manifest entries, Multitap in the harness; fast model later (#76). | Yes, model-free. |
| 5.7 Low Water Village | K4, K5, K6 | #10, #76, #26, H3 sensitivity receipts. | Yes, as a Notice Board extension. |
| 5.8 Night School | K1, K2, K4, K7, K8 | #77, #80 timing refit, #8. | Yes, the kana deck. |
| 5.9 Fair Copy | K1, K3, K7, K9 | #76; lexicon tables from #77. | Yes, Quill and rhyme only. |
| 5.10 Bindery | K1, K9, K3, K6 | #73, #75, #74, #76, #82, #20, an SRAM size decision. | Partly: outline, backdrops and play mode. |
| 5.11 Night Line | K1, K3 (6 MiB), K4, K5, K6, K7 | #77, #8, #76. | Yes, authored lines with the existing voice units. |
| 5.12 Sealed Storybook | K4, K10 | #25 (ROM prefixes) for the 6 MiB doors; #105 to host the stock model on the big board. | Yes, on the stock board. |
| 5.13 Parlor Sketch | K9, K6 | #73, #75, #74, a recognizer, Mouse and Multitap in the harness. | Partly, with the eight fixed captions. |
| 5.14 Singing Telegram | K7, K6, K1 | #83, #77, #8, #76. | Yes, with an authored verse. |
| 5.15 Copy Desk | K1, K2, K3, K4, K8 | Everything 5.1 and 5.6 build. | After those. |

### 7.3 New host tooling this slate asks for (Rust, under `tools/`)

- `typing-sim`: presses per word for each keyboard design on held-out sentences, with the real predictor.
- `cards`: build fact cards, the retrieval index, the Bloom filter and question templates from permitted sources, with #49 manifest entries.
- `memo`: precompute memo tables and prefix states with the integer reference, and verify each entry against live inference.
- A learner reference and replay check for K8 (training parity), and the abstract twins the decision roadmap already calls for.
- A gate-network trainer and compiler to 65816 word operations, after tables and trees stop fitting.
- An audio-RAM pack report for K6 models, alongside the existing sound-pack report.
- `saves export` extensions for letters, notebooks, novels and telegrams, plus the save-to-project path for Bindery.
- Mouse and Multitap input routes in the emulator harness.

## 8. Owner decisions needed

1. **Assistant as a product.** Decided since this study: D25 states the position and names the sealed agent benchmark as the evaluation that gates any claim. As written: PRINCIPLES lists "claims of general conversational competence without a held-out dialogue evaluation" as a non-goal and #6 says "not an assistant", while `docs/models/assistant.md` makes a general assistant the first custom language model. A decision record should state the new position and name the sealed dialogue evaluation that gates any claim.
2. **ExHiROM.** Decided: D24 allows ExHiROM up to 6 MiB. Still open: the weight packing question in 0.1, which a training experiment and #87 must settle ([capacity-math.md](capacity-math.md) section 1).
3. **Mouse and Multitap.** Recommended yes to both as optional inputs: period, common, and a modest addition to the harness.
4. **Keyboards.** Recommended no to the XBAND keyboard and the NTT keypad in the stock track; neither is emulated by both project cores.
5. **Clock chip.** Recommended default is no clock: count sessions and optionally ask the date at boot. Decide whether an S-RTC board (one commercial precedent) may exist as a separately labeled build for the pen pal and tutor.
6. **SRAM above 32 KiB.** Allow 64 KiB (Sound Novel Tsukuru precedent) for Bindery, Morning Ferry and Night School, and 128 KiB (Dezaemon precedent) for Bindery only, or hold everything at 32 KiB.
7. **Overnight play.** Decided since this study: D25 supports slow, ambient and overnight use. As written: accept "leave the console on" as a supported way to play, with the rule that any powered time counts and power-off never loses more than a few minutes of work.
8. **Learning about the owner.** Several carts store the owner's vocabulary and habits in SRAM. Confirm a visible "forget me" control on each and that `saves export` may read these tables. No telemetry is already the rule.
9. **Content policy per cart.** The assistant corpus is unfiltered by topic (D25). Still open: decide the output policy for carts aimed at families (quiz, tutor, creature, telegram): closed vocabularies and curated memo sets are the proposal.
10. **Fact sources.** Confirm Wikidata (CC0) and Open English WordNet (CC BY 4.0) as card sources, restricted to stable relations, with a snapshot date on the credits screen. Separately, extend the Quick Draw approval (today: drawing prior and concept frequency) to training the Parlor Sketch recognizer, or choose the TU Berlin sketch set for it.
11. **Voices.** One house voice or several; and whether any human reference recording for English is wanted. Japanese already has its permitted sources.
12. **Sharing off the console.** Approve QR codes and typed passwords for ghosts, birds, telegrams and story pages, as #69 and #82 already propose for pitches and saves.
13. **One shared setting.** Recommended: every cart lives on the same original coast (Cape Orion, the ferry, Low Water), so characters and letters can cross between carts.
14. **Playtests.** Preference tests need 23 to 37 paired players for 80 percent power [repo]. Decide between a volunteer pool and paid raters.
15. **Mode 7 for custom models.** If #87 confirms the ternary kernel leaves the PPU multiplier alone, amend D3 so custom-model carts may use Mode 7 while computing.
16. **A Good Measure and persistence.** Singing Telegram saves songs; #40 and #43 keep A Good Measure session-only. Confirm the two stay separate products.

## 9. Sources

Period games and hardware:
- https://en.wikipedia.org/wiki/Super_NES_Mouse
- https://gamehistory.org/simcity/ and https://simcity.fandom.com/wiki/SimCity_(SNES)
- https://en.wikipedia.org/wiki/Wonder_Project_J and https://tvtropes.org/pmwiki/pmwiki.php/VideoGame/WonderProjectJ
- https://superfamicom.org/info/rpg-tsukuru-super-dante and https://www.giantbomb.com/rpg-tsukuru-super-dante/3030-42377/
- https://superfamicom.org/info/sound-novel-tsukuru and https://giantbomb.com/wiki/Games/Sound_Novel_Tsukuru
- https://tcrf.net/Kaite_Tsukutte_Asoberu_Dezaemon and https://superfamicom.org/info/dezaemon-kaite-tsukutte-asoberu
- https://en.wikipedia.org/wiki/Otogirisou and https://en.wikipedia.org/wiki/Kamaitachi_no_Yoru
- https://en.wikipedia.org/wiki/Derby_Stallion and https://en.wikipedia.org/wiki/Princess_Maker
- https://en.wikipedia.org/wiki/Satellaview and https://en.wikipedia.org/wiki/Satellaview_games_from_The_Legend_of_Zelda_series
- https://en.wikipedia.org/wiki/EarthBound and https://legendsoflocalization.com/comparisons/earthbound/saturn-valley/
- https://en.wikipedia.org/wiki/Multitap and https://en.wikipedia.org/wiki/Super_Bomberman
- https://en.wikipedia.org/wiki/Super_Scope and https://en.wikipedia.org/wiki/Super_Game_Boy
- https://en.wikipedia.org/wiki/XBAND and https://en.wikipedia.org/wiki/List_of_Super_Nintendo_Entertainment_System_accessories
- https://www.raphnet.net/divers/ntt_data_sfc_controller/index_en.php
- https://emulation.gametechwiki.com/index.php/Super_Nintendo_Entertainment_System_emulators
- https://en.wikipedia.org/wiki/List_of_Super_NES_enhancement_chips and https://snescentral.com/chips.php?chiptype=RTC-4513
- https://github.com/alekmaul/pvsneslib/wiki/SNES-ROM-Header
- https://snesdev.mesen.ca/wiki/index.php?title=DMA_and_HDMA and https://snes.nesdev.org/wiki/Timing
- https://consolemods.org/wiki/Comparison_of_Power_Supplies and https://www.nrdc.org/sites/default/files/consoles.pdf
- https://www.minuszerodegrees.net/5150_5160/rtc_type_examples/5150_5160_rtc_type_examples.htm

Talking to software, creatures and hosts:
- https://cacm.acm.org/article/lives-of-eliza/
- https://en.wikipedia.org/wiki/Racter and https://en.wikipedia.org/wiki/Dr._Sbaitso
- https://en.wikipedia.org/wiki/Little_Computer_People and https://en.wikipedia.org/wiki/Tamagotchi
- https://en.wikipedia.org/wiki/Seaman_(video_game) and https://en.wikipedia.org/wiki/Hey_You,_Pikachu!
- https://en.wikipedia.org/wiki/Animal_Crossing_(video_game) and https://jamchamb.net/projects/animal-crossing-letters
- https://en.wikipedia.org/wiki/Fa%C3%A7ade_(video_game) and https://eis.ucsc.edu/papers/MateasSternTIDSE04.pdf
- https://en.wikipedia.org/wiki/Creatures_(1996_video_game) and https://www.alanzucconi.com/2020/07/27/the-ai-of-creatures/
- https://www.cs.rochester.edu/~brown/242/assts/termprojs/games.pdf (Black and White)
- https://gordonbrander.com/notes/jack-principles/ and https://en.wikipedia.org/wiki/Jellyvision
- https://en.wikipedia.org/wiki/Real_Sound:_Kaze_no_Regret
- https://en.wikipedia.org/wiki/Texas_Instruments_LPC_Speech_Chips
- https://www.historyofinformation.com/detail.php?id=3986 (Daisy Bell)
- https://en.wikipedia.org/wiki/Where_in_the_World_Is_Carmen_Sandiego%3F_(1985_video_game)
- https://www.jackboxgames.com/games/fibbage and https://en.wikipedia.org/wiki/Balderdash
- https://en.wikipedia.org/wiki/Band-in-a-Box , https://en.wikipedia.org/wiki/Miracle_Piano_Teaching_System and https://www.francoispachet.fr/continuator/
- https://en.wikipedia.org/wiki/Leitner_system and https://supermemo.guru/wiki/Algorithm_SM-2

Small models and player modeling:
- https://rclab.de/_media/shannon/mindreader_overview.pdf and https://reference-global.com/2/v2/download/pdf/10.2478/ijasitels-2020-0003
- https://arxiv.org/abs/1804.01508 (Tsetlin machine)
- https://papers.neurips.cc/paper_files/paper/2022/file/0d3496dd0cec77a999c98d35003203ca-Paper-Conference.pdf (logic gate networks)

Text entry:
- https://www.microsoft.com/en-us/research/wp-content/uploads/2016/10/Text-Entry-Using-a-Dual-Joystick-Game-Controller.pdf
- https://faculty.washington.edu/wobbrock/pubs/gi-04.pdf
- https://www.researchgate.net/publication/221474671_TwoStick_Writing_with_a_game_controller
- https://www.yorku.ca/mack/hcimobile02.html
- http://www.inference.org.uk/djw30/papers/uist2000.pdf
- http://www.pitecan.com/papers/HUC99/HUC99.pdf and https://en.wikipedia.org/wiki/T9_(predictive_text)
- https://arxiv.org/abs/1811.03604
- https://www.eecis.udel.edu/~mccoy/publications/2008/trnka08at.pdf

Waiting:
- https://pubsonline.informs.org/doi/10.1287/mnsc.1110.1376 (labor illusion)
- https://arxiv.org/abs/2507.22352 and https://dl.acm.org/doi/abs/10.1145/3472307.3484181 (fillers)
- https://www.gamedeveloper.com/business/2015-the-year-we-get-loading-screen-mini-games-back (loading-screen patent)

Facts not confirmed today and marked in the text: the emulation of the Mouse, Multitap and S-RTC by the project's pinned cores; Maister's 1985 propositions (secondary sources only); Derby Stallion sales; the exact update rule of the Tsetlin machine; any measured speed for a mouse on a soft keyboard.
