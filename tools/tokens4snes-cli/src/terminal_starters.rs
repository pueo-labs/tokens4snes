//! The three-letter seeds travel through the existing editable draft and BPE.
use super::KeyboardReplay;
use crate::emu;
use std::path::Path;

fn route<const SHOULDER: u16>(frame: u32) -> u16 {
    match frame {
        12..=21 => SHOULDER,
        32..=39 => 1 << 1, // Y copies the highlighted seed.
        65..=71 => 1 << 3,
        _ => 0,
    }
}

pub(super) const ROUTES: [KeyboardReplay; 3] = [
    ("FOG", route::<0>, 65),
    ("OWL", route::<{ 1 << 11 }>, 65),
    ("KEY", route::<{ 1 << 10 }>, 65),
];

fn browse(frame: u32) -> u16 {
    match frame {
        12..=20 | 44..=52 | 76..=84 => 1 << 1,
        28..=37 | 60..=69 | 92..=100 => 1 << 11,
        108..=116 => 1 << 10,
        124..=130 => 1,
        140..=147 => 1 << 8,
        _ => 0,
    }
}

pub(super) fn preview(core: &Path, rom: &[u8], capture: bool) -> Result<(), String> {
    for (frame, card, draft) in [
        (10, "FOG", ""),
        (24, "FOG", "FOG"),
        (40, "OWL", "FOG"),
        (56, "OWL", "OWL"),
        (88, "KEY", "KEY"),
        (104, "FOG", "KEY"),
        (120, "KEY", "KEY"),
        (151, "KEY", "KEQ"),
    ] {
        let run = emu::drive_pad(core, rom, None, frame, browse)?;
        let picture = run.frame.as_ref().ok_or("missing starter preview")?;
        emu::terminal_text_row(picture, 3, draft)?;
        emu::terminal_text_row(picture, 13, &format!("STARTER   {card}"))?;
        emu::terminal_text_row(picture, 15, "L R BROWSE   Y USE")?;
        if capture
            && frame == 40
            && core.file_name() == Some(std::ffi::OsStr::new("mesen-s_libretro.so"))
            && let Some(dir) = std::env::var_os("TOKENS4SNES_SHOT_DIR")
        {
            let hash = crate::sfc::sha256_hex(rom);
            let path = Path::new(&dir).join(format!("terminal-starters-{}.png", &hash[..12]));
            crate::scene_tiles::publish_capture(&emu::crop_black(picture), &path)?;
        }
    }
    Ok(())
}

pub(super) fn check_desk(core: &Path, desk: &[u8]) -> Result<(), String> {
    // The same Y and shoulder inputs on the separate Action Desk editor
    // leave its composer empty until the ordinary keyboard A edge.
    let run = emu::drive_pad(core, desk, None, 88, browse)?;
    let frame = run.frame.as_ref().ok_or("missing Action Desk editor")?;
    for (row, line) in [
        (3, ""),
        (4, ""),
        (13, "STATION ACTION DESK"),
        (15, "ORDER  TWO OR THREE LETTERS"),
    ] {
        emu::terminal_text_row(frame, row, line)?;
    }
    // Start on an empty draft is refused in the editor, which stays open.
    let refused = emu::drive_pad(core, desk, None, 40, |f| if (12..18).contains(&f) { START } else { 0 })?;
    if refused.wram.get(0x1f70) != Some(&0) || refused.wram.get(0x38b0) != Some(&0) {
        return Err("Action Desk accepted an empty order".into());
    }
    let frame = refused.frame.as_ref().ok_or("missing refused Action Desk order")?;
    for (row, line) in [
        (1, "A TYPE  B ERASE  START RUN"),
        (3, ""),
        (4, "ORDER NEEDS TWO LETTERS"),
    ] {
        emu::terminal_text_row(frame, row, line)?;
    }
    Ok(())
}

const A: u16 = 1 << 8;
const B: u16 = 1;
const SELECT: u16 = 1 << 2;
const START: u16 = 1 << 3;
const RIGHT: u16 = 1 << 7;
const LEFT: u16 = 1 << 6;
const DOWN: u16 = 1 << 5;
const DRAFT: [u16; 20] = [
    1 << 1,
    SELECT,
    RIGHT,
    A,
    DOWN,
    LEFT,
    A,
    RIGHT,
    RIGHT,
    RIGHT,
    RIGHT,
    RIGHT,
    RIGHT,
    RIGHT,
    RIGHT,
    A,
    A,
    SELECT,
    A,
    START,
];
const EDIT: [u16; 13] = [
    B, DOWN, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT, A, 0, START,
];

fn phrase(frame: u32) -> u16 {
    if (285..291).contains(&frame) {
        return B;
    }
    let (start, buttons): (u32, &[u16]) = if frame >= 348 {
        (348, &EDIT)
    } else {
        (12, &DRAFT)
    };
    let Some(tick) = frame.checked_sub(start) else {
        return 0;
    };
    if tick % 12 < 6 {
        buttons.get((tick / 12) as usize).copied().unwrap_or(0)
    } else {
        0
    }
}

