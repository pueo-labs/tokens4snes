//! Controller-only contacts. Typed commands and arithmetic stay outside
//! the learned text classifier. A predicted label never authorizes a write.
use super::{key_at, script};
use crate::{chat_font, emu, flag_path, rombuild, sfc};
use std::path::Path;

#[path = "chat_cast_art.rs"]
mod art;
#[path = "chat_cast_data.rs"]
mod data;
#[path = "chat_cast_pixels.rs"]
mod pixels;
pub(crate) use pixels::recorded_mara;

const NUMBERS: [&str; 9] = [
    "ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX", "SEVEN", "EIGHT", "NINE",
];

pub(in crate::projection) fn tiles(text: &str) -> Result<[u8; 30], String> {
    if text.len() > 30
        || !text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b" ,.!':?".contains(&b))
    {
        return Err(format!("invalid cast line {text:?}"));
    }
    let mut line = [0; 30];
    for (p, c) in line.iter_mut().zip(text.chars()) {
        *p = chat_font::tile(c);
    }
    Ok(line)
}

fn commands() -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let mut rule = |code: u8, text: &str| -> Result<(), String> {
        data.extend([code, text.len() as u8]);
        data.extend(tiles(text)?);
        Ok(())
    };
    for (i, word) in NUMBERS.iter().enumerate() {
        for prefix in ["PIER ", "THE BOAT IS AT PIER "] {
            rule(i as u8 + 1, &format!("{prefix}{word}"))?;
        }
    }
    for (code, words) in [
        (10, "WHICH PIER|WHAT DID I SAY|READ NOTE|WHERE IS THE BOAT"),
        (11, "SHARE NOTE"),
        (12, "CLEAR NOTE"),
        (13, "SIGN OFF|ASK FOR A SIGN OFF"),
        (16, "DOUBLE THAT|DOUBLE IT"),
        (17, "HALF OF THAT|HALVE IT"),
        // Whole word guards catch incomplete commands after exact matches.
        (14, "PIER"),
        (
            15,
            "PLUS|MINUS|TIMES|DIVIDED|DIVIDE|MULTIPLY|DOUBLE|HALF|HALVE|CALCULATE",
        ),
    ] {
        for w in words.split('|') {
            rule(code, w)?;
        }
    }
    data.extend([0; 32]);
    Ok(data)
}

fn pack() -> Result<(Vec<u8>, Vec<u8>), String> {
    let (mut replies, weights) = data::pack()?;
    for (i, name) in ["RUNE", "MARA"].iter().enumerate() {
        let mut write = |idx: usize, first: &str, second: &str| -> Result<(), String> {
            let base = (64 * i + idx) * 64;
            replies[base..base + 30].copy_from_slice(&tiles(first)?);
            replies[base + 30..base + 60].copy_from_slice(&tiles(second)?);
            Ok(())
        };
        write(
            32,
            "",
            ["I CHECKED IT IN MY LEDGER.", "THAT'S THE COUNT, CALLER."][i],
        )?;
        write(
            33,
            "",
            ["FROM THE REFERENCE SHELF.", "FROM THE STATION FILES."][i],
        )?;
        write(34, "I NEED WHOLE NUMBERS, 0 TO 99.", "TRY SIX TIMES NINE.")?;
        write(38, "X NEXT  START AI  Y START TOOL", "")?;
        write(39, "X NEXT CONTACT    START SEND", "")?;
        write(
            53,
            "WHICH NUMBER SHOULD I USE?",
            "USE A WHOLE NUMBER, 0 TO 99.",
        )?;
        write(54, "APPLY THIS NOTE ACTION?", "HOLD R AND PRESS START.")?;
        write(55, "L AND R CLEAR TEXT    30 MAX", "")?;
        for (slot, label) in ["TALK", "NOTE", "CALCULATOR", "REFERENCE"]
            .iter()
            .enumerate()
        {
            write(40 + slot, &format!("{name}  {label}"), "")?;
        }
        for (slot, num) in NUMBERS.iter().enumerate() {
            write(44 + slot, num, "")?;
        }
    }
    Ok((replies, weights))
}

