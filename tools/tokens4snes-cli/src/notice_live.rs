//! Optional evidence-bound Village Notice Board rumor.
use super::{ForwardMode, emu, forward_image, layout, scene_words, sfc};
use crate::{ref_model::Tokenizer, scene_tiles};
use std::path::Path;

const MARKER: &[u8] = b"NOTICE-LIVE-PROMPTS\0";
#[path = "notice_context.rs"]
pub(super) mod notice_context;
pub(super) const WORDS: [&str; 4] = ["I", "we", "saw", "had"];

pub(super) fn cartridge(
    repo: &Path,
    project: &Path,
    dir: &Path,
    fixture: bool,
    context: &[String; 2],
) -> Result<(Vec<u8>, scene_words::Words), String> {
    let (pack, tok, dispatch) = if fixture {
        (super::synthetic_pack(dir)?, notice_context::fixture_tokenizer(), [0, 7, 511, 200, 4])
    } else {
        let tok = Tokenizer::load(&dir.join("tokenizer.bin"))?;
        let dispatch = crate::tools::dispatch_rows(&tok)?;
        (layout::from_tables(dir)?, tok, dispatch)
    };
    let words = scene_words::Words::from_labels(&tok, [&context[0], &context[1]], WORDS)?;
    let mut game = crate::notice::board_image(project, &["NOTICE_GAME=1"])?;
    words.install_marked(&mut game, MARKER)?;
    let mut rom = forward_image(
        repo,
        dir,
        &pack,
        true,
        &dispatch,
        ForwardMode::CacheReplay {
            positions: 16,
            prompt: &[1],
            flags: &["NOTICE_LIVE=1", "KEYBOARD_MODEL=1"],
        },
    )?;
    let slot = rom
        .get_mut(15 * 32768..16 * 32768)
        .ok_or("missing game bank")?;
    if !slot.iter().all(|&v| v == 255) {
        return Err("Notice Board overlaps packed model".into());
    }
    slot.copy_from_slice(&game);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    if rom.len() != 512 * 1024
        || &rom[0x7fc0..0x7fd5] != b"VILLAGE NOTICE BOARD "
        || rom[0x7fd5..0x7fd9] != [0x30, 0, 9, 0]
    {
        return Err("expected stock 512 KiB FastROM without SRAM".into());
    }
    pack.verify_cartridge(&rom, true)?;
    Ok((rom, words))
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<Vec<u8>, String> {
    let dir = scene_words::tables(repo, args)?;
    Ok(cartridge(repo, repo, dir.path(), false, &notice_context::read(repo)?)?.0)
}

pub(crate) fn check(repo: &Path, args: &[String], core: &Path) -> Result<String, String> {
    Ok(check_project(repo, repo, args, core, None)?.1)
}

pub(crate) fn check_project(
    repo: &Path,
    project: &Path,
    args: &[String],
    core: &Path,
    stages: Option<&Path>,
) -> Result<(Vec<u8>, String), String> {
    let labels = crate::notice::pin::load(project)?;
    let fixture = args.iter().any(|arg| arg == "--fixture-model");
    let caption_source = crate::notice::caption_source(project)?;
    let captions = crate::notice::captions(&caption_source)?;
    let dir = if fixture {
        super::Scratch::new("notice-fixture")?
    } else {
        scene_words::tables(repo, args)?
    };
    let context = notice_context::read(project)?;
    let (rom, words) = cartridge(repo, project, dir.path(), fixture, &context)?;
    let mut receipts = Vec::new();
    let mut late = 0;
    let mut capture = None;
    const LEFT: u16 = 1 << 6;
    const RIGHT: u16 = 1 << 7;
    const A: u16 = 1 << 8;
    const X: u16 = 1 << 9;
    let pad = |f: u32, pair: usize| match f {
        8..=11 | 92..=95 => X,
        20..=23 => LEFT,
        32..=35 | 68..=71 => A,
        48..=51 if pair == 1 => LEFT,
        48..=51 => RIGHT,
        _ => 0,
    };
    // A false lamp source and a valid visit to Mira cannot start inference.
    let mut false_scene = crate::notice::board_image(project, &["NOTICE_GAME=1", "BAD_POST=1"])?;
    words.install_marked(&mut false_scene, MARKER)?;
    let mut planted = rom.clone();
    planted[15 * 32768..].copy_from_slice(&false_scene);
    sfc::fix_lorom_checksum(&mut planted)?;
    let false_pad = |f| pad(f, 1);
    let wrong = emu::drive_pad(core, &planted, None, 82, false_pad)?;
    check_line(&wrong, "NO SUCH POSTING")?;
    let guard = emu::drive_pad(core, &planted, None, 110, false_pad)?;
    check_line(&guard, "READ MIRA AND A CLUE FIRST")?;
    let ram = guard.wram_prefix(0x3530)?;
    if ram[0x1242] != 0 || ram[0x1248] != 0 || ram[0x3520] != 4 || ram[0x352a..0x352e] != [0; 4] {
        return Err("false source granted evidence or started a rumor".into());
    }
    // A player may finish the whole authored story on this exact live ROM
    // without X. The three posting reads must never touch the model.
    let authored = emu::drive_pad(core, &rom, None, 85, |f| match f {
        10..=14 | 40..=44 | 70..=74 => A,
        25..=29 | 55..=59 => RIGHT,
        _ => 0,
    })?;
    let ram = authored.wram_prefix(0x3530)?;
    if ram[0x1242] != 3 || ram[0x1248] != 1 || ram[0x3520] != 0 || ram[0x352a..0x352e] != [0; 4] {
        return Err("authored live-cart ending required model work or lost the kettle".into());
    }
    let picture = emu::crop_black(authored.frame.as_ref().ok_or("missing returned kettle")?);
    scene_tiles::verify_caption(&picture, 23, captions[3])?;
    // With both clues and Mira read, X on Mira's own posting asks the player
    // to pick the kettle or lamp. It must not claim a missing read or start a job.
    let on_mira = emu::drive_pad(core, &rom, None, 92, |f| match f {
        10..=14 | 40..=44 | 70..=74 => A,
        25..=29 | 55..=59 => RIGHT,
        80..=83 => X,
        _ => 0,
    })?;
    check_line(&on_mira, "PICK THE KETTLE OR LAMP")?;
    let ram = on_mira.wram_prefix(0x3530)?;
    if ram[0x1240] != 2 || ram[0x1242] != 3 || ram[0x1248] != 1 || ram[0x3520] != 5 || ram[0x352a..0x352e] != [0; 4] {
        return Err("X on Mira's posting started a rumor or lost the returned kettle".into());
    }
    for (pair, prompt) in words.prompts.iter().enumerate() {
        let buttons = |f| pad(f, pair);
        let unavailable = emu::drive_pad(core, &rom, None, 16, buttons)?;
        check_line(&unavailable, "READ MIRA AND A CLUE FIRST")?;
        let waiting = emu::drive_pad(core, &rom, None, 110, buttons)?;
        check_line(&waiting, "LISTENING   B TO FOLD")?;
        if pair == 0 {
            publish_stage(&waiting, stages, "rumor-busy.png")?;
        }
        let expected = scene_words::expected(dir.path(), prompt, &words.allowed)?;
        let run = emu::drive_pad(core, &rom, Some((0x3520, 2)), 24000, buttons)?;
        let ram = run.wram_prefix(131072)?;
        if ram[0x3520] != 2
            || ram[0x3522] as usize != pair
            || ram[0x1242] != 1 << pair
            || ram[0x1258] != 1
            || ram[0x1248] != 0
            || ram[0x1200] != 4
            || ram[0x1206] != 0
        {
            return Err(format!(
                "rumor {pair} board/kit state mismatch at frame {}: {:?}, {:?}, {:?}",
                run.frames,
                &ram[0x3520..0x3530],
                &ram[0x1240..0x124a],
                &ram[0x1200..0x121c]
            ));
        }
        let admitted = u16::from_le_bytes([ram[0x1216], ram[0x1217]]);
        let positions = u16::from_le_bytes([ram[0x3524], ram[0x3525]]);
        if usize::from(admitted) != prompt.len() || positions != admitted + 1 {
            return Err(format!("posting {} admitted {admitted} prompt IDs and {positions} model positions", pair + 1));
        }
        for (i, &id) in prompt.iter().enumerate() {
            let start = 0x3540 + i * 2;
            if ram[start..start + 2] != (id as u16).to_le_bytes() {
                return Err(format!("native prompt for posting {} differs at token {i}", pair + 1));
            }
        }
        expected.verify(ram)?;
        let suffix = if pair == 0 {
            "THE KETTLE BY MIRA"
        } else {
            "THE LAMP BY MIRA"
        };
        let line = format!(
            "{} {} {suffix}",
            WORDS[usize::from(expected.ids[0] == words.allowed[1])].to_uppercase(),
            WORDS[2 + usize::from(expected.ids[1] == words.allowed[3])].to_uppercase()
        );
        let visible = emu::drive_pad(core, &rom, None, run.frames + 5, buttons)?;
        check_line(&visible, &line)?;
        if pair == 0 {
            if let Some(out) = crate::flag_path(args, "--capture") {
                capture = Some((
                    out,
                    emu::crop_black(visible.frame.as_ref().ok_or("missing rumor frame")?),
                ));
            }
            let first = emu::drive_pad(
                core,
                &rom,
                Some((0x352a, expected.ids[0] as u8)),
                run.frames,
                buttons,
            )?;
            if first.frames >= run.frames {
                return Err("first rumor word was never observed".into());
            }
            late = first.frames + 8;
        }
        if let Some(labels) = labels.as_ref() {
            let answer = crate::notice::pin::Proposal {
                complete: run.frames,
                pair,
                id: 1 + usize::from(expected.ids[1] == words.allowed[3]),
            };
            receipts.push(crate::notice::pin::live(core, &rom, labels, answer, buttons, stages)?);
        }
        receipts.push(format!(
            "{} {:?}, logits {:?}, IDs {:?}, {line}, frame {}",
            context[pair],
            prompt,
            expected.scores,
            expected.ids,
            run.frames
        ));
    }
    for cancel in [120, late] {
        let buttons = |f| {
            if f == cancel {
                1
            } else if (cancel + 24..cancel + 28).contains(&f) {
                A
            } else {
                pad(f, 0)
            }
        };
        let stopped = emu::drive_pad(core, &rom, None, cancel + 16, buttons)?;
        check_line(&stopped, "RUMOR FOLDED")?;
        if cancel == 120 {
            publish_stage(&stopped, stages, "rumor-folded.png")?;
        }
        let ram = stopped.wram_prefix(0x3530)?;
        if ram[0x1100..0x1104] != [0; 4]
            || ram[0x352a..0x352e] != [0; 4]
            || ram[0x3520] != 3
            || ram[0x1200] != 5
            || ram[0x1206] != 0
            || ram[0x1242] != 1
        {
            return Err("cancel retained a rumor or changed the clue".into());
        }
        let fresh = emu::drive_pad(core, &rom, None, cancel + 40, buttons)?;
        check_line(&fresh, captions[1])?;
    }
    if let Some((out, image)) = capture {
        scene_tiles::publish_capture(&image, &out)?;
    }
    let receipt = format!(
        "Notice Board {} on stock hardware profile, {}. {}. B folded early and after the first prediction. A reopened the notice.",
        sfc::sha256_hex(&rom),
        if fixture { "synthetic test model" } else { "pinned stories260K" },
        receipts.join(" | ")
    );
    Ok((rom, receipt))
}

fn publish_stage(run: &emu::EmuRun, stages: Option<&Path>, name: &str) -> Result<(), String> {
    if let Some(dir) = stages {
        let frame = emu::crop_black(run.frame.as_ref().ok_or("missing replay frame")?);
        scene_tiles::publish_capture(&frame, &dir.join(name))?;
    }
    Ok(())
}

pub(super) fn check_line(run: &emu::EmuRun, line: &str) -> Result<(), String> {
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing Notice Board frame")?);
    scene_tiles::verify_caption(&frame, 21, line)
}