pub(super) const PHRASE: KeyboardReplay = ("FOG WALL", phrase, 492);

pub(super) fn check_phrase(
    core: &Path,
    rom: &[u8],
    published: Option<&Path>,
    desk: bool,
) -> Result<(), String> {
    // Replace the restored eight-cell phrase with a starter at the end of this
    // editor-only route. The separate full turn resubmits the phrase instead.
    let buttons = |f| {
        if (484..490).contains(&f) {
            1 << 1
        } else {
            phrase(f)
        }
    };
    emu::drive_pad_checkpoints(
        core,
        rom,
        buttons,
        &[238, 265, 338, 358, 482, 491],
        0x25,
        |run| {
            let frame = run.frames;
            let draft = match frame {
                358 => "FOG WAL",
                491 => "FOG",
                _ => "FOG WALL",
            };
            let image = run.frame.as_ref().ok_or("missing long editor frame")?;
            if frame == 265 && desk {
                return emu::reading_page(image, draft, "", None, 0, 0);
            }
            emu::terminal_text_row(image, 3, draft)?;
            if frame == 265 {
                crate::rune::check(&emu::crop_black(image), 1)?;
                emu::terminal_text_row(image, 4, "")?;
                emu::terminal_text_row(image, 15, emu::TERMINAL_WRITING_FOOTER)?;
                emu::terminal_text_row(image, 19, "")?;
                return emu::terminal_text_row(image, 1, "WRITING  B EDIT");
            }
            // B during prefill leaves a note that the next edit retires.
            emu::terminal_text_row(image, 4, if frame == 338 { emu::TERMINAL_STOPPED } else { "" })?;
            emu::terminal_text_row(image, 1, "A TYPE  B ERASE  START RUN")?;
            emu::terminal_text_row(image, 17, "SELECT SPACE   EIGHT CELLS")?;
            if frame == 338
                && let Some(path) = published
            {
                let actual = emu::encode_png(&emu::crop_black(image))?;
                let expected = crate::sfc::read_capped(path, 1024 * 1024)?;
                if actual != expected {
                    return Err(format!(
                        "Mesen-S eight-cell editor differs from {} at field {frame}",
                        path.display()
                    ));
                }
            }
            if frame == 338
                && core.file_name() == Some(std::ffi::OsStr::new("mesen-s_libretro.so"))
                && let Some(dir) = std::env::var_os("TOKENS4SNES_SHOT_DIR")
            {
                let digest = crate::sfc::sha256_hex(rom);
                let path = Path::new(&dir).join(format!("terminal-phrase-{}.png", &digest[..12]));
                crate::scene_tiles::publish_capture(&emu::crop_black(image), &path)?;
            }
            if usize::from(run.wram_prefix(0x25)?[0x24]) != draft.len() {
                return Err(format!("editor length differs at field {frame}"));
            }
            Ok(())
        },
    )
}

/// Exercise both openings with the real keyboard path, including an
/// interrupted turn, a mode change, and return to literal text.
pub(super) fn openings(
    core: &Path,
    rom: &[u8],
    tok: &crate::ref_model::Tokenizer,
) -> Result<(), String> {
    let buttons = |f| match f {
        16..=21 => 1 << 11,
        30..=35 => 1 << 1,
        44..=49 | 200..=205 | 360..=365 => (1 << 10) | (1 << 11),
        80..=85 | 230..=235 | 390..=395 => 1 << 3,
        140..=145 | 300..=305 => 1,
        _ => 0,
    };
    emu::drive_pad_checkpoints(
        core,
        rom,
        buttons,
        &[120, 185, 270, 345, 430],
        0x3300,
        |run| {
            let frame = run.frame.as_ref().ok_or("missing opening")?;
            if matches!(run.frames, 185 | 345) {
                emu::terminal_text_row(frame, 3, "OWL")?;
                return emu::terminal_text_row(frame, 4, emu::TERMINAL_STOPPED);
            }
            let (mode, opening) = match run.frames {
                120 => (1, "The owl said, \""),
                270 => (2, "One night, a little owl"),
                _ => (0, ""),
            };
            let ids = tok.encode(if mode == 0 { "OWL" } else { opening }, true, false);
            let bytes: Vec<_> = ids
                .iter()
                .flat_map(|&id| (id as u16).to_le_bytes())
                .collect();
            let w = run.wram_prefix(0x3300)?;
            if w[0x323e] != mode
                || w[0x1f4e..0x1f50] != (ids.len() as u16).to_le_bytes()
                || w[0x3240..0x3240 + bytes.len()] != bytes
            {
                return Err(format!(
                    "opening {mode} differs from {ids:?} at field {}",
                    run.frames
                ));
            }
            emu::reading_page(frame, "OWL", opening, None, 0, 0)
        },
    )?;
    check_phrase(core, rom, None, true)
}