fn place(rom: &mut [u8], bank: usize, at: usize, bytes: &[u8]) -> Result<(), String> {
    let base = bank * 32768 + at;
    let slot = rom
        .get_mut(base..base + bytes.len())
        .ok_or("missing chat bank")?;
    if at + bytes.len() > 32768 || slot.iter().any(|&b| b != 0xff) {
        return Err(format!("cast overlaps bank {bank} at {at:#x}"));
    }
    slot.copy_from_slice(bytes);
    Ok(())
}

pub(crate) fn install(repo: &Path, rom: &mut [u8]) -> Result<(), String> {
    let (replies, weights) = pack()?;
    let code = rombuild::diagnostic_layout(
        repo,
        "chat_cast.s",
        &[],
        b"CHAT-CAST-1",
        None,
        "cfg/chat-cast.cfg",
    )?;
    let rules = commands()?;
    let sheet = art::pack();
    if replies.len() != 8192 || rules.len() > 4096 || sheet.len() != 800 || weights.len() != 20480 {
        return Err("invalid cast layout".into());
    }
    place(rom, 10, 0x3000, &replies)?;
    place(rom, 10, 0x5000, &rules)?;
    place(rom, 10, 0x6000, &sheet)?;
    place(rom, 11, 0x3000, &weights)?;
    place(rom, 12, 0x3000, &code[0x3000..0x7fc0])
}

// Each turn supplies an independent expected outcome. The simulator receives
// only controller buttons. Notes are checked even on unrelated tool calls.
struct Case {
    actor: u8,
    text: &'static str,
    reply: u8,
    notes: [u8; 2],
    result: &'static str,
}
fn cases() -> Vec<Case> {
    let mut rows = Vec::new();
    let mut add = |actor, text, reply, notes, result| {
        rows.push(Case {
            actor,
            text,
            reply,
            notes,
            result,
        })
    };
    add(1, "HEY", 1, [0, 0], "");
    add(1, "THE BOAT IS AT PIER TWO", 54, [0, 0], "");
    add(1, "PIER SIX", 54, [0, 0], "");
    add(1, "THE BOAT IS AT PIER TWO", 23, [2, 0], "");
    add(1, "PIER FOUR", 24, [4, 0], "");
    add(1, "PIER TWO OR PIER SIX", 31, [4, 0], "");
    add(1, "WHICH PIER", 25, [4, 0], "");
    add(1, "TELL ME A STORY", 10, [4, 0], "");
    add(2, "SIGN OFF", 26, [4, 0], "");
    add(2, "SHARE NOTE", 30, [4, 0], "");
    add(2, "HEY", 1, [4, 0], "");
    add(1, "GO ON", 20, [4, 0], "");
    add(1, "SHARE NOTE", 27, [4, 4], "");
    add(1, "PIER NINE", 24, [9, 4], "");
    add(2, "SIGN OFF", 28, [9, 4], "");
    add(2, "WHICH PIER", 25, [9, 4], "");
    add(1, "SIX TIMES NINE", 32, [9, 4], "54");
    add(2, "DOUBLE THAT", 53, [9, 4], "");
    add(1, "DOUBLE THAT", 32, [9, 4], "108");
    add(1, "DOUBLE THAT", 53, [9, 4], "");
    add(1, "HALF OF SEVEN", 32, [9, 4], "3 R 1");
    add(1, "DOUBLE THAT", 53, [9, 4], "");
    add(
        1,
        "TELL ME ABOUT MARS",
        33,
        [9, 4],
        "MARS HAS RUST RED DUST",
    );
    add(
        2,
        "TELL ME ABOUT MARS",
        33,
        [9, 4],
        "MARS HAS RUST RED DUST",
    );
    add(
        2,
        "SEVEN DIVIDED BY ZERO",
        32,
        [9, 4],
        "CANNOT DIVIDE BY ZERO",
    );
    add(2, "THREE PLUS FISH", 34, [9, 4], "");
    add(2, "HALF OF SEVEN", 32, [9, 4], "3 R 1");
    add(2, "TELL ME A STORY", 10, [9, 4], "");
    add(2, "YES", 20, [9, 4], "");
    add(2, "QZX", 0, [9, 4], "");
    add(1, "CLEAR NOTE", 29, [0, 4], "");
    add(2, "SIGN OFF", 28, [0, 4], "");
    add(2, "CLEAR NOTE", 29, [0, 0], "");
    add(2, "SIGN OFF", 26, [0, 0], "");
    // Matched paraphrases and an unsupported request from the second screen.
    // The earlier classifier declined both positive prompts and accepted
    // the badge question as a request for help.
    for actor in [1, 2] {
        add(actor, "WHAT IS YOUR IDEAL BREAKFAST", 6, [0, 0], "");
        add(actor, "MY HEART FEELS HEAVY TODAY", 13, [0, 0], "");
        add(actor, "WHAT DOES THIS BADGE MEAN", 0, [0, 0], "");
    }
    rows
}

