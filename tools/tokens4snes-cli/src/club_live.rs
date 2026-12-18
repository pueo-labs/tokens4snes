//! Real stock words at a four-premise comedy show, with equal-paced controls.
use super::{ForwardMode, Scratch, emu, forward_image, layout, scene_words, sfc};
use crate::{flag_path, ref_model::Tokenizer, scene_tiles};
use std::path::Path;
#[path = "club_auditions.rs"]
mod auditions;
#[path = "club_long.rs"]
mod long_set;
const MARKS: [&[u8]; 2] = [b"CLUB-FAMILY-WORDS\0", b"CLUB-LATE-WORDS\0"];
const INPUTS: [[&str; 2]; 2] = [["snail mail", "moth light"], ["my bag was", "my clock was"]];
const HELD: [[&str; 2]; 2] = [["the snail", "the moth"], ["my bag", "my clock"]];
const WORDS: [[&str; 4]; 2] = [["big", "little", "s", "m"], ["The", "One", "b", "c"]];
const RESPONSE: [&str; 8] = [
    "BIG SNAIL   EXPRESS BY SALAD",
    "BIG MOTH   AISLE OR LAMP",
    "LITTLE SNAIL   STAMP FOR ONE",
    "LITTLE MOTH   LAMP FOR ONE",
    "THE BAG BOOKED A WINDOW SEAT",
    "THE CLOCK TOOK A MINUTE OFF",
    "ONE BAG   NO ROOM FOR ME",
    "ONE CLOCK   HOURS TO SPARE",
];
const HOUSE: [&str; 4] = [
    "SNAIL EXPRESS COSTS A LEAF",
    "THE MOTH SAVED YOU A LAMP",
    "THE BAG MADE ME CARRY TIPS",
    "THE CLOCK CLOCKED OUT EARLY",
];
const AUTHORED: [&str; 4] = [
    "EXPRESS COSTS A LETTUCE LEAF",
    "ALL THE SEATS ARE EMPTY",
    "THE PORTER ASKED WHO PACKED",
    "IT TOOK THE AFTERNOON OFF",
];
const A: u16 = 1 << 8;
const Y: u16 = 1 << 1;
const SELECT: u16 = 1 << 2;
const RIGHT: u16 = 1 << 7;
const B: u16 = 1;
fn mode(rom: &mut [u8], choice: u16, limit: u16) -> Result<(), String> {
    let mark = b"CLUB-COMPARISON\0";
    let at = rom[15 * 32768..]
        .windows(mark.len())
        .position(|s| s == mark)
        .ok_or("missing tag comparison selector")?
        + 15 * 32768
        + mark.len();
    rom[at..at + 2].copy_from_slice(&choice.to_le_bytes());
    rom[at + 2..at + 4].copy_from_slice(&limit.to_le_bytes());
    sfc::fix_lorom_checksum(rom)?;
    sfc::BoardProfile::Intermission.verify(rom)?;
    Ok(())
}
fn frame(run: &emu::EmuRun) -> Result<emu::RgbImage, String> {
    Ok(emu::crop_black(
        run.frame.as_ref().ok_or("missing performance frame")?,
    ))
}
fn pad(f: u32, case: usize) -> u16 {
    match f {
        23 if case >= 2 => SELECT,
        35 if case % 2 == 1 => RIGHT,
        47 => A,
        87 => Y,
        108 | 132 => A,
        _ => 0,
    }
}
pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    let long = args.iter().any(|s| s == "--long-set");
    let audition = auditions::options(args)?;
    let mut clips = Vec::new();
    let fixture = args.iter().any(|s| s == "--fixture-model");
    let (dir, pack, words, dispatch) = if fixture {
        let dir = Scratch::new("club-fixture")?;
        let pack = super::synthetic_pack(dir.path())?;
        let words = [
            scene_words::Words {
                prompts: [vec![1, 31], vec![1, 400]],
                allowed: [370, 376, 262, 284],
            },
            scene_words::Words {
                prompts: [vec![1, 174], vec![1, 318]],
                allowed: [291, 385, 268, 280],
            },
        ];
        (dir, pack, words, [0, 7, 511, 200, 4])
    } else {
        let dir = scene_words::tables(repo, args)?;
        let tok = Tokenizer::load(&dir.path().join("tokenizer.bin"))?;
        let pack = layout::from_tables(dir.path())?;
        let words = [
            scene_words::Words::from_labels(&tok, INPUTS[0], WORDS[0])?,
            scene_words::Words::from_labels(&tok, INPUTS[1], WORDS[1])?,
        ];
        (dir, pack, words, crate::tools::dispatch_rows(&tok)?)
    };
    let bank_for = |long: bool, trace: bool| -> Result<Vec<u8>, String> {
        let mut flags = vec!["CLUB_GAME=1"];
        if long {
            flags.push("CLUB_LONG=1");
        }
        if trace {
            flags.push("TRACE_STORES=1");
        }
        let mut bank = crate::club::image_with_flags(repo, &flags)?;
        if long {
            long_set::install(&mut bank, if fixture { None } else { Some(dir.path()) })?;
        }
        for (i, w) in words.iter().enumerate() {
            w.install_marked(&mut bank, MARKS[i])?;
        }
        Ok(bank)
    };
    let image_for = |long: bool| -> Result<Vec<u8>, String> {
        let flags: &'static [&'static str] = if long {
            &["CLUB_LIVE=1", "KEYBOARD_MODEL=1", "CLUB_LONG=1"]
        } else {
            &["CLUB_LIVE=1", "KEYBOARD_MODEL=1"]
        };
        let mut rom = forward_image(
            repo,
            dir.path(),
            &pack,
            true,
            &dispatch,
            ForwardMode::CacheReplay {
                positions: 16,
                prompt: &[1],
                flags,
            },
        )?;
        if rom.len() != 524288 || rom[15 * 32768..].iter().any(|&b| b != 255) {
            return Err("club overlaps packed weights".into());
        }
        let bank = bank_for(long, false)?;
        rom[15 * 32768..].copy_from_slice(&bank);
        rom[0x7f90..0x7fac].copy_from_slice(&bank[0x7f90..0x7fac]);
        mode(&mut rom, 0, 8192)?;
        pack.verify_cartridge(&rom, true)?;
        Ok(rom)
    };
    let mut rom = image_for(long)?;
    let hash = sfc::sha256_hex(&rom);
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| {
            repo.join(if long && fixture {
                "build/intermission-long-fixture.sfc"
            } else if long {
                "build/intermission-long.sfc"
            } else if fixture {
                "build/intermission-fixture.sfc"
            } else {
                "build/intermission-model-on.sfc"
            })
        });
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!(
            "Intermission Club 512 KiB {} FastROM {hash}",
            if fixture { "synthetic" } else { "stock model" }
        ));
    }
    let core = flag_path(args, "--core").ok_or("live Intermission needs --core")?;
    let mut accuracy = [0; 3];
    let mut report = Vec::new();
    let mut first_token = None;
    let mut fourth = None;
    let mut first_done = 0;
    let mut first_ids = [0; 4];
    let mut first_caption = String::new();
    let mut first_suffix = None;
    for case in 0..4 {
        let room = case / 2;
        let premise = case % 2;
        let vocabulary = &words[room].allowed;
        let pairs = long_set::pairs(vocabulary, room, long);
        let expected =
            scene_words::expected_chain(dir.path(), &words[room].prompts[premise], &pairs)?;
        let noun = usize::from(expected.ids[1] == vocabulary[3]);
        let adjective = usize::from(expected.ids[0] == vocabulary[1]);
        let mut times = Vec::new();
        for (control, correct) in accuracy.iter_mut().enumerate() {
            mode(&mut rom, control as u16, 8192)?;
            let mut active_fields = None;
            let done = emu::drive_observed_until(
                &core,
                &rom,
                (0x3660, 2),
                9200,
                |f| pad(f, case),
                &mut |field, w| {
                    if w.len() < 0x369c {
                        return Err("tiny WRAM".into());
                    }
                    if w[0x3520] == 1 {
                        let count = u16::from_le_bytes([w[0x3650], w[0x3651]]);
                        if count > 0 {
                            if active_fields.is_some_and(|p| count != p + 1) {
                                return Err(format!(
                                    "lost field {field} in club callback: {active_fields:?}->{count}"
                                ));
                            }
                            active_fields = Some(count);
                        }
                        if long && case == 0 && control == 0 && w[0x3698] == 4 && fourth.is_none() {
                            fourth = Some(field);
                        }
                        if first_token.is_none()
                            && case == 0
                            && control == 0
                            && usize::from(u16::from_le_bytes([w[0x352a], w[0x352b]]))
                                == expected.ids[0]
                        {
                            first_token = Some(field);
                        }
                    }
                    Ok(())
                },
            )?;
            let w = done.wram_prefix(131072)?;
            if w[0x3520] != 2 || usize::from(w[0x3522]) != case || w[0x44] != 2 || w[0x3656] != 2 {
                return Err(format!(
                    "callback {case}/{control} failed at {} state {:?}, game {:?}, wait {:?}",
                    done.frames,
                    &w[0x3520..0x3538],
                    &w[0x40..0x60],
                    &w[0x3640..0x3662]
                ));
            }
            if long {
                expected.verify_at(w, 0x3620, 0x3600)?;
            } else {
                expected.verify(w)?;
            }
            let shown_noun = match control {
                0 => noun,
                1 => premise,
                _ => 1 - premise,
            };
            if w[0x3648] != shown_noun as u8 {
                return Err("control noun lost its source".into());
            }
            let text = if control == 0 && long {
                long_set::caption(room, &expected.ids, &pairs)
            } else if control == 0 {
                RESPONSE[4 * room + 2 * adjective + noun].to_owned()
            } else {
                HOUSE[2 * room + shown_noun].to_owned()
            };
            let output = frame(&done)?;
            crate::club::art::check_stage(&output, room == 1, 1)?;
            scene_tiles::verify_caption(&output, 21, &text)?;
            if control == 0 && case == 0 {
                first_done = done.frames;
                first_ids.copy_from_slice(&w[0x352a..0x352e]);
                first_caption = text;
                if long {
                    first_suffix = Some([
                        expected.ids[2] as u8,
                        expected.ids[3] as u8,
                        expected.ids[4] as u8,
                    ]);
                }
                if let Some(out) = flag_path(args, "--capture") {
                    scene_tiles::publish_capture(&output, &out)?;
                }
            }
            if control == 0
                && case == 3
                && let Some(out) = flag_path(args, "--late-capture")
            {
                scene_tiles::publish_capture(&output, &out)?;
            }
            if audition.is_some() {
                clips.push(output);
            }
            times.push(u16::from_le_bytes([w[0x3650], w[0x3651]]));
            *correct += usize::from(shown_noun == premise);
        }
        if times[1..] != [times[0], times[0]] {
            return Err(format!("tag controls had different playback: {times:?}"));
        }
        report.push(format!(
            "{} {:?} => {:?} {:?}, {} fields",
            INPUTS[room][premise],
            words[room].prompts[premise],
            expected.ids,
            expected.scores,
            times[0]
        ));
    }
    // Single-rounding (#94) moves the random synthetic fixture's chance recall
    // from 2/4 to 1/4 while the pinned stories260K checkpoint stays 4/4.
    let target = [if fixture { 1 } else { 4 }, 4, 0];
    if accuracy != target {
        return Err(format!(
            "callback recall changed: {accuracy:?}, expected {target:?}"
        ));
    }
    mode(&mut rom, 0, 8192)?;
    let early = emu::drive_pad(&core, &rom, None, 155, |f| pad(f, 0))?;
    scene_tiles::verify_caption(&frame(&early)?, 21, "THE EMCEE IS FINDING A TAG")?;
    if early.wram_prefix(0x3662)?[0x3656] != 2 {
        return Err("wait missed the two hat tips".into());
    }
    let hat = emu::drive_pad(&core, &rom, None, 113, |f| pad(f, 0))?;
    let still = emu::drive_pad(
        &core,
        &rom,
        None,
        113,
        |f| if f == 108 { 0 } else { pad(f, 0) },
    )?;
    let pose = frame(&hat)?;
    let idle = frame(&still)?;
    let mut changed = 0;
    for (i, (a, b)) in pose.rgb.iter().zip(&idle.rgb).enumerate() {
        if a != b {
            if !(121..137).contains(&(i % 256)) || !(82..98).contains(&(i / 256)) {
                return Err("hat tip changed pixels outside the emcee".into());
            }
            changed += 1;
        }
    }
    if changed < 4 {
        return Err(format!("wait hat tip only changed {changed} pixels"));
    }
    let mut cancel_fields = None;
    let checks: Vec<u32> = (156..=225).collect();
    emu::drive_pad_checkpoints(
        &core,
        &rom,
        |f| if f == 155 { B } else { pad(f, 0) },
        &checks,
        0x3522,
        |state| {
            if cancel_fields.is_none()
                && state.wram_prefix(0x3522)?[0x3520] == 3
                && scene_tiles::verify_caption(&frame(state)?, 21, AUTHORED[0]).is_ok()
            {
                cancel_fields = state.frames.checked_sub(155);
            }
            Ok(())
        },
    )?;
    let cancel_fields = cancel_fields.ok_or("B fallback never reached the screen")?;
    let late = first_token.ok_or("missing first tag token")? + 8;
    let mut cuts = vec![(late, B), (late, SELECT)];
    if long {
        let field = fourth.ok_or("missing fourth real token")? + 5;
        let waiting = emu::drive_pad(&core, &rom, None, field, |f| pad(f, 0))?;
        // Four beads on the meter row, a blank row below the main line.
        scene_tiles::verify_caption(&frame(&waiting)?, 23, "WORDS ****")?;
        if let Some(out) = flag_path(args, "--wait-capture") {
            scene_tiles::publish_capture(&frame(&waiting)?, &out)?;
        }
        cuts.push((field, B));
        cuts.push((field, SELECT));
    }
    for (at, key) in cuts {
        let stopped = emu::drive_pad(&core, &rom, None, at + 70, |f| {
            if f == at { key } else { pad(f, 0) }
        })?;
        let w = stopped.wram_prefix(131072)?;
        if key == B {
            if (long && w[0x3620..0x362a] != [0; 10])
                || w[0x3520] != 3
                || w[0x352a..0x352e] != [0; 4]
                || w[0x44] != 2
            {
                return Err("B did not select the house answer".into());
            }
            scene_tiles::verify_caption(&frame(&stopped)?, 21, AUTHORED[0])?;
        } else {
            if w[0x40] != 1
                || w[0x44] != 0
                || w[0x3520..0x3662].iter().any(|&b| b != 0)
                || (long && w[0x3680..0x36f0].iter().any(|&b| b != 0))
                || w[0x4000..].iter().any(|&b| b != 0)
            {
                return Err("old room data survived the model curtain".into());
            }
            scene_tiles::verify_caption(&frame(&stopped)?, 21, "THE UNACCOMPANIED SUITCASE")?;
        }
    }
    mode(&mut rom, 0, 160)?;
    let deadline = emu::drive_pad(&core, &rom, None, 420, |f| pad(f, 0))?;
    scene_tiles::verify_caption(&frame(&deadline)?, 21, AUTHORED[0])?;
    if deadline.wram_prefix(0x3662)?[0x3654] != 3 {
        return Err("model deadline did not fire".into());
    }
    mode(&mut rom, 0, 8192)?;
    let mut trace_rom = rom.clone();
    let trace_bank = bank_for(long, true)?;
    trace_rom[15 * 32768..].copy_from_slice(&trace_bank);
    mode(&mut trace_rom, 0, 8192)?;
    let generated_save = verify_filing(
        &core,
        &rom,
        &trace_rom,
        first_done,
        first_ids,
        &first_caption,
        first_suffix,
    )?;
    if long {
        let short = image_for(false)?;
        long_set::verify_short(&core, &short, &rom, &generated_save, first_done, first_ids)?;
    }
    if !fixture {
        let tok = Tokenizer::load(&dir.path().join("tokenizer.bin"))?;
        let mut held = 0;
        for room in 0..2 {
            let choices = scene_words::Words::from_labels(&tok, HELD[room], WORDS[room])?;
            for premise in 0..2 {
                let answer =
                    scene_words::expected(dir.path(), &choices.prompts[premise], &choices.allowed)?;
                held += usize::from(usize::from(answer.ids[1] == choices.allowed[3]) == premise);
            }
        }
        report.push(format!("four additional host paraphrases {held}/4"));
    }
    if let Some((out, order)) = audition {
        auditions::publish(&out, order, &rom, &clips, fixture)?;
    }
    let cuts = if long { 216 } else { 132 };
    Ok(format!(
        "Intermission Club {hash}; learned callback accuracy {} / 4 (the authored and swapped controls score {} and {} by definition); {}. Wait hat tip changed {changed} emcee pixels, early B showed the authored line after {cancel_fields} fields; mid-thought controls, deadline, cold redisplay, on-stage reprise and {cuts} SRAM store cuts passed.",
        accuracy[0],
        accuracy[1],
        accuracy[2],
        report.join(" | ")
    ))
}

