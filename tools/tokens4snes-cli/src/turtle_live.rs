//! Two opposite shores witnessed on consecutive visits. The model supplies two words.
use super::{ForwardMode, Scratch, emu, forward_image, layout, scene_words, sfc};
use crate::{flag_path, ref_model::Tokenizer, scene_tiles};
use std::path::Path;
const MARK: &[u8] = b"TURTLE-LIVE-PROMPTS\0";
const INPUTS: [&str; 2] = ["reeds then clover", "clover then reeds"];
const WORDS: [&str; 4] = ["I", "we", "play", "want"];
const A: u16 = 1 << 8;
const B: u16 = 1;
const Y: u16 = 1 << 1;
const X: u16 = 1 << 9;
const START: u16 = 1 << 3;
const SELECT: u16 = 1 << 2;
const DOWN: u16 = 1 << 5;
const LEFT: u16 = 1 << 6;
const RIGHT: u16 = 1 << 7;
const R_BTN: u16 = 1 << 11;
fn bank(repo: &Path, words: &scene_words::Words, trace: bool) -> Result<Vec<u8>, String> {
    let mut flags = vec!["TURTLE_GAME=1"];
    if trace {
        flags.push("TRACE_STORES=1");
    }
    let mut bank = crate::turtle::image(repo, &flags)?;
    words.install_marked(&mut bank, MARK)?;
    Ok(bank)
}
fn apply(rom: &mut [u8], bank: &[u8]) -> Result<(), String> {
    rom[15 * 32768..].copy_from_slice(bank);
    rom[0x7f90..0x7f9e].copy_from_slice(&bank[0x7f90..0x7f9e]);
    sfc::fix_lorom_checksum(rom)?;
    sfc::preflight(rom)?;
    sfc::BoardProfile::Turtle.verify(rom)?;
    Ok(())
}
fn path(f: u32, reverse: bool) -> u16 {
    match f {
        30..=564 => RIGHT | if reverse { DOWN } else { 0 },
        572 | 950 => A,
        578 => START,
        586..=944 => RIGHT | R_BTN | if reverse { 0 } else { DOWN },
        976 if !reverse => X,
        992 if !reverse => A,
        993 if reverse => Y,
        1050..=1169 => match f % 4 {
            0 => RIGHT,
            2 => LEFT,
            _ => 0,
        },
        _ => 0,
    }
}
fn shown(run: &emu::EmuRun, line: &str) -> Result<emu::RgbImage, String> {
    let screen = emu::crop_black(run.frame.as_ref().ok_or("missing turtle frame")?);
    scene_tiles::verify_caption(&screen, 22, line)?;
    Ok(screen)
}
pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    let fixture = args.iter().any(|a| a == "--fixture-model");
    let (dir, pack, words, dispatch) = if fixture {
        let dir = Scratch::new("turtle-fixture")?;
        let pack = super::synthetic_pack(dir.path())?;
        (
            dir,
            pack,
            scene_words::Words {
                prompts: [vec![1, 31], vec![1, 400]],
                allowed: [359, 382, 337, 391],
            },
            [0, 7, 511, 200, 4],
        )
    } else {
        let dir = scene_words::tables(repo, args)?;
        let tok = Tokenizer::load(&dir.path().join("tokenizer.bin"))?;
        let pack = layout::from_tables(dir.path())?;
        (
            dir,
            pack,
            scene_words::Words::from_labels(&tok, INPUTS, WORDS)?,
            crate::tools::dispatch_rows(&tok)?,
        )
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
            flags: &["TURTLE_LIVE=1", "KEYBOARD_MODEL=1"],
        },
    )?;
    if rom.len() != 512 * 1024 || rom[15 * 32768..].iter().any(|&b| b != 255) {
        return Err("pond overlaps model".into());
    }
    apply(&mut rom, &bank(repo, &words, false)?)?;
    pack.verify_cartridge(&rom, true)?;
    let hash = sfc::sha256_hex(&rom);
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| {
            repo.join(if fixture {
                "build/turtle-fixture.sfc"
            } else {
                "build/turtle-model-on.sfc"
            })
        });
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|a| a == "--dry-run") {
            crate::rombuild::publish_file(&out, &rom, args.iter().any(|a| a == "--force"))?
        }
        return Ok(format!(
            "Super TURTLE {} 512 KiB battery FastROM {hash}",
            if fixture {
                "synthetic fixture"
            } else {
                "stock model"
            }
        ));
    }
    let core = flag_path(args, "--core").ok_or("turtle narrator requires --core")?;
    // Verify the actual 512 KiB cartridge's relocated dive buffer and graphical
    // mode before its A request, independently of the model's ownership trace.
    let submerged = emu::drive_pad(&core, &rom, None, 988, |f| path(f, false))?;
    let dive_state = submerged.wram_prefix(0x3690)?;
    if dive_state[0x72] != 1 || dive_state[0x74] != 7 || dive_state[0x3688] != 0 {
        return Err("unexpected video or multiplier state under the willow".into());
    }
    let fish_line = match dive_state[0x9e] & 3 {
        0 => "MINNOWS VENTURE INTO LIGHT",
        1 => "MINNOWS SCHOOL BY THE ROOTS",
        2 => "MINNOWS HIDE UNDER THE ROOTS",
        _ => "SHELTER FOUND  MINNOWS CALM",
    };
    crate::turtle::dive::check_wide(
        &emu::crop_black(submerged.frame.as_ref().ok_or("missing dive frame")?),
        fish_line,
    )?;
    let mut reports = Vec::new();
    let mut late = 0;
    let mut completed = 0;
    for (pair, &input_name) in INPUTS.iter().enumerate() {
        let reverse = pair == 1;
        let pad = |f| path(f, reverse);
        let waiting = emu::drive_pad(&core, &rom, None, 1014, pad)?;
        let w = waiting.wram_prefix(0x3690)?;
        if w[0x3520] != 1 {
            return Err(format!(
                "pond did not start at 1014: {:02x?} / {:02x?} / {:02x?}",
                &w[0x40..0xa0],
                &w[0x3520..0x3538],
                &w[0x3670..0x3690]
            ));
        }
        shown(&waiting, "POND THOUGHT   WALK OR WAIT")?;
        let expected = scene_words::expected(dir.path(), &words.prompts[pair], &words.allowed)?;
        let mut last_sample = None;
        let mut first_word = None;
        let done = emu::drive_observed_until(
            &core,
            &rom,
            (0x368a, 2),
            34000,
            pad,
            &mut |field, w| {
                let w = w
                    .get(..0x369c)
                    .ok_or("pond controller counters unavailable")?;
                let count = u16::from_le_bytes([w[0x3670], w[0x3671]]);
                if w[0x3520] == 1 && count != 0 {
                    if last_sample.is_some_and(|prev| count != prev + 1) {
                        return Err(format!(
                            "native thought missed VBlank at field {field}: {last_sample:?} -> {count}"
                        ));
                    }
                    last_sample = Some(count);
                    if first_word.is_none()
                        && usize::from(u16::from_le_bytes([w[0x352a], w[0x352b]]))
                            == expected.ids[0]
                    {
                        first_word = Some(field);
                    }
                }
                Ok(())
            },
        )?;
        let w = done.wram_prefix(131072)?;
        let word = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
        if w[0x3520] != 2
            || w[0x3522] as usize != pair
            || w[0x3672] != 60
            || w[0x3674] != 60
            || w[0x3688..0x368a] != [1, 0]
            || word(0x3670) != word(0x369a)
            || word(0x3690) != word(0x3692)
            || word(0x3696) != 0
        {
            return Err(format!(
                "pond completion mismatch at {}: {:?} / {:?} / {:?}",
                done.frames,
                &w[0x3520..0x3538],
                &w[0x3670..0x3690],
                &w[0x40..0x90]
            ));
        }
        expected.verify(w)?;
        let line = format!(
            "{} {}",
            WORDS[usize::from(expected.ids[0] == words.allowed[1])].to_uppercase(),
            if expected.ids[1] == words.allowed[2] {
                "PLAY WHERE TWO PATHS MEET"
            } else {
                "WANT TO COME HERE AGAIN"
            }
        );
        let screen = shown(&done, &line)?;
        scene_tiles::verify_caption(
            &screen,
            24,
            if reverse {
                "FIRST CLOVER   NOW REEDS"
            } else {
                "FIRST REEDS   NOW CLOVER"
            },
        )?;
        if let Some(out) = flag_path(
            args,
            if reverse {
                "--return-capture"
            } else {
                "--capture"
            },
        ) {
            scene_tiles::publish_capture(&screen, &out)?;
        }
        if pair == 0 {
            completed = done.frames;
            late = first_word.ok_or("missing first thought word")? + 8;
        }
        reports.push(format!(
            "{} {:?} => {:?}, scores {:?}, {line}, field {}, {} pad samples, queue peak {}",
            if fixture { "fixture" } else { input_name },
            words.prompts[pair],
            expected.ids,
            expected.scores,
            done.frames,
            word(0x3670),
            word(0x3694) / 2
        ));
    }
    controls(repo, &core, &rom, &words, late, completed)?;
    Ok(format!(
        "Super TURTLE {hash}. {}. Native movement, stale-location and B cancellation, source guards, restored Mode 1 and journal store cuts passed.",
        reports.join(" | ")
    ))
}
fn controls(
    repo: &Path,
    core: &Path,
    rom: &[u8],
    words: &scene_words::Words,
    late: u32,
    completed: u32,
) -> Result<(), String> {
    // Verify that the native position reaches visible OAM during a forward pass.
    let mut positions = Vec::new();
    const LIVE_AUDIO_PREFIX: u32 = 980;
    for end in [1022, 1044] {
        let (run, av) = emu::drive_audio_window(
            core,
            rom,
            LIVE_AUDIO_PREFIX,
            end - LIVE_AUDIO_PREFIX,
            |f| {
                if (1024..=1038).contains(&f) {
                    RIGHT
                } else {
                    path(f, false)
                }
            },
            &[end - 1],
        )?;
        let w = run.wram_prefix(0x3600)?;
        let pos = usize::from(w[0x3590]);
        let screen = emu::crop_black(&av.views[0].1);
        if w[0x3520] != 1 || !crate::turtle::right_facing_turtle(&screen, pos, 1) {
            return Err(format!(
                "missing moving turtle at {pos} during native thought, field {end}"
            ));
        }
        positions.push(pos);
        if end == 1044 {
            let off = LIVE_AUDIO_PREFIX as usize;
            crate::sound::verify_windows(
                &av,
                &[
                    (999 - off, 1002 - off, 750),
                    (1007 - off, 1011 - off, 500),
                    (1026 - off, 1035 - off, 0),
                ],
            )?;
        }
    }
    if positions[0] >= positions[1] {
        return Err(format!(
            "turtle stayed still during native thought: {positions:?}"
        ));
    }
    // A note at the east log offers a thought. The whole hint fits its row.
    let offered = emu::drive_pad(core, rom, None, 960, |f| path(f, false))?;
    let screen = shown(&offered, "LAST TIME THROUGH THE REEDS")?;
    scene_tiles::verify_caption(&screen, 24, "Y THINK  START KEEP  B UNDO")?;
    let denied = emu::drive_pad(core, rom, None, 75, |f| if f == 38 { Y } else { 0 })?;
    shown(&denied, "KEEP BOTH ROUTES ON TWO DAYS")?;
    let same = emu::drive_pad(core, rom, None, 1020, |f| {
        if (586..=944).contains(&f) {
            RIGHT | R_BTN
        } else {
            path(f, false)
        }
    })?;
    shown(&same, "KEEP BOTH ROUTES ON TWO DAYS")?;
    let stale = emu::drive_pad(core, rom, None, 1140, |f| match f {
        975..=1035 => LEFT | R_BTN,
        1040..=1100 => RIGHT | R_BTN,
        1115 => Y,
        _ if f < 970 => path(f, false),
        _ => 0,
    })?;
    shown(&stale, "KEEP BOTH ROUTES ON TWO DAYS")?;
    for run in [&denied, &same, &stale] {
        let w = run.wram_prefix(0x3690)?;
        if w[0x3520] != 4 || w[0x3688] != 0 || w[0x352a..0x352e] != [0; 4] {
            return Err("false source reached the model".into());
        }
    }
    let opened = emu::drive_pad(core, rom, None, 1055, |f| {
        if f == 1039 { SELECT } else { path(f, false) }
    })?;
    shown(&opened, "FROM THE REEDS TO THE LOG")?;
    let chord = emu::drive_pad(core, rom, None, 1120, |f| {
        if f == 1039 { START | RIGHT } else { path(f, false) }
    })?;
    shown(&chord, "THOUGHT LET GO")?;
    if chord.wram_prefix(0x50)?[0x48] != 1 {
        return Err("a Start chord kept a thought while interrupting it".into());
    }
    let departed = emu::drive_pad(core, rom, None, completed + 95, |f| {
        if (completed + 5..completed + 80).contains(&f) {
            LEFT | R_BTN
        } else {
            path(f, false)
        }
    })?;
    shown(&departed, "THE MOMENT HAS PASSED")?;
    if departed.wram_prefix(0x352e)?[0x352a..0x352e] != [0; 4] {
        return Err("return retained a line after its author left".into());
    }
    for (at, depart) in [(1070, false), (late, false), (late, true)] {
        let pad = |f| {
            if depart && (at..at + 80).contains(&f) {
                LEFT | R_BTN
            } else if !depart && f == at {
                B
            } else {
                path(f, false)
            }
        };
        let stopped = emu::drive_pad(core, rom, None, at + 92, pad)?;
        shown(
            &stopped,
            if depart {
                "THE MOMENT HAS PASSED"
            } else {
                "THOUGHT LET GO"
            },
        )?;
        let w = stopped.wram_prefix(0x3690)?;
        if w[0x352a..0x352e] != [0; 4] || w[0x50] != 4 || w[0x48] != 1 {
            return Err("folded thought retained a token or altered the journal".into());
        }
    }
    let mut tracing = rom.to_vec();
    apply(&mut tracing, &bank(repo, words, true)?)?;
    crate::turtle::battery(core, rom, &tracing)?;
    saved_after_thought(core, rom, &tracing, completed)?;

    Ok(())
}