fn gate(scores: [i16; 20]) -> u8 {
    let mut rank = [0i16; 2];
    let mut topic = 0;
    for (id, s) in scores.iter().copied().enumerate() {
        if s > rank[0] {
            rank = [s, rank[0]];
            topic = id as u8;
        } else {
            rank[1] = rank[1].max(s);
        }
    }
    if rank[0] >= 256 && rank[0] - rank[1] >= 96 {
        topic
    } else {
        0
    }
}

impl Case {
    fn proof(&self, run: &emu::EmuRun, replies: &[u8], weights: &[u8]) -> Result<(), String> {
        let w = run.wram_prefix(0x33f6)?;
        let frame = run.frame.as_ref().ok_or("missing cast frame")?;
        let request = tiles(self.text)?;
        let pier = match self.reply {
            23..=25 | 27 | 28 => self.notes[self.actor as usize - 1],
            _ => 0,
        };
        if w[0x610..0x614] != [self.actor, self.reply, pier, 2]
            || w[0x33f0..0x33f2] != self.notes
            || w[0x24] as usize != self.text.len()
            || w[0x440..0x440 + self.text.len()] != request[..self.text.len()]
        {
            return Err(format!(
                "expected actor {} row {} pier {pier} notes {:?}, got {:?}, session {:?}, draft len {} {:?}",
                self.actor,
                self.reply,
                self.notes,
                &w[0x610..0x617],
                &w[0x33f0..0x33f6],
                w[0x24],
                &w[0x440..0x45e]
            ));
        }
        if self.reply < 22 {
            let scores = data::model::classify(weights, self.text);
            let expected = match self.reply {
                20 => {
                    if self.text == "YES" {
                        18
                    } else {
                        17
                    }
                }
                _ => self.reply,
            };
            if gate(scores) != expected
                || w[0x640..0x668] != scores.map(i16::to_le_bytes).as_flattened()[..]
            {
                return Err(format!(
                    "classifier mismatch, expected topic {expected} scores {scores:?}, got {:?}",
                    &w[0x640..0x668]
                ));
            }
        }
        let row = |id: u8| {
            let base = (64 * (self.actor as usize - 1) + id as usize) * 64;
            &replies[base..base + 60]
        };
        let head = match self.reply {
            32 | 34 | 53 => 42,
            33 => 43,
            23..=31 | 54 => 41,
            _ => 40,
        };
        let mut lines = row(self.reply).to_vec();
        if pier != 0 {
            lines[30..35].copy_from_slice(&tiles(NUMBERS[(pier - 1) as usize])?[..5]);
        }
        let kind = match self.reply {
            32 if self.result == "CANNOT DIVIDE BY ZERO" => 2,
            32 => 1,
            33 => 3,
            _ => 4,
        };
        let result = tiles(self.result)?;
        if w[0x527] != kind || w[0x500..0x51e] != result || (kind == 3 && w[0x528] != 3) {
            return Err(format!(
                "tool mismatch {:?} expected {} {:?}",
                &w[0x500..0x529],
                kind,
                self.result
            ));
        }
        if kind < 4 {
            lines[..30].copy_from_slice(&result);
        }
        let receipt = match (kind, self.text) {
            (1, "DOUBLE THAT") => [3, 54, 2, 108, 0, 0, 0],
            (1, "SIX TIMES NINE") => [3, 6, 9, 54, 0, 0, 0],
            (1, "HALF OF SEVEN") => [4, 7, 2, 3, 0, 0, 1],
            (2, "SEVEN DIVIDED BY ZERO") => [4, 7, 0, 0, 0, 0, 0],
            (1 | 2, _) => return Err("missing independent arithmetic receipt".into()),
            _ => [0; 7],
        };
        if w[0x520..0x527] != receipt {
            return Err(format!(
                "invalid calculator receipt {:?}, expected {receipt:?}",
                &w[0x520..0x527]
            ));
        }
        pixels::verify(
            frame,
            self.actor,
            2,
            &[
                (3, &request),
                (19, &row(39)[..30]),
                (21, &row(head)[..30]),
                (23, &lines[..30]),
                (25, &lines[30..]),
            ],
        )
    }
}

