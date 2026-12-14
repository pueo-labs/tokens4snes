//! Controller-selected greedy and temperature-scaled top-two terminal turns.
use super::*;

const COUNT: usize = 11;
const LABELS: [&str; 4] = [
    "X DECODE   GREEDY",
    "X DECODE   TOP TWO TEMP HALF",
    "X DECODE   TOP TWO TEMP ONE",
    "X DECODE   TOP TWO TEMP TWO",
];
const INV_TEMP: [i32; 4] = [16, 32, 16, 8];

fn pad(f: u32, mode: usize) -> u16 {
    if (12..18).contains(&f) {
        return 1 << 1;
    } // Copy the FOG starter.
    if (0..mode).any(|n| (26 + 12 * n as u32..32 + 12 * n as u32).contains(&f)) {
        return 1 << 9;
    }
    if (80..86).contains(&f) { 1 << 3 } else { 0 }
}

pub(super) fn controls(
    core: &Path,
    rom: &[u8],
    capture: Option<&Path>,
    scribe: Option<&Path>,
) -> Result<(), String> {
    emu::drive_pad_checkpoints(
        core,
        rom,
        |f| {
            if (12..18).contains(&f) {
                1 << 1
            } else if [26, 38, 50, 62].iter().any(|&n| (n..n + 6).contains(&f)) {
                1 << 9
            } else {
                0
            }
        },
        &[22, 35, 47, 59, 71],
        0x33ea,
        |run| {
            let mode = match run.frames {
                35 => 1,
                47 => 2,
                59 => 3,
                _ => 0,
            };
            let frame = run.frame.as_ref().ok_or("missing decoder editor")?;
            emu::terminal_text_row(frame, 3, "FOG")?;
            emu::terminal_text_row(frame, 19, LABELS[mode])?;
            if run.wram[0x33e8] != mode as u8 {
                return Err("terminal decode selection differs".into());
            }
            if mode == 3
                && let Some(path) = capture
            {
                crate::scene_tiles::publish_capture(&emu::crop_black(frame), path)?;
            }
            Ok(())
        },
    )?;
    let mut saw_ink = false;
    emu::drive_pad_checkpoints(
        core,
        rom,
        |f| pad(f, 0),
        &[120, 520, 820, 1150, 1450],
        0x3208,
        |run| {
            let frame = emu::crop_black(run.frame.as_ref().ok_or("missing writing screen")?);
            let count = run.wram[0x3206];
            saw_ink |= count % 2 == 1;
            crate::rune::check(&frame, 1 + usize::from(count % 2))?;
            if run.frames == 120
                && let Some(path) = scribe
            {
                crate::scene_tiles::publish_capture(&frame, path)?;
            }
            Ok(())
        },
    )?;
    if !saw_ink {
        return Err("no completed odd prompt position in writing replay".into());
    }
    Ok(())
}

