# Hardware playtest guide

This guide goes with the playtest kit. One command builds and checks every playable cartridge:

```sh
"$cli" playtest-kit
```

The kit writes numbered images, `MANIFEST.md` and `SHA256SUMS` to `build/playtest/`. Take the manifest with you. It includes the controls for the games in the kit, the feedback form and the board settings. Live editions need `models/stories260K.bin` and `models/tok512.bin`. Without them, or with `--authored-only`, the kit builds the 25 editions that need no external checkpoint. Use `--force` to replace an earlier kit. A failed build or preflight leaves the earlier kit intact. Files are replaced individually, so recheck the kit after an interrupted copy. The kit refuses to delete an unrecognized file.

To check a copy, use the same CLI revision that built it. For the full 42-image kit, omit `--authored-only`. This reads the images without rebuilding them and compares their preflight results and digests with both files. Keep a trusted original of the checksums for comparison. A matching kit alone cannot establish its origin.

```sh
"$cli" playtest-check --out-dir build/playtest --authored-only
"$cli" playtest-check --out-dir build/playtest --authored-only --core /usr/lib/libretro/snes9x_libretro.so
```

With a core, the check also cold-boots each of the 25 checkpoint-free images four times. It uses Start for Postcard Harbor and A Good Measure, X for the first two Pulse Deck editions, Y for Jam and A elsewhere. It compares idle against a button held from reset until field 80, then compares a one-field tap at field 90 with the same tap after that hold and release. The screens at fields 78, 89, 95 and 106 must agree within each pair. Image 25 shifts the release, tap and screen checks 60 fields later for the guitar sample upload. The tap must change at least one later screen. This tests one opening control per image. Later actions, live editions, sound and saves still need their own routes.

Every image is a plain LoROM cartridge. A flash cartridge reads the map mode, ROM speed and battery size from the header. FastROM images need a board and console that run FastROM. The manifest lists the speed and battery size of each image.

The controls below were read from the 65816 input code. Emulator waits come from [the verification guide](verification.md). None has been timed on a console yet.

## Before you start