// Keep an unsent follow-up across two switches, use the plain direct-tool
// shortcut, then cancel a real free turn. Never preload WRAM for a test.
fn drafts(rom: &[u8], core: &Path) -> Result<(), String> {
    let (x, y, r, send, clear) = (1 << 9, 1 << 1, 1 << 11, 1 << 3, 3 << 10);
    let mut keys = vec![r, y, send, clear];
    let mut unsent = script("DOUBLE THAT", 40)?;
    unsent.pop();
    keys.extend(unsent);
    let mut fields = vec![keys.len() as u32 * 12 + 10];
    keys.extend([x, 0, r, y, send, clear, 1 << 8, x, 0, r, y, y | send]);
    fields.push(keys.len() as u32 * 12 + 10);
    for button in [x, send, x, x] {
        keys.push(button);
        fields.push(keys.len() as u32 * 12 + 10);
    }
    keys.push(send);
    let cancel = keys.len() as u32 * 12 + 48;
    fields.push(cancel + 72);
    fields.push(cancel + 104);
    let input = |frame| {
        if (cancel..cancel + 6).contains(&frame) {
            1
        } else if (cancel + 84..cancel + 90).contains(&frame) {
            x
        } else {
            key_at(&keys, frame)
        }
    };
    let mut cursor = None;
    emu::drive_pad_checkpoints(core, rom, input, &fields, 0x33f7, |run| {
        let w = run.wram_prefix(0x33f7)?;
        let i = fields
            .binary_search(&run.frames)
            .map_err(|_| "unknown draft checkpoint")?;
        let frame = run.frame.as_ref().ok_or("missing draft frame")?;
        let (actor, question, reply) = match i {
            0 | 2 => (1, "DOUBLE THAT", "54"),
            1 => (0, "SIX TIMES NINE", "54"),
            3 | 7 => (1, "DOUBLE THAT", "108"),
            4 => (2, "Q", "3 R 1"),
            _ => (0, "SIX TIMES NINE", ""),
        };
        if w[0x610] != actor
            || w[0x24] as usize != question.len()
            || w[0x440..0x440 + question.len()] != tiles(question)?[..question.len()]
        {
            return Err(format!(
                "cast draft {i} lost for {question:?}, actor {} len {}",
                w[0x610], w[0x24]
            ));
        }
        if i == 0 {
            cursor = Some([w[0x20], w[0x22]]);
        }
        if actor == 1 && cursor != Some([w[0x20], w[0x22]]) {
            return Err("lost Rune cursor".into());
        }
        if i == 6 && w[0x3205] == 0 {
            return Err("cast writer failed to cancel".into());
        }
        if i == 1 && (w[0x527] != 1 || w[0x520..0x527] != [3, 6, 9, 54, 0, 0, 0]) {
            return Err("direct calculator did not multiply 6 by 9".into());
        }
        let draft = tiles(question)?;
        let answer = tiles(reply)?;
        let mut lines = vec![(3, &draft[..])];
        if !reply.is_empty() {
            lines.push((23, &answer[..]));
        }
        let pose = match i {
            0 => 1,
            3 => 2,
            _ => 0,
        };
        pixels::verify(frame, actor, pose, &lines).map_err(|e| format!("cast draft {i}: {e}"))
    })
}