struct Expected {
    ids: Vec<usize>,
    logits: Vec<i16>,
    kv: Vec<u8>,
    state: u16,
    text: String,
}
fn reference(
    model: &mut IntTransformer,
    tok: &crate::ref_model::Tokenizer,
    prompt: &[usize],
    mode: usize,
    dry: bool,
    count: usize,
) -> Result<Expected, String> {
    model.reset_cache();
    let mut ids = vec![];
    let mut history = vec![];
    let mut state = if mode == 0 { 0 } else { 0xace1 };
    let mut next = 1;
    let mut logits = Vec::new();
    let mut text = String::new();
    for pos in 0..count {
        let id = prompt.get(pos).copied().unwrap_or(next);
        history.push(id);
        logits = model.forward(id, pos);
        if pos + 1 >= prompt.len() {
            let mut scores = logits.clone();
            if dry {
                crate::decoding_eval::dry(&mut scores, &history);
            }
            (next, state) = model.sample_next(
                &scores,
                if mode == 0 { 1 } else { 2 },
                INV_TEMP[mode],
                state,
                &[],
                false,
            );
            if next != 1 && next != 2 {
                text.push_str(&tok.decode(id, next));
            }
        }
        ids.push(next);
    }
    Ok(Expected {
        ids,
        logits,
        kv: model.pack_prefix_kv(count)?,
        state,
        text,
    })
}
fn check_turn(
    run: &emu::EmuRun,
    prompt: &[usize],
    expected: &Expected,
    mode: usize,
    capacity: usize,
) -> Result<(), String> {
    verify_sequence(
        &run.wram,
        &expected.ids,
        &expected.kv,
        &expected.logits,
        prompt.len() - 1,
        0,
    )?;
    let w = run.wram_prefix(0x33ea)?;
    if w[0x33e8] != mode as u8 || u16::from_le_bytes([w[0x33e6], w[0x33e7]]) != expected.state {
        return Err("terminal mode or final LFSR differs".into());
    }
    for (i, &id) in prompt.iter().enumerate() {
        if w[0x3240 + 2 * i..0x3242 + 2 * i] != (id as u16).to_le_bytes() {
            return Err("terminal FOG tokenizer differs".into());
        }
    }
    emu::terminal_picture(
        run.frame.as_ref().ok_or("missing terminal reply")?,
        "FOG",
        &expected.text,
        expected.ids.len(),
        capacity,
    )
}
pub(super) fn fixture(
    core: &Path,
    rom: &[u8],
    tok: &crate::ref_model::Tokenizer,
    tables: &Path,
) -> Result<(), String> {
    controls(core, rom, None, None)?;
    let prompt = tok.encode("FOG", true, false);
    let expected = reference(
        &mut IntTransformer::load(tables)?,
        tok,
        &prompt,
        3,
        false,
        SYNTHETIC_POSITIONS,
    )?;
    let run = emu::drive_pad(core, rom, Some((0x10, 1)), 22000, |f| pad(f, 3))?;
    check_turn(&run, &prompt, &expected, 3, SYNTHETIC_POSITIONS)
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    use std::fmt::Write;
    let core = flag_path(args, "--core").ok_or("terminal-decode-check needs --core")?;
    let scratch = Scratch::new("terminal-decoding")?;
    convert::convert_stock(
        &repo.join("models/stories260K.bin"),
        &repo.join("models/tok512.bin"),
        scratch.path(),
        false,
        false,
    )?;
    let tok = crate::ref_model::Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let pack = layout::from_tables(scratch.path())?;
    let dispatch = crate::tools::dispatch_rows(&tok)?;
    let fast = args.iter().any(|s| s == "--fastrom");
    let dry = args.iter().any(|s| s == "--dry");
    let rom = forward_image(
        repo,
        scratch.path(),
        &pack,
        fast,
        &dispatch,
        ForwardMode::Keyboard {
            dry,
            positions: COUNT as u16,
            tokenizer: &tok,
        },
    )?;
    sfc::preflight(&rom)?;
    controls(&core, &rom, flag_path(args, "--capture").as_deref(), flag_path(args, "--scribe-capture").as_deref())?;
    if std::env::var_os("TOKENS4SNES_SHOT_DIR").is_some() {
        terminal_starters::preview(&core, &rom, true)?;
        terminal_starters::check_phrase(&core, &rom, None, false)?;
    }
    let prompt = tok.encode("FOG", true, false);
    let mut model = IntTransformer::load(scratch.path())?;
    let mut report = format!(
        "{} ROM {}, {} bytes, FOG {prompt:?}, DRY {dry}\n",
        core.display(),
        sfc::sha256_hex(&rom),
        rom.len()
    );
    let mut replies = Vec::new();
    for (mode, label) in LABELS.iter().enumerate() {
        let expected = reference(&mut model, &tok, &prompt, mode, dry, COUNT)?;
        let run = emu::drive_pad(&core, &rom, Some((0x10, 1)), 12000, |f| pad(f, mode))?;
        check_turn(&run, &prompt, &expected, mode, COUNT)?;
        writeln!(
            report,
            "{label}: {:?}, {:?}, state {:04X}, done field {}",
            &expected.ids[prompt.len() - 1..],
            expected.text,
            expected.state,
            run.frames
        )
        .unwrap();
        replies.push(expected.text.clone());
        if mode != 3 {
            continue;
        }
        let first = emu::drive_pad(
            &core,
            &rom,
            Some((0x1f46, prompt.len() as u8)),
            12000,
            |f| pad(f, mode),
        )?;
        let w = first.wram_prefix(0x33e8)?;
        if u16::from_le_bytes([w[0x33e6], w[0x33e7]]) != crate::ref_model::lfsr16_next(0xace1) {
            return Err("cancel control did not begin with one completed draw".into());
        }
        let before = emu::drive_pad(&core, &rom, None, 72, |f| pad(f, mode))?;
        let editor = before
            .frame
            .as_ref()
            .ok_or("missing editor before submission")?;
        emu::terminal_text_row(editor, 4, "")?;
        let original = emu::crop_black(editor);
        let cancel = first.frames + 14;
        let retry = cancel + 36;
        let keys = |f| {
            if (cancel..cancel + 6).contains(&f) {
                1
            } else if (retry..retry + 6).contains(&f) {
                1 << 3
            } else {
                pad(f, mode)
            }
        };
        let fields: Vec<_> = (cancel..=cancel + 10).collect();
        let mut restored = None;
        emu::drive_pad_checkpoints(&core, &rom, keys, &fields, 0x33ea, |snapshot| {
            let view = snapshot.frame.as_ref().ok_or("missing cancel frame")?;
            if emu::terminal_text_row(view, 1, "A TYPE  B ERASE  START RUN").is_ok() {
                emu::terminal_text_row(view, 3, "FOG")?;
                emu::terminal_text_row(view, 4, emu::TERMINAL_STOPPED)?;
                emu::terminal_text_row(view, 19, LABELS[3])?;
                // Only the stopped note on row 4 differs from the editor
                // before the first submission.
                let image = emu::crop_black(view);
                let (above, below) = (4 * 8 * 256, 5 * 8 * 256);
                if image.rgb.len() == original.rgb.len()
                    && image.rgb[..above] == original.rgb[..above]
                    && image.rgb[below..] == original.rgb[below..]
                {
                    restored.get_or_insert(snapshot.frames);
                }
            }
            Ok(())
        })?;
        let restored = restored.ok_or_else(|| format!("B at {cancel} failed to restore FOG within ten fields, first cursor at {}, {report}", first.frames))?;
        let repeated = emu::drive_pad(&core, &rom, Some((0x10, 1)), 22000, keys)?;
        check_turn(&repeated, &prompt, &expected, mode, COUNT)?;
        writeln!(report,"B during generation at {cancel}, editor with FOG and same setting at {restored}, retry at {retry}, identical reply at {}",repeated.frames).unwrap();
    }
    if replies[1] == replies[3] {
        return Err(format!(
            "FOG fixture does not distinguish temperature endpoints: {report}"
        ));
    }
    Ok(report)
}