// Rebuild every cut of the second visit from the native writer after a real
// completion. Previous, successful and trace replays all begin with erased SRAM.
fn saved_after_thought(core: &Path, rom: &[u8], trace: &[u8], done: u32) -> Result<(), String> {
    let pad = |f| {
        if f == done + 24 {
            START
        } else {
            path(f, false)
        }
    };
    let mut prior = vec![255; 2048];
    emu::drive_battery(core, rom, 980, pad, &mut prior)?;
    let mut saved = vec![255; 2048];
    let run = emu::drive_battery(core, rom, done + 64, pad, &mut saved)?;
    if run.wram_prefix(0x54)?[0x50..0x54] != [5, 4, 0, 0] || saved[19..23] != [5, 4, 0, 0] {
        return Err("narrator saved text or lost an observed route".into());
    }
    let mut observed = vec![255; 2048];
    let trace = emu::drive_battery(core, trace, done + 64, pad, &mut observed)?;
    let w = trace.wram_prefix(0x734)?;
    if w[0x64] != 52 || observed != saved {
        return Err("post-thought save trace differs from the ordinary cartridge".into());
    }
    let mut cut = prior;
    for (index, &[address, value]) in w[0x71a..0x734].as_chunks::<2>().0.iter().enumerate() {
        if !(16..28).contains(&address) {
            return Err("journal store escaped its destination".into());
        }
        cut[usize::from(address)] = value;
        let mut mounted = cut.clone();
        let boot = emu::drive_battery(core, rom, 32, |_| 0, &mut mounted)?;
        let w = boot.wram_prefix(0x54)?;
        let target = if index < 12 {
            [4, 0, 0, 0]
        } else {
            [5, 4, 0, 0]
        };
        if mounted != cut || w[0x50..0x54] != target {
            return Err(format!("bad journal after thought store {index}"));
        }
    }
    if cut != saved {
        return Err("actual journal stores missed data".into());
    }
    Ok(())
}