- **Buttons act on a fresh press.** Holding a button does not repeat it. Comet Dispatch's Y magnifier and TURTLE's walking use held buttons. Ferry Post reads the buttons held at a press after all buttons were released. A button held while the console powers on counts only after it is released and pressed again.
- **Only controller 1 is read.**
- **A left and right pointer pair means the D-pad.** Intermission Club draws a left pointer and a right pointer before its paging and choice prompts for D-pad Left and Right. Notice Board and TURTLE spell out LEFT RIGHT. Intermission's set list also uses the R shoulder button for a reprise.
- **B cancels inference on a fresh press.** If B was already held when the model started, release it and press it again.
- **To start fresh,** close the emulator and move the battery file to a backup location. On a flash cartridge, back up the save before clearing it. If you see OTHER GAME SAVE, [check the cartridge and battery pairing](save-format.md#pair-a-save-with-its-game).

## Feedback form

Copy this for each cartridge. The SHA-256 comes from `MANIFEST.md`.

```text
Image: NN-name.sfc   SHA-256 (first 16): ________________
Console and region:        Flash cartridge and firmware:
Booted to a picture: yes / no      Sound: yes / no / wrong
Played to: (screen or ending reached)
Long waits, timed with a clock (button pressed to first visible output, to finished):
Battery: survived power-off? which screen showed it?
Broken: (what you did, what you expected, what happened)
Confusing: (a word, a button, a screen)
Looks or sounds off on a TV (overscan, colors, flicker, volume):
Would you play it again? What would make it better?
```

## Super Midnight Signal

Images 01 to 05. You keep the night watch at Cape Orion, choose a clue about a transmission and decide what goes in the battery logbook. 01 and 02 are authored. 03 to 05 add the live radio receiver.

**Controls**

| Screen | Buttons |
| --- | --- |
| Title | A or Start takes the watch. Select opens Past Nights. Live editions: Y switches between live and tape. Every boot starts live. |
| Clue | D-pad chooses the voice stamp or the service pulses. A or Start inspects it. B returns to the title. X answers the day watch after at least one night has been filed. |
| Watch log | D-pad chooses FILE A CORRECTION or KEEP THE RAW ENTRY. A or Start files to the battery. B returns to the clue. Tape: X plays the archive. Live: X receives the radio, and X again replaces the line. |
| Receiving (live) | D-pad still moves the filing cursor. A or Start files at once and drops the partial line. B skips the reply, and the legend reads B SKIP. Y plays the lighthouse challenge: press when the beam points low, high, low, high. The mark after LAMP shows bars for each flash, a lit lamp on success, or a cross for a miss. |
| Ending, Past Nights | A, Start or B return to the title. The legend reads A OR B. |

**Try this**

1. Press Select at the title. A new battery shows NO NIGHTS FILED. Press B.
2. Press A, Down and A for the pulses. Press X for the tape, Down, then A. RAW ENTRY KEPT appears.
3. File the voice stamp with a correction. Select at the title shows two rows, newest first.
4. Power off and on. Press Select, then B, then A, then X to hear the day watch call back.
5. Live: on the voice stamp, press X and play the lighthouse challenge until the lamp lights. File after the line finishes. Emulators show " loud noise.".
6. Live: on the pulses, press X at a different point in the sweep. Press B during reception, then X again.
7. Live: power off and on, then press Select. Each night filed after a finished reply shows its LIVE line.

**Battery** 32 KiB: four filings and eight saved broadcasts. **Waits** from X in emulation: first letters in about 10 s (FastROM) or 12 s (SlowROM), the whole line in about 83 s or 99 s.

## Village Notice Board

Images 06 and 07. Read the village postings, follow the kettle and lamp clues and return Mira's kettle.

**Controls:** D-pad Left and Right choose a posting. A or Start reads it. B folds the caption. Live edition: X asks for a rumor and B folds it. The live legend reads LEFT RIGHT, X RUMOR and B FOLD. X on RETURN TO MIRA asks you to pick the kettle or lamp posting.

**Try this**

1. Read LOST KETTLE, EVENING LAMP and RETURN TO MIRA. THE KETTLE IS HOME appears.
2. Live: press X before reading Mira. READ MIRA AND A CLUE FIRST appears.
3. Live: read Mira and a clue, keep that clue selected and press X. Wait for the rumor, then try B on another.

**Battery** none. **Waits** about 95 to 105 s for a rumor.

## The Ferry Chest

Images 08 and 09. Three exhibits came from the quay. Find the one that matches the ledger: a gull mark and two cuts.

| Screen | Buttons |
| --- | --- |
| Hall | D-pad Left and Right choose an exhibit, also while INSPECT YOUR CHOICE FIRST shows. A inspects. Y claims it. Select opens the case file once one exists. |
| Plate | D-pad opens the turntable. X gives the curator note. Live: X asks the live curator and L gives the authored note. Y claims. B returns to the hall. |
| Turntable | D-pad rotates through five angles. A recenters. B returns to the plate. |
| Case closed | Start opens a new case. Select opens the case file. A and B do nothing, and the legend lists only Start and Select. |
| Curator thinking (live) | B cancels. |

**Try this:** inspect all three exhibits and rotate each one. Claim a wrong exhibit, then the right one. Power off and on, then press Select in the hall. Live: ask the curator about the right exhibit after inspecting a matching pair.

**Battery** 2 KiB: the solved case and, live, the curator's words. **Waits** not yet published for the live curator.

## Super Comet Dispatch

Images 10 and 11. Guide three comets home on a Mode 7 orbital chart.

**Controls:** hold Y to magnify the lanes. The heading, status and legend rows stay full size. Select switches between the three-contact Night Watch warm-up and the three-wave Convoy Shift (two competing convoys per wave with advance forecast chevrons). A launches. In flight, Up and Down move the beacon one lane, and A redirects while the comet is amber and the ready diamond beside the beacon is lit. On the results card A starts a new shift; in Convoy Shift R immediately retries the same frozen patterns. Live: X tunes the radio and B stops it. The listening card keeps the title and the number saved on screen.

**Try this:** redirect too early, then on time. Put one comet on the wrong lane. Press Select for Convoy Shift, try a safe single rescue versus a risky double, watch the next-orbit lane drift after a miss, and press R to retry the same pattern immediately. Fly a perfect shift and a shift with misses, and on the live edition press X after each.

**Battery** none. **Waits** about 35 to 44 s for the live radio. The amber window is about 0.4 s. Note whether it feels fair on a console.

## Super TURTLE

Images 12 and 13. Walk a turtle around a pond, keep a four-page battery journal and dive under the willow log.

| Screen | Buttons |
| --- | --- |
| Bank | Hold D-pad Left or Right for a weighted 1-pixel stride (hold R once familiar for a brisker pace). Near either end, hold Up for the reed path or Down for the clover path. A listens directionally and takes a note (pausing calmly at the reeds spots the kingfisher; rushing past flushes it to the willow with a blue feather trail; listening quietly at the willow settles it). B discards the note. With no note, B says nothing was lost. Start alone keeps the note, rests and changes the season. Select opens the journal at page one. R or Select goes older, L goes newer. The four pages wrap. X dives at the east end, after the call ends and with the D-pad released. Elsewhere, or during the call, the bottom row says why. Live: Y asks for a thought. |
| Underwater | B surfaces. A surfaces with an east note. Y opens the close view, where Left and Right drift. |
| Thought (live) | You can keep walking. B, Start, Select or A interrupt it, and so does walking away from the log. |

**Try this:** walk the reed path to the log, listen, dive and rest. Walk the clover path on the next visit. Page the journal, power off and check that the journal and season are kept. Live: keep one route, note the other at the log, then press Y and wander.

**Battery** 2 KiB. OTHER GAME SAVE leaves the note unsaved. Use a separate file for [TURTLE](turtle.md). **Waits** not yet published for the live thought. Please time one.

## Intermission Club

Images 14 to 16. You are the emcee in two rooms. Land the callback that this audience actually heard.

| Screen | Buttons |
| --- | --- |
| Any stage | Select switches rooms and wipes the current set. B folds back to the premise. X opens the set list. |
| Premise | D-pad Left and Right change the premise. A opens the set. |
| Setup | Wait for the pause, then A delivers the tag. Live: Y asks the model instead. |
| Tag | Pointers mark the callback menu. No callback is chosen at first, and A waits for one. D-pad Right picks the first callback and Left the second. Either then switches. A lands it after the pause. |
| Ending | Start files the set once. A starts a new set. |
| Set list | The top row names the room and the page, such as SET TWO OF THREE. D-pad Right turns to the next page and Left to the previous one. Both wrap. With one page or none, only B is offered. B returns. Live: the R shoulder button reprises a stored tag. |
| Live wait | A tips your hat. B uses the house tag. Select changes room. On image 16 the WORDS meter gains a diamond for each finished piece. |

**Try this:** land the right and the wrong callback and file both. Press A during the pause. Switch to the cabaret with Select. Power off and check both rooms' set lists. Live: ask with Y, then reprise a filed tag with R after a power cycle.

**Battery** 2 KiB with a set list per room. **Waits** about 74 to 84 s. After about 136 s the house tag takes over. Image 16 spends more time on a five-piece tag.

## The Vanishing Act

Images 17 to 19 have three volunteers: learned, attentive and distracted. Cue the volunteer, then swap the prop while they look away.

**Controls:** D-pad Left and Right move your hand and its silk marker over that table. A raises a silent silk on your side. Y rings a brief decaying handbell with a matching visual bell marker. B swaps the prop. Watch the volunteer's head, brow and pupils turn before swapping. On a caught swap, an arrow holds the sightline from the volunteer's eyes to the caught table; press L to undo only that caught move (once per catch) or cue again. Press a direction and an action together to move first and act on the new side. Select starts a new show and silences any active tone. The curtain call shows this show's result and the saved best show. Press A to revisit the trick with the most catches. Ties go to the later trick. On a trick with a catch, tap X to compare the last missed swap with the reveal. Watch the eyes and read which side you tried. Tap X again to go back. A steps through the three reveals, B returns to the scores and Select starts over.

**Try this:** complete Act 1 silently using only A (silk) and B (swap). Cue the side you are swapping to see the held sightline, press L to undo that catch, then cue the other side and swap. Finish three acts, then compare the same cues on the other two neutral-label volunteers without knowing which is which.

**Battery** 8 KiB: the best catch count per volunteer, shown on the curtain call. **Waits** none.

<a id="picture-letters"></a>

## Postcard Harbor

This game was previously called Picture Letters. The kit keeps the original filenames for images 20 and 21 so existing batteries stay paired with the right edition.

Images 20 and 21. A small image model on the console draws a four-ink print from your caption.

| Screen | Buttons |
| --- | --- |
| Print | Start edits the caption. X saves a postcard, and the top line says POSTCARD SAVED. When full, release X and press X again to replace the oldest card, or B to cancel. X on the newest saved print says ALREADY SAVED and files nothing. Y opens the gallery, or says GALLERY EMPTY. Image 21: A shows the print on the turntable. |
| Editor | D-pad Left and Right choose a letter. A adds it. B deletes. Select clears. Start prints. Start or B on an empty caption shows THE CAPTION IS EMPTY. |
| Gallery | The caption is on top, and the bottom line reads, for example, TWO OF THREE. R shows older cards and L newer ones. B leaves. Image 21: A shows the card on the turntable. |
| Turntable | D-pad Left and Right rotate. B returns. Start edits that card's caption. |

**Try this:** print `A BELL AT DAWN`, then `A BELL AT DUSK`. Print `A SAILBOAT AND A PINE TREE AT DUSK`, then swap the two subjects. Save four postcards, power off and open the gallery.

To copy the gallery to a computer, run `"$cli" save export picture.srm postcards`. Share a single card from the new directory. Keep `gallery.t4s` private. Restore it with `"$cli" save import postcards/gallery.t4s restored.srm`.

**Battery** 2 KiB: the three newest postcards. **Waits** none. All text starts two tiles in from the left edge. Check whether the top or bottom line is cut off on your TV. The gallery shows up to 28 letters of a long caption.

## Super Pulse Deck

Images 22 and 23. Night Ferry loops on a four-voice groovebox. Changes land on the next downbeat.

Image 40 adds Jam. Tap Down, Y and Up to play low, middle and high. Rest for a bar to hear the Pilot play your rhythm back with a different tune. Press R during a reply to keep it for the next bar, play over it, then press B to clear. The two rows show note height. The R lamp lights when the loop starts.

**Keep a reply** Press Select during a call or reply. To replace an existing melody, release Select and press it again at REPLACE. B cancels the question without clearing the loop. The SAVED light turns amber, then green after a complete nonempty Pilot bar. Power off, reopen image 40 and press L. Wait for the R light and play over the saved melody. B clears the live loop while keeping the saved part.

**Try this in Jam** Play a short rhythm twice with different pitches. Can you recognize each answer by ear? Try catching an answer after its last note. Record whether you wanted to keep playing and which button you reached for first.

**Controls:** X pins or unpins the bass. A queues the answer and B the original. D-pad Left queues House and Right queues Break. Start restarts at bar one on the next downbeat. The lamps show QUEUED, ANSWER, HOUSE, BREAK and PIN. QUEUED also stays lit from Start until bar one sounds.

**Try this:** pin the bass, queue the answer, then cancel it with B before the downbeat. Switch grooves. Press Start and watch QUEUED until the downbeat. Image 23 reads GLASS ECHO under the title: listen for the glass echo on the right.

**Battery** 2 KiB for image 40, none for 22 and 23. **Waits** none.

## Afterimage Sessions

Image 24. A plays Early Return. B holds the kick for two more bars. Y plays [Glass Ferry](audio/glass-ferry.wav). Hold L for keys, R for rhythm or both for bass. Release both to hear the full mix. Start replays the take. X stops.

**Try this** Press Select to start at the break with the take hidden. Listen for the kick under the high melody. When the question appears, choose A for early or B for late. Start repeats the question. Select after the reveal gives you another round. Light three lamps in a row to win. [Listening guide](afterimage-sessions.md)

**Battery** 2 KiB. Tap Up after the entire take has played. Tap Up again to confirm replacement if prompted. Down plays the saved mix with your solo choices. Start returns to playing live. [Export a mix or MIDI](save-format.md#afterimage-sessions).

**Waits** none. The cartridge is silent until the first press.

## A Good Measure

Image 25. A guitarist writes a song in his notebook, then plays it for the neighbors in the backyard with the words on screen. Image 26 is the earlier cadence cartridge with a learned bass answer.

**Controls:** image 25 plays by itself. Press R to toggle cozy mode (COZY OFF asks READY FOR THE CONCERT? and waits for A). X opens the idea card: Left and Right choose a word, A hands it over, B closes it, and Y switches to humming. When humming, Down, Left, Up and Right hum four notes, up to eight, and A hands the lick over. In the notebook, Select opens the songbook: Select steps through the last four songs, A plays one outside and X plays a studio tape. Press B to stop the tape or close the book. Start rests or wakes outside the tape deck. Image 26, after a take with the notebook open: Y chooses FITTED, CONTOUR RULE or AUTHORED, Left leaves space and Right answers.

**Try this:** image 25: watch one whole song without touching the pad. Toggle R to test cozy mode off, then hand him the word STARS, and later hum a lick that climbs. Does each song sound like a guitar song? Do the words fit the tune? Image 26: audition all three bass choices.

**Battery** none on the default volatile ROM (an opt-in `T4S Slot v1` 2-slot favorites harness is verified separately in `song-writer-check`, #198). **Waits** about 30 s of notebook pages before each song. Each song lasts 2 to 3 minutes.

## Super story terminal

Watch [Rune](rune.md) open his book when you submit a prompt. He swaps book and quill as the marks on row 17 advance. Press B to keep the draft or wait for the first piece to take over the screen.

Images 27 to 29 and 42. Start with image 42, Rune's Desk. Press R once to choose OWL, Y to copy it, then press L and R together to choose Dialogue. Press Start. The line above the reply shows the exact opening supplied to the model. Cycle the same chord for Night and Free. Image 29 has the same controls and room for a longer reply.

| Screen | Buttons |
| --- | --- |
| Editor | D-pad moves on the keyboard. A gold arrow marks the selected key. A types, Select inserts a space, B erases. L and R browse FOG, OWL and KEY, and Y copies one. X cycles GREEDY and TOP TWO at temperatures HALF, ONE and TWO. Start runs. |
| Writing | The short editions show B STOPS AND KEEPS THE DRAFT. Rune's Desk shows the topic and opening. One arrow appears on row 17 as each prompt position is read, before the first piece. B stops and returns to the draft with the decoding choice and the note STOPPED  DRAFT KEPT. |
| Transcript | The page keeps mixed case, commas, periods, apostrophes, quotes, hyphens, question marks and exclamation marks. Other symbols print as a question mark. FULL appears beside the context gauge when every position of the cartridge is used: eleven on images 27 and 28, 47 on image 42 and 256 on image 29. B returns to the editor. Y opens the cache inspector, and B returns. |

**Try this:** copy FOG and run it greedy. Watch the arrows while the prompt is read. Open the inspector. Choose TEMP TWO, press B partway, then run it again to the end. Type your own eight cells.

**Battery** none. **Waits** about 89 s (FastROM) to 107 s (SlowROM) before the first piece of a ten-ID prompt. Image 29 holds 256 positions. Filling the whole context takes over an hour.

## Action Desk and Station Shift

Images 30 and 31. Type a two- or three-letter order and the model proposes one of five legal actions.

**Controls:** the editor works as on the terminal, with three letters. Start runs an order of two or three letters. A shorter draft shows ORDER NEEDS TWO LETTERS and stays in the editor. While the model scores, an arrow sweeps across the row under the goal. B returns to the draft. On the proposal, CLEAR CHOICE means the first word decided it and CLOSE CALL means every phrase was scored. A accepts and shows the station's REPLY. X asks for one follow-up and the screen shows SCORING until the next proposal. Image 31: the editor names the open order, D-pad Left and Right overrule the action and A files it. After a filing, or for a draft that is not the open order, the panel names the reason instead of a proposal.

**Try this:** press Start on an empty draft. Run AS, accept, then ask for the follow-up. Run AQ and cancel it once. Image 31: overrule a wrong proposal, file both orders, and finish the shift. Then press B and Start once more.

**Battery** none. **Waits** about 33 s for AS and about 4 minutes for AQ.

## Ferry Post

Images 32 and 33. Carry a mail bag across the harbor while the model writes the radio chatter. A battery route card lets you power off at sea.

**Controls:** A takes the bag and files the correction. Start sails on and resumes from the desk. B at sea cancels to the desk. At the dock, A delivers to the East Pier and X tries the closed West Pier. Image 33 adds a choice of radio piece: A keeps the sample and X sends the alternative. Each piece is shown in quotes on its own row, so a leading space stays visible. A piece that is only a space reads SPACE.

**What you see:** at sea, dots after RECEIVING HARBOR RADIO step about four times a second while the model works. The dock prints the whole radio copy, wrapped at word breaks over up to four rows. After delivery the screen says VOYAGE COMPLETE and SAFE TO POWER OFF. Press Start on the receipt for The Last Waltz. Later boots show the same receipt with Start available again.

**Try this:** file the correction and power off at SAFE TO POWER OFF. Resume and cancel once at sea. Try the West Pier, then deliver east. Power off and check the receipt. Erase the save to repeat the mail run.

**Battery** 2 KiB. **Waits** about 57 s to reach the dock, or about 3.5 minutes on image 33.

## Voice Workshop

Image 34. Type a short phrase and the field recorder speaks the sounds it knows: M, AH, OO, P and S. The plate under the portrait lists the letters that make them: M, A, P, S, and U or OO.

**Controls:** D-pad Left and Right step through letters, and Up and Down jump five. A adds a letter, Y erases one and Start clears. X speaks and B stops.

**What you see:** PICK shows the selected letter, with the status beside it: READY, SPEAKING, UNKNOWN LETTER when the text has a letter it cannot say (it rests there instead), or TEXT FULL at the 20-letter limit. The typed text is on the bottom row.

**Try this:** speak SOUP. Stop it partway. Type `SOUP MOO`. Type a letter it cannot say.

**Battery** none. **Waits** none.

## Signal Voice

Image 35. A portrait speaks two syllable orders from three shared sound units, and its mouth follows the audio processor.

**Controls:** A plays one order, X the other, and B stops. The screen shows CAPE ORION, FIELD RECORDER and the legend "A MA MOO X MOO MA" and "B STOP".

**Try this:** compare A and X, then stop one during the first vowel. Watch whether the mouth closes when the sound stops.

**Battery** none. **Waits** none.

## Kana listening

Image 36 plays ASA, SAMA and MAMA with two timing policies. This kit builds the fixture edition, whose durations exist for regression tests. Under the December 2026 Japanese data rules (#80), JSUT/JVS/JSSS/ReazonSpeech are retired and rejected fail-closed; new timing fits use permitted sources (Kokoro Speech Dataset, Common Voice JA CC0, ITA Unlicense, or owned fixtures) verified by `speech-ja-check`.

**Controls:** D-pad Left and Right choose the reading. A plays per-phone timing, X plays phrase-edge timing and B stops.

**What you see:** the kana and caption of the selected reading, and a status of PLAYING PHONE ONLY or PLAYING PHRASE EDGE while the reading sounds. It returns to READY when the reading ends or B stops it.

**Battery** none. **Waits** none.

## Station sound diagnostic

Image 37. A native SPC700 stereo check. The screen lists the three controls and a gold status row: TONE OFF, TONE LOW or TONE HIGH. If the sound chip never answers, the status reads NO SOUND CHIP REPLY.

**Controls:** A plays a low tone, X a higher tone and B mutes.

**Battery** none. **Waits** none.

## Scene Composer

Image 38. A menu of eight captions. The cartridge plays a short painting show hosted by Wren, an original painter. Wren first talks the plan over a pencil sketch on bare canvas: the light, where the eye should land and the planned boxes for each subject. The solver fills both layers out of sight while Wren talks. Then Wren washes the sky in two broad strokes, lays in the distance and sweeps the water or floor band by band, carries each subject to its spot with a line about why it goes there, adds the small details, steps back for the critic, repaints whatever the critic changes while talking it through, and signs the corner. A timer counts seconds and tenths. The final panel shows the step count, the fixes kept, the TOTAL time and the score.

**Controls:** Up and Down choose a caption and A or Start builds it. After the final panel, B or Start returns to the menu.

In the optional [finishes build](games.md#scene-composer), release A after choosing a caption. When TOTAL stops, tap A to darken the paint. Hold it and check that the picture stays put. Tap again for a reflection on coast scenes or the original picture elsewhere. The lettering, signature, subjects and score should stay unchanged. Return to the menu with B and check that a new picture starts with the original colours.

**What to check:** each caption gives the same picture, score and step count every time. The painter never jumps, and narration stays inside the panel. The timer stops at TOTAL.

**Battery** none. **Waits** about 27 to 52 seconds per caption.

## The Last Waltz

Image 39 opens at the lanterns. Images 32 and 33 reach the same pier with Start on the delivery receipt. There is one seat on the boat to the ball. Nell brought bells. Bo brought a suitcase.

**Controls** Press A to talk to Nell or X to talk to Bo. Start gives that musician the seat. B steps back. At the end, Start plays another crossing.

**Try this** Hear both musicians out before choosing. Y starts the call. Watch the letters or listen to the two pitches. When YOUR TURN appears, answer with A for high and X for low at your own pace. Y retries a missed phrase. B returns to the pier. Try talking to Bo first next time.

**Moon Post** Press Select on the pier. Rain has washed the names off three parcels. A, X and Y choose a parcel, then a recipient. A wrong address costs nothing. Use B to step back. At the lock, Y plays three notes and shows each button. Echo them at your own pace with A and X. A dot marks each correct note. Y repeats the tune after a miss.

The bag shows the initial of each animal that signed. Select a stamped parcel to see the signature again. Return to the bag with B after all three deliveries for a tap dance. Y plays it again and B returns to the bag. Try following the six pairs of shoes without sound.

**Battery** The three stamp spaces remember the endings. Only a completed ending adds a stamp. Moon Post adds three independent delivery marks. Both stories leave the mail receipt on file.

**Listening test** After a first run, ask who got the seat and why. Could the player find another outcome without a hint? Did they choose to play again? Record the point where they got stuck or wanted to hear more.

## Night Bus

Image 41. A plays Salt Air (house), B plays Slipstream (drum and bass), Y plays Blue Hour (swing). Tap the same button to restart. X stops. Each track loops after sixteen bars.

Tap Up for one bar without drums, Down for a rising snare build or Right for a [fill unique to the track](night-bus.md#trade-a-bar-with-the-drummer). Use one direction at a time. NEXT shows the cue until the next bar line. Tap again to undo it. Try the [four-bar break](night-bus.md#play-a-four-bar-break) and then try it by hand.

Hold L to cut new drum hits. Let go just before the next downbeat. Hold R to roll the snare, then release it to return to the written part. L wins if both are down. Try a roll in the last bar of the break, then bring the kick back yourself. The top lights show hits, the lower row counts bars.

**Battery** none. **Waits** a short sample upload on power-up.

## Parlor Sketch

Image 43 (4 MiB FastROM HiROM; add `--exhirom` for 6 MiB ExHiROM, D24). A drawing-room guessing game where the console reveals Scene Composer pictures through hardware MOSAIC (`$2106`) stages, plus Wren's Fix It repair round.

**Controls:** Up and Down choose among six captions, A buzzes in early for more points, and X switches to Fix It mode.

**Battery** 32 KiB SRAM (best score and skill byte). **Waits** none.

## Woodshed

Image 44 (4 MiB FastROM HiROM; `--exhirom` optional). A 12-bar blues in F trio living inside the SPC700's 64 KiB audio RAM (`2 KiB` resident Markov model, `999 B` BRR samples, stereo echo).

**Controls:** Up and Down step tempo (`96/120/144/160 BPM`), A cues a drum fill, L toggles stop-time/trading fours, Select switches MODEL ON/OFF, X/Y/B play live vibraphone solo voices, and Start restarts cleanly at bar 1.

**Battery** none. **Waits** a short SPC700 bank upload at power-up.

## Singing Telegram

Image 45 (4 MiB FastROM HiROM; `--exhirom` optional). Pick an occasion and let the 65816 draft a 4-line verse while the SPC700 vamps, then sing it syllable-by-syllable with Option A formant synthesis and karaoke highlight.

**Controls:** Up and Down choose the occasion, A drafts and sings, B cancels mid-line, and X replays the finished telegram.

**Battery** none. **Waits** none.

## Jackdaw

Image 46 (4 MiB FastROM HiROM; `--exhirom` optional). A praise-taught bird powered by a multiplication-free 16-clause Tsetlin learner that updates live in battery SRAM and shows its readable clauses on screen.

**Controls:** Left and Right browse shiny/drab trinkets, A offers and praises, Y withholds praise, L opens the readable thought viewer, X checks the second lesson, and Start resets to a verified clean slate.

**Battery** 32 KiB two-copy SRAM. **Waits** none.

## Riposte

Image 47 (4 MiB FastROM HiROM; `--exhirom` optional). A fencing salle comparing an authored rival with an adaptive 8-state rival that reads your habits inside the bout while showing visible stance tells.

**Controls:** Left (feint), Up (parry), Right (lunge), A confirms the bout action, Select toggles Authored vs Adaptive rival, and Start starts a rematch after a bout ends.

**Battery** none. **Waits** none.

## Super Agent Studio

Image 48 (32 KiB SlowROM LoROM). A four-tab pad instrument (`SCENE`, `SKILLS`, `CONTEXT`, `BENCH`) hosting the closed Wave 17B tool kernels, wire codec v2, and Wave 1 benchmark summary.

**Controls:** L and R switch tabs, Up and Down select items, A runs the selected kernel/tool trace, and B cancels.

**Battery** none. **Waits** none.

## Lantern Quiz

Image 49 (4 MiB FastROM HiROM; `--exhirom` optional). A zero-stall trivia host refereed by 16 shared ROM fact cards (`#146`) with an interactive Fact-Card Challenge check.

**Controls:** Up and Down highlight an answer, A submits, L opens the Fact-Card Challenge view, and Start begins a rematch when the round ends.

**Battery** none. **Waits** none.

## Copy Desk

Image 50 (4 MiB FastROM HiROM; `--exhirom` optional). Fact-check 20 wire items against shared `#146` ROM fact cards: spot plausible false numbers before they go to print.

**Controls:** A approves (`PRINT`), B spikes (`KILL`), X inspects the Clippings File card, and Start opens a fresh edition after the shift ends.

**Battery** none. **Waits** none.

## Harbor Almanac

Image 51 (4 MiB FastROM HiROM; `--exhirom` optional). Three-thread assistant desk (Rune, Mara, Rune #2) combining Quill next-word chips, verified closed tools, ROM fact cards, and battery tray notes.

**Controls:** L and R switch threads, D-pad and A type or accept chips, X runs tool/card lookup, Start submits, and B cancels safely.

**Battery** 32 KiB SRAM. **Waits** none in authored/tool mode.

## Super Midnight Desk

Image 52 (32 KiB SlowROM LoROM + 8 KiB SRAM). Original-character 256-position conversation desk with isolated contact threads, explicit forgetting, and cold-boot SRAM recall.

**Controls:** L and R switch contacts, D-pad and A select prompts, Start logs the turn, and B resets the active draft.

**Battery** 8 KiB SRAM. **Waits** none.

## Morning Ferry

Image 53. Choose one of three correspondents with Up and Down. Left and Right switch between Milo and the east pier. Press A to open one of six letters. Try asking two people about the pier. The botanist has noticed something between the planks.

Select enters the relay test. Start advances a checkpoint, A runs automatically, B pauses and L undoes up to four steps while the console stays on. The test writes 120 deterministic IDs in groups of 16 with a final group of eight. It does not compose the letters. Power off between groups and compare the resumed count.

**Battery** 32 KiB two-copy SRAM. The kit includes the 4 MiB HiROM build. Build separately with `--exhirom` for 6 MiB.

## Night School

Image 54 (4 MiB FastROM HiROM; `--exhirom` optional). A 16-card Kana spaced-repetition tutor using Leitner boxes in two-copy battery SRAM with zero-leak hints and clean learner reset.

**Controls:** Up and Down choose an answer, A checks it, X opens the card hint, and Start resets the learner journal.

**Battery** 32 KiB two-copy SRAM. **Waits** none.

## Fair Copy

Image 55 (4 MiB FastROM HiROM; `--exhirom` optional). A pad-only poetry and prose desk with opt-in ROM rhyme chips (never auto-inserted), explicit before/after diff rewrites, and CRC-16 battery SRAM export.

**Controls:** D-pad and A select words or chips, L previews a rewrite diff (A accepts, B cancels), and Start commits to battery SRAM.

**Battery** 32 KiB SRAM. **Waits** none.

## Night Line

Image 56 (4 MiB FastROM HiROM; `--exhirom` optional). A late-night telephone drama where dialing `100` (Speaking Clock), `204` (Harbor Baker), or `999` (Operator) plays Option A formant speech with speaker isolation and SRAM redial.

**Controls:** D-pad and A dial digits, B hangs up immediately with audio mute, X redials the saved number after cold boot, and Select toggles captions-only mute.

**Battery** 32 KiB SRAM. **Waits** none.

## The Sealed Storybook

Image 57 (4 MiB FastROM HiROM; `--exhirom` optional). Four ROM-memoized stories where you can read instantly or open Proof View to watch the 65816 recompute all 16 tokens live and stamp a `WAX SEAL` in battery SRAM.

**Controls:** Left and Right choose a book, A turns pages (or runs live recomputation in Proof View), Y toggles Proof View, and B steps back.

**Battery** 32 KiB two-copy SRAM. **Waits** none.

## Signal Watch

Image 58 (32 KiB SlowROM LoROM + 8 KiB SRAM). Standalone harbor weather watch built as the second `#20` Game Maker genre, using the shared Wait Companion (`#97`).

**Controls:** Up and Down inspect barometer/buoy/radio clues, A records a clue or files `HOLD CLEAR` / `SOUND WARNING`, X requests a live forecast, and B cancels cleanly.

**Battery** 8 KiB SRAM. **Waits** none.

## The Bell Below

Image 59 (32 KiB SlowROM LoROM + 8 KiB SRAM). A Mode 1 layered-town mystery with pad keyboard, fast verb/object strip, SPC700 return-visit bell motifs, and a bounded 65816 witness-juxtaposition classifier with authored fallback.

**Controls:** L and R switch focus between Scene, Command Line, and Notebook; D-pad and A type or select discovered words; Select toggles MODEL ON/OFF; B mutes the bell motif.

**Battery** 8 KiB SRAM (cold-boot return visits alter both the town sky and the bell motif). **Waits** none.

## Idea Machine

Image 60 (32 KiB SlowROM LoROM + 8 KiB `T4S Slot v1` SRAM). Generates, critiques, and revises buildable game pitches on the 65816, saves `IdeaPitch` records to `T4S Slot v1` SRAM, and draws a `21x21` RGB hand-off matrix (`IP1-...`) that feeds `game-maker new --from-idea`.

**Controls:** A runs `PLAN -> CRITIQUE -> REVISE`, B cancels mid-round cleanly, Y browses pitches, and X saves/shows the hand-off matrix.

**Battery** 8 KiB `T4S Slot v1` SRAM. **Waits** none.

## Low Water

Image 62. From the tide gate, use Left or Right to walk to the bakery, dock, seed beds and inn. Let the camera settle between steps. Hear both sides before deciding. At the gate A opens the lock for the ferry and B closes it for the garden. X confirms the proposal. Y cancels it without writing. After winter, Start proposes a new year. Confirm with X only if you want to replace the old log.

Try saving the beds in spring and floating the ferry in summer. Reboot and walk east twice. The landlady remembers spring even though the ferryman is playing tonight. Look for the salt on the seed beds. The story and rumors are authored. The current build is silent.

**Battery** 2 KiB. The current year is saved automatically after each confirmed choice. Use `build --target low-water` for a standalone 32 KiB LoROM.


## Bindery

Image 61 (4 MiB FastROM HiROM; `--exhirom` optional for 6 MiB ExHiROM, D24). Build a 5-scene branching sound novel on the console with `#73` planner backdrops, Quill text, a native Proof Checker, Play Mode, two-copy `BN01` battery SRAM, and PC export into `game-maker new --from-save`.

**Controls:** L and R switch Outline, Proof Check, and Play Mode; D-pad and A edit scene captions, backdrops, flags, and exits; Start binds to battery SRAM.

**Battery** 32 KiB two-copy SRAM. **Waits** none.

## Offline learner receipt

This optional diagnostic sits outside the numbered game kit. It uses the same
32 KiB SlowROM LoROM as `learners-check` and needs no model files. Use a new
filename, record the source revision and keep the printed ROM SHA-256.

```sh
"$cli" learner-receipt --build lessons.sfc
```

Use a fresh 8 KiB battery save for the bench. Boot without holding Select
(which requests a reset of the learned state), leave the controller alone,
and follow the flash cartridge's instructions for flushing its battery save
before copying it. Keep the original. With the same source and toolchain,
check the ROM you actually used alongside a raw copy of the battery file.

```sh
"$cli" learner-receipt --rom lessons.sfc --sram lessons.srm
```

The verifier rebuilds the bench locally and requires byte equality before
reading the save. It checks the first 264 bytes against the Rust lesson replay.
These include all 256 automata, the final LFSR, 200 observations (including
nine neutral ones), the state CRC and the TM marker. The remaining unused
space contributes only to the reported save digest. A header, padding beyond
8 KiB or a partial save fails. Both emulator checks use this receipt check too.

Record both hashes, console model, region, flash cartridge, firmware and save
procedure alongside the output. A matching file cannot prove where or when
it ran. The record contains no build ID, timing or intermediate action trace.
Do not submit unrelated saves or treat a match alone as a hardware result.

## Offline Midnight Signal receipt

Use a fresh 32 KiB save, initialized to all zero or all FF. Build the stock
live edition with the locally verified model and tokenizer as described in
[Midnight Signal](midnight-signal.md). With the voice stamp or service pulses
selected, press X, let the live reply finish, then press A to file it. Check
Past Nights and leave this as the newest filing. Follow the flash cartridge's
save procedure and keep the original save safe.

```sh
"$cli" midnight-receipt --rom build/midnight-live.sfc --sram copy.srm
```

Append `--language ja` for Japanese and then `--fastrom` for FastROM as
applicable. Point `--rom` at the actual unheadered image. Use the same source
revision and toolchain. The checker rebuilds the requested edition and requires
byte equality before reading the raw save. It needs neither an emulator nor a
network connection.

The check requires one fresh filing or two consistent journal slots. It checks
the newest filing against the broadcast ring, including its generation, clue,
ending, format, CRC, initial seed and all eight token IDs. It replays the fixed
prompt with the stock integer reference. The voice stamp uses greedy sampling.
The service pulses use the stored tuning seed and the two highest scores.
The displayed caption can hide differences between token sequences.

A missing or partial broadcast fails even if an older entry is readable.
A torn log may still be playable. Use the original backup for recovery.
Keep both hashes, generation, filing, seed and IDs with the setup notes.
Filing values 0 and 2 are the voice stamp, 1 and 3 are pulses, and 2 or 3
means the original was kept. The receipt proves agreement with a reference.
It cannot establish when or where the save was written.

## Offline console kernel and timing receipt

This optional model-free diagnostic (`src/bench_console_receipt.s`) sits outside
the numbered game kit and needs no checkpoint or weight files. It is a 32 KiB
SlowROM LoROM (`$20`) with 8 KiB battery SRAM (`$70:0000..$70:1FFF`) that
exercises five deterministic 65816 kernels (CRC-16, 256-step LFSR-16, 32-pair
PPU Mode-7 multiplier `$211B`/`$211C` MAC under D3 latch rules, 5A22 hardware
multiplier/divider `$4202`-`$4206` with errata-safe waits, and a 16-lane
bit-sliced logic-gate network), latches `SLHV`/`OPVCT` scanlines around the
suite, and writes a 64-byte `T4SR` v1 receipt to `$70:0000..$70:003F` with its
payload CRC-16 committed strictly before the final `"DONE"` marker.

```sh
"$cli" console-receipt --build console-receipt.sfc
```

Use a fresh 8 KiB battery save. Boot the image, wait for the flash cartridge
autosave to settle (or press Reset so the firmware flushes SRAM to SD), copy the
raw `.srm` file off the SD card, and verify the exact ROM you booted alongside
the raw `.srm` copy:

```sh
"$cli" console-receipt --rom console-receipt.sfc --sram console-receipt.srm
```

The verifier rebuilds the ROM locally and requires byte-for-byte equality before
reading the 8,192-byte save. It enforces three receipt classes:

- **CPU-domain exact (`K0`..`K4`, ROM tag, live header checksum/complement):**
  must match the Rust integer reference bit-for-bit.
- **CPU-domain timing (`hv_start`, `hv_end`, `scanlines`, `nmi_fields`):**
  checked for 262-line wrap consistency and compared against a tolerance band
  rather than single-cycle equality across hardware revisions.
- **SPC-domain timing (`spc_ticks`):** tolerance-band only (`0` when SPC is
  inactive); the audio SHA-256 manifest remains emulator-only.

Record both SHA-256 digests, console model, board/CPU revision, region, flash
cartridge, firmware, and save flush procedure alongside the output. A matching
`.srm` proves agreement with the reference; it does not by itself prove where
or when the save was written.