fn replay(rom: &[u8], core: &Path, capture: Option<&Path>) -> Result<String, String> {
    drafts(rom, core)?;
    let (replies, weights) = pack()?;
    let turns = cases();
    let mut keys = Vec::new();
    let mut actor = 1;
    let mut fields = Vec::new();
    let mut presses = Vec::new();
    for turn in &turns {
        while actor != turn.actor {
            keys.extend([1 << 9, 0]);
            actor = (actor + 1) % 3;
        }
        keys.push((1 << 10) | (1 << 11));
        keys.extend(script(turn.text, 40)?);
        if turn.text == "PIER SIX" {
            *keys.last_mut().ok_or("missing conflicting chord")? |= 3 << 10;
        }
        if matches!(turn.reply, 23 | 24 | 27 | 29) {
            *keys.last_mut().ok_or("missing note confirmation")? |= 1 << 11;
        }
        let press = keys.len() as u32 * 12;
        presses.push(press);
        fields.extend(press + 1..=press + 10);
    }
    let mut turn = 0;
    let mut ready = None;
    let mut gaps = Vec::new();
    let mut png = None;
    emu::drive_pad_checkpoints(
        core,
        rom,
        |f| key_at(&keys, f),
        &fields,
        0x33f6,
        |run| {
            let case = &turns[turn];
            let gap = run.frames - presses[turn];
            if let Err(err) = case.proof(run, &replies, &weights) {
                if ready.is_none() && gap < 10 {
                    return Ok(());
                }
                return Err(format!(
                    "cast turn {} {:?} +{gap}: {err}",
                    turn + 1,
                    case.text
                ));
            }
            ready.get_or_insert(gap);
            if gap == 10 {
                if case.text == "HALF OF SEVEN" && case.actor == 2 {
                    let image = run.frame.as_ref().ok_or("missing Mara frame")?;
                    recorded_mara(image)?;
                    png = Some(emu::encode_png(&emu::crop_black(image))?);
                }
                gaps.push(ready.take().ok_or("no cast result")?);
                turn += 1;
            }
            Ok(())
        },
    )?;
    if turn != turns.len() {
        return Err("incomplete cast replay".into());
    }
    let [control, dev, previous, fresh] = evaluate(&weights)?;
    if let Some(path) = capture {
        rombuild::publish_file(path, &png.ok_or("missing cast capture")?, false)?;
    }
    gaps.sort_unstable();
    Ok(format!(
        "T0 cast parity, {} controller turns on {}, {}..{} fields from Start to verified reply with portrait and both lines. ROM {}. Host topics [correct, wrong, declined, correct refusals, false accepts]. Development {control:?} to {dev:?}. Second panel {previous:?} to {fresh:?}.",
        turn,
        core.display(),
        gaps[0],
        gaps[turn - 1],
        sfc::sha256_hex(rom)
    ))
}

pub(crate) fn synthetic(rom: &[u8], core: &Path) -> Result<String, String> {
    replay(rom, core, None)
}
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("cast-check needs --core")?;
    let capture = flag_path(args, "--capture");
    if capture
        .as_ref()
        .is_some_and(|p| p.extension().and_then(|s| s.to_str()) != Some("png"))
    {
        return Err("cast capture needs a .png path".into());
    }
    let scratch = crate::scratch::Scratch::new("cast-check")?;
    let (rom, _, model, count) = crate::chat_v1::verify_image(repo, args, scratch.path())?;
    let tok = crate::ref_model::Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let turn = super::reference(scratch.path(), &tok, count as usize, super::STARTER)?;
    let restored = super::prefix::matched(&tok, &turn.prompt);
    let writer = super::compare_writer(
        &core,
        &rom,
        count as usize,
        &turn,
        None,
        Some(restored),
        true,
    )?;
    let result = replay(&rom, &core, capture.as_deref())?;
    Ok(format!("{result} Chat checkpoint {model}.\n{writer}"))
}