fn verify_filing(
    core: &Path,
    rom: &[u8],
    trace: &[u8],
    first_done: u32,
    first_ids: [u8; 4],
    caption: &str,
    suffix: Option<[u8; 3]>,
) -> Result<Vec<u8>, String> {
    let long = suffix.is_some();
    let stores = if long { 72 } else { 44 };
    let before = vec![255; 2048];
    let play = |f| {
        if f == first_done + 40 {
            RIGHT
        } else if f == first_done + 44 {
            A
        } else if f == first_done + 64 {
            1 << 3
        } else {
            pad(f, 0)
        }
    };
    let mut saved = before.clone();
    let normal = emu::drive_battery(core, rom, first_done + 120, play, &mut saved)?;
    let mut observed = before.clone();
    let marked = emu::drive_battery(core, trace, first_done + 120, play, &mut observed)?;
    let native = normal.wram_prefix(0x36ac)?;
    let w = marked.wram_prefix(0x600 + stores * 4)?;
    if native[0x60] != 2
        || native[0x36a0..0x36a4] != first_ids
        || observed != saved
        || usize::from(u16::from_le_bytes([w[0x6c], w[0x6d]])) != stores * 4
    {
        return Err(format!(
            "generated tag filing differed: primary {}, words {:?}, stores {}, equal {}",
            native[0x60],
            &native[0x36a0..0x36a4],
            w[0x6c],
            observed == saved
        ));
    }
    let recall = |battery: &mut [u8], room: usize, next: bool| {
        emu::drive_battery(
            core,
            rom,
            70,
            |f| match f {
                24 if room == 1 => SELECT,
                36 => 1 << 9,
                52 if next => RIGHT,
                _ => 0,
            },
            battery,
        )
    };
    let mut torn = before;
    for (index, &[lo, hi, value, _]) in w[0x600..0x600 + stores * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
    {
        let at = usize::from(u16::from_le_bytes([lo, hi]));
        if !(16..25).contains(&at) && !(128..128 + if long { 60 } else { 33 }).contains(&at) {
            return Err(format!(
                "matinee wrote outside its primary and word slots: {at}"
            ));
        }
        torn[at] = value;
        let mut cold = torn.clone();
        let boot = recall(&mut cold, 0, false)?;
        let ram = boot.wram_prefix(0x36d9)?;
        let published = index + 1 == stores;
        if let Some(ids) = suffix
            && ram[0x36d0..0x36d3] != if published { ids } else { [0; 3] }
        {
            return Err(format!("mixed long suffix after store {index}"));
        }
        if cold != torn
            || ram[0x60] != if published { 2 } else { 0 }
            || ram[0x36a0..0x36a4] != if published { first_ids } else { [0; 4] }
        {
            return Err(format!("mixed set after SRAM store {index}"));
        }
        if published {
            // The receipt joins the name, the stored tag sits alone and a
            // single page offers no paging.
            let shown = frame(&boot)?;
            scene_tiles::verify_caption(&shown, 19, "MATINEE   SET ONE OF ONE")?;
            scene_tiles::verify_caption(&shown, 22, "THE BACK ROW WANTS AN ENCORE")?;
            scene_tiles::verify_caption(&shown, 23, "")?;
            scene_tiles::verify_caption(&shown, 24, caption)?;
            scene_tiles::verify_caption(&shown, 25, "")?;
            scene_tiles::verify_caption(&shown, 26, "R REPRISE  B BACK")?;
        }
    }
    if torn != saved {
        return Err("store trace did not reconstruct both slots".into());
    }
    let mut foreign = saved.clone();
    let late_room = recall(&mut foreign, 1, false)?;
    if late_room.wram_prefix(0x36ac)?[0x36a0..0x36ac] != [0; 12] || foreign != saved {
        return Err("a late list recovered another room's words".into());
    }
    // A valid primary set still opens when the optional word page is torn,
    // stale, or contains a self-consistent word from the other room.
    for change in [0, 1, 2] {
        let mut corrupt = saved.clone();
        match change {
            0 => corrupt[133] ^= 1,
            1 => {
                corrupt[129] ^= 1;
                corrupt[145] ^= 1;
            }
            _ => {
                corrupt[133..135].copy_from_slice(&291u16.to_le_bytes());
                corrupt[149] = !corrupt[133];
                corrupt[150] = !corrupt[134];
            }
        }
        let boot = recall(&mut corrupt, 0, false)?;
        let ram = boot.wram_prefix(0x36ac)?;
        if ram[0x60] != 2 || ram[0x36a0..0x36a4] != [0; 4] {
            return Err("a damaged word page displaced the primary set".into());
        }
    }
    if long {
        for (value, offset, inverse) in [(0, 166, 179), (44, 166, 179), (0, 162, 175)] {
            let mut bad = saved.clone();
            bad[offset] = value;
            bad[inverse] = !value;
            let boot = recall(&mut bad, 0, false)?;
            let ram = boot.wram_prefix(0x36d9)?;
            if ram[0x60] != 2 || ram[0x36a0..0x36a4] != first_ids {
                return Err("bad suffix lost the legacy set".into());
            }
            let adjective = usize::from(u16::from_le_bytes([first_ids[0], first_ids[1]]) == 376);
            let noun = usize::from(u16::from_le_bytes([first_ids[2], first_ids[3]]) == 284);
            scene_tiles::verify_caption(&frame(&boot)?, 24, RESPONSE[2 * adjective + noun])?;
        }
    }
    let generated_save = saved.clone();
    // File an ordinary authored set over the generated history and ask the
    // actual player to turn the list page after a fresh boot.
    let filed = emu::drive_battery(
        core,
        rom,
        175,
        |f| match f {
            35 | 122 => RIGHT,
            47 | 87 | 133 => A,
            151 => 1 << 3,
            _ => 0,
        },
        &mut saved,
    )?;
    if filed.wram_prefix(0x36ac)?[0x36a4..0x36a8] != first_ids {
        return Err("ordinary filing lost the previous generated callback".into());
    }
    let page = recall(&mut saved, 0, true)?;
    let shown = frame(&page)?;
    scene_tiles::verify_caption(&shown, 19, "MATINEE   SET TWO OF TWO")?;
    scene_tiles::verify_caption(&shown, 24, caption)?;
    scene_tiles::verify_caption(&shown, 26, "[] PAGES  R REPRISE  B BACK")?;
    let play_reprise = |f| match f {
        36 => 1 << 9,
        52 | 100 => RIGHT,
        64 => 1 << 11,
        104 => A,
        _ => 0,
    };
    let mut recalled = saved.clone();
    let tag = emu::drive_battery(core, rom, 75, play_reprise, &mut recalled)?;
    scene_tiles::verify_caption(&frame(&tag)?, 21, caption)?;
    let finished = emu::drive_battery(core, rom, 115, play_reprise, &mut recalled)?;
    let w = finished.wram_prefix(0x36ac)?;
    if let Some(extra) = suffix {
        for (i, n) in extra.into_iter().enumerate() {
            if u16::from_le_bytes([w[0x3624 + 2 * i], w[0x3625 + 2 * i]]) != 256 + u16::from(n) {
                return Err("reprise lost a long token ID".into());
            }
        }
    }
    if recalled != saved
        || w[0x44] != 3
        || w[0x4a] != 1
        || w[0x352a..0x352e] != first_ids
        || w[0x3650] != 0
    {
        return Err("filed callback could not play again without fresh model work".into());
    }
    // Overwrite the matinee slot that originally contained the generated
    // words, then add a cabaret slot above SRAM byte 255. Check the active
    // record plus the other room after every actual cartridge write.
    for (room, slot) in [(0, 16), (1, 48)] {
        verify_overwrite(core, rom, trace, &mut saved, room, slot, long)?;
    }
    Ok(generated_save)
}

fn verify_overwrite(
    core: &Path,
    rom: &[u8],
    trace: &[u8],
    save: &mut Vec<u8>,
    room: usize,
    slot: usize,
    long: bool,
) -> Result<(), String> {
    let stores = if long { 72 } else { 44 };
    let read = |image: &[u8], which: usize| -> Result<Vec<u8>, String> {
        let mut cold = image.to_vec();
        let run = emu::drive_battery(
            core,
            rom,
            44,
            |f| match f {
                22 if which == 1 => SELECT,
                36 => 1 << 9,
                _ => 0,
            },
            &mut cold,
        )?;
        let w = run.wram_prefix(0x36d9)?;
        if cold != image {
            return Err("opening a set list changed the save".into());
        }
        let mut data = w[0x60..0x68].to_vec();
        data.extend_from_slice(&w[0x36a0..0x36ac]);
        if long {
            data.extend_from_slice(&w[0x36d0..0x36d9]);
        }
        Ok(data)
    };
    let play = |f| match f {
        23 if room == 1 => SELECT,
        122 => RIGHT,
        47 | 87 | 133 => A,
        151 => 1 << 3,
        _ => 0,
    };
    let prior = read(save, room)?;
    let foreign = read(save, 1 - room)?;
    let mut actual = save.clone();
    let marked = emu::drive_battery(core, trace, 170, play, &mut actual)?;
    let mut torn = save.clone();
    emu::drive_battery(core, rom, 170, play, save)?;
    let latest = read(save, room)?;
    let w = marked.wram_prefix(0x600 + stores * 4)?;
    if actual != *save
        || prior == latest
        || usize::from(u16::from_le_bytes([w[0x6c], w[0x6d]])) != stores * 4
    {
        return Err("overwrite did not produce one new generation".into());
    }
    let base = 64 + 4 * slot;
    for (i, &[lo, hi, value, _]) in w[0x600..0x600 + stores * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
    {
        let at = usize::from(u16::from_le_bytes([lo, hi]));
        if !(slot..slot + 9).contains(&at)
            && !(base..base + if long { 60 } else { 33 }).contains(&at)
        {
            return Err(format!("room {room} wrote outside its slot at {at}"));
        }
        torn[at] = value;
        if read(&torn, room)? != if i + 1 == stores { &latest } else { &prior }[..]
            || read(&torn, 1 - room)? != foreign
        {
            return Err(format!(
                "room {room} lost its active or neighboring set after store {i}"
            ));
        }
    }
    if torn != *save {
        return Err("overwrite trace disagreed with the ordinary cart".into());
    }
    Ok(())
}