// Score the topic classifier alone, apart from typed commands and tools.
// Both panels are public development data. No prompts may occur twice.
fn screen(weights: &[u8], panel: &[(String, usize)]) -> Result<[usize; 5], String> {
    let mut totals = [0; 5];
    for (text, label) in panel {
        script(text, 40)?;
        let picked = gate(data::model::classify(weights, text)) as usize;
        totals[match (*label, picked) {
            (0, 0) => 3,
            (0, _) => 4,
            (_, 0) => 2,
            (x, y) if x == y => 0,
            _ => 1,
        }] += 1;
    }
    Ok(totals)
}

fn evaluate(weights: &[u8]) -> Result<[[usize; 5]; 4], String> {
    let (_, mut rows, original) = data::training()?;
    let baseline = data::model::train(&rows[..original])?;
    let split = rows.len();
    data::extend(
        &mut rows,
        include_str!("../../../test/assist/chat-cast-eval.tsv"),
    )?;
    let compare = rows.len();
    data::extend(
        &mut rows,
        include_str!("../../../test/assist/chat-cast-compare.tsv"),
    )?;
    let dev = &rows[split..compare];
    let fresh = &rows[compare..];
    let mut expected = [3; 20];
    expected[0] = 57;
    expected[2] = 2;
    expected[14] = 2;
    let mut initial = [2; 20];
    initial[0] = 38;
    for (panel, want) in [(dev, initial), (fresh, expected)] {
        let mut counts = [0; 20];
        for (_, id) in panel {
            counts[*id] += 1;
        }
        if counts != want {
            return Err("incomplete cast evaluation".into());
        }
    }
    Ok([
        screen(&baseline, dev)?,
        screen(weights, dev)?,
        screen(&baseline, fresh)?,
        screen(weights, fresh)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generalization_is_distinct_from_authored_prompts() {
        let (_, weights) = pack().unwrap();
        let counts = evaluate(&weights).unwrap();
        assert_eq!(counts[0], [13, 2, 23, 31, 7]);
        assert_eq!(counts[1], [24, 1, 13, 35, 3]);
        assert_eq!(counts[2], [26, 4, 25, 41, 16]);
        assert_eq!(counts[3], [34, 4, 17, 48, 9]);
    }
    #[test]
    fn compare_training_data_with_the_same_scoring_rule() {
        let (_, mut rows, original) = data::training().unwrap();
        let mut dev = Vec::new();
        data::extend(
            &mut dev,
            include_str!("../../../test/assist/chat-cast-eval.tsv"),
        )
        .unwrap();
        let score =
            |set: &[(String, usize)]| screen(&data::model::contrast(set).unwrap(), &dev).unwrap();
        assert_eq!(score(&rows[..original]), [14, 2, 22, 33, 5]);
        assert_eq!(score(&rows), [24, 1, 13, 35, 3]);
        rows.retain(|(_, y)| *y != 0);
        assert_eq!(score(&rows), [26, 1, 11, 26, 12]);
    }
    #[test]
    fn thresholds_and_reserved_space() {
        for (best, second, want) in [(255, 0, 0), (256, 160, 1), (256, 161, 0), (350, 350, 0)] {
            let mut scores = [0; 20];
            scores[1] = best;
            scores[2] = second;
            assert_eq!(gate(scores), want);
        }
        let mut blank = vec![0xff; 32768];
        place(&mut blank, 0, 0x3000, &commands().unwrap()).unwrap();
        assert!(place(&mut blank, 0, 0x3000, &[0]).is_err());
        assert!(place(&mut blank, 0, 32767, &[1, 2]).is_err());
        assert!(tiles("A+B").is_err());
    }
}
