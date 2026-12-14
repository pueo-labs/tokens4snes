//! Replay gallery controls on one cartridge and power-cycle its actual SRAM.
use super::{Path, check_display, check_status, check_view, emu, features, fit_lighting, postcard, score};
const PAGE: usize = 1024;
const BODY: usize = 4 + 3 * 258;
const NEXT: u16 = 1 << 11;
const PREVIOUS: u16 = 1 << 10;
const OPEN: u16 = 1 << 1;
const SAVE: u16 = 1 << 9;
const START: u16 = 1 << 3;
const CLEAR: u16 = 1 << 2;
const A: u16 = 1 << 8;
const RIGHT: u16 = 1 << 7;

fn play(
    core: &Path,
    rom: &[u8],
    save: &mut [u8],
    frames: u32,
    edges: &[(u32, u16)],
) -> Result<emu::EmuRun, String> {
    emu::drive_battery(
        core,
        rom,
        frames,
        |frame| {
            edges
                .iter()
                .find(|(at, _)| (*at..*at + 3).contains(&frame))
                .map_or(0, |&(_, key)| key)
        },
        save,
    )
}

fn check(
    run: &emu::EmuRun,
    weights: &super::ShapeModel,
    text: &str,
    position: Option<(u8, u8)>,
    turn: bool,
) -> Result<(), String> {
    let cells = postcard(weights, text);
    let cool = u8::from(score(&fit_lighting(), &features(text)) >= 0);
    if run.wram.get(0x500..0x500 + 192) != Some(cells.as_slice())
        || run.wram.get(0x36) != Some(&cool)
    {
        return Err(format!(
            "gallery postcard cells or lighting differ for {text:?}"
        ));
    }
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing postcard frame")?);
    if let Some((index, count)) = position {
        let numbers = ["ONE", "TWO", "THREE"];
        let label = format!(
            "{} OF {}  L R  B BACK",
            numbers[usize::from(index)],
            numbers[usize::from(count - 1)]
        );
        let caption = shown_caption(text.as_bytes());
        check_display(
            &frame,
            &cells,
            cool,
            &[(1, 2, caption), (26, 2, label.as_bytes())],
        )
    } else {
        check_view(&frame, &cells, cool, turn)
    }
}

/// A caption longer than the 28 safe columns stops at its last space that
/// fits, or after 28 letters when it has none.
fn shown_caption(text: &[u8]) -> &[u8] {
    if text.len() <= 28 {
        return text;
    }
    let cut = (1..=28).rev().find(|&i| text[i] == b' ').unwrap_or(28);
    &text[..cut]
}

fn status(run: &emu::EmuRun, weights: &super::ShapeModel, text: &str, line: &[u8]) -> Result<(), String> {
    let cells = postcard(weights, text);
    let cool = u8::from(score(&fit_lighting(), &features(text)) >= 0);
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing postcard frame")?);
    check_status(&frame, &cells, cool, Some(line))
        .map_err(|e| format!("{} status: {e}", String::from_utf8_lossy(line)))
}

fn verify_record(page: &[u8], seq: u16, prompts: &[&str], weights: &super::ShapeModel) -> Result<(), String> {
    let crc = crate::ref_model::crc16_ccitt(&page[1..1 + BODY], 0xffff);
    if page[0] != 0xa7
        || page[1] != 1
        || page[2..4] != seq.to_le_bytes()
        || usize::from(page[4]) != prompts.len()
        || page[1 + BODY..3 + BODY] != crc.to_le_bytes()
    {
        return Err("postcard page header or CRC differs from host".into());
    }
    for (i, prompt) in prompts.iter().enumerate() {
        let at = 5 + 258 * i;
        let cells = postcard(weights, prompt);
        let cool = u8::from(score(&fit_lighting(), &features(prompt)) >= 0);
        if usize::from(page[at]) != prompt.len()
            || page[at + 1] != cool
            || page[at + 2..at + 2 + prompt.len()] != *prompt.as_bytes()
            || page[at + 66..at + 258] != *cells
        {
            return Err(format!("postcard record {i} differs from {prompt:?}"));
        }
    }
    Ok(())
}

pub(super) fn gallery_replay(
    core: &Path,
    rom: &[u8],
    weights: &super::ShapeModel,
    prompt: &str,
    turn: bool,
) -> Result<(), String> {
    // A full-sized battery from Jam can have its only reply on either page.
    for offset in [0, PAGE] {
        let mut foreign = vec![0; 2 * PAGE];
        let p = &mut foreign[offset..];
        p[..9].copy_from_slice(&[0xd5, 1, 1, 0, 2, 1, 0, 16, 3]);
        let crc = crate::ref_model::crc16_ccitt(&p[1..24], 0xffff);
        p[24..26].copy_from_slice(&crc.to_le_bytes());
        let before = foreign.clone();
        let locked = play(core, rom, &mut foreign, 70, &[(20, SAVE), (45, SAVE)])?;
        if before != foreign {
            return Err(format!("postcard changed Jam battery at page {offset}"));
        }
        status(&locked, weights, prompt, b"OTHER GAME SAVE")?;
    }
    for before in crate::turtle::pond_batteries() {
        let mut pond = before.clone();
        let locked = play(core, rom, &mut pond, 70, &[(20, SAVE), (45, SAVE)])?;
        if before != pond {
            return Err("postcard changed a pond journal".into());
        }
        status(&locked, weights, prompt, b"OTHER GAME SAVE")?;
    }
    let mut battery = vec![0xff; 2 * PAGE];
    play(core, rom, &mut battery, 70, &[(20, SAVE | 1)])?;
    if battery.iter().any(|&b| b != 0xff) {
        return Err("B and X together filed a postcard".into());
    }
    let empty = play(core, rom, &mut battery, 70, &[(20, OPEN)])?;
    status(&empty, weights, prompt, b"GALLERY EMPTY")?;
    let saved = play(core, rom, &mut battery, 70, &[(20, SAVE)])?;
    verify_record(&battery, 1, &[prompt], weights)?;
    status(&saved, weights, prompt, b"POSTCARD SAVED")?;
    // A second X on the same print files nothing and says so.
    let filed = battery.clone();
    let repeat = play(core, rom, &mut battery, 70, &[(20, SAVE)])?;
    if battery != filed {
        return Err("saving the newest postcard again changed the battery".into());
    }
    status(&repeat, weights, prompt, b"ALREADY SAVED")?;
    let first = play(core, rom, &mut battery, 78, &[(24, OPEN)])?;
    check(&first, weights, prompt, Some((0, 1)), turn)?;
    // Each fresh boot types a single letter, prints and saves it. The
    // opening print is unchanged by loading the battery.
    for (letter, page, seq) in [(0, PAGE, 2), (1, 0, 3), (2, PAGE, 4)] {
        let mut keys = vec![(24, START), (38, CLEAR)];
        for i in 0..letter {
            keys.push((50 + 12 * i, RIGHT));
        }
        keys.extend([(82, A), (96, START), (114, SAVE)]);
        if letter == 2 {
            keys.push((136, SAVE));
        }
        play(core, rom, &mut battery, 168, &keys)?;
        let cards: &[&str] = match letter {
            0 => &["A", prompt],
            1 => &["B", "A", prompt],
            _ => &["C", "B", "A"],
        };
        verify_record(&battery[page..], seq, cards, weights)?;
    }

    let clean = battery.clone();
    let held = emu::drive_battery(core, rom, 80, |f| if f >= 24 { SAVE } else { 0 }, &mut battery)?;
    let view = emu::crop_black(held.frame.as_ref().ok_or("missing full gallery prompt")?);
    let cells = postcard(weights, prompt);
    let cool = u8::from(score(&fit_lighting(), &features(prompt)) >= 0);
    check_display(&view, &cells, cool, &[
        (1, 2, b"GALLERY FULL"), (26, 2, b"X REPLACE OLDEST   B CANCEL")
    ])?;
    if battery != clean {
        return Err("holding X replaced the oldest postcard".into());
    }
    for cancel in [1, 1 | SAVE] {
        let run = play(core, rom, &mut battery, 80, &[(24, SAVE), (42, cancel)])?;
        check(&run, weights, prompt, None, turn)?;
        if battery != clean {
            return Err("cancelling replacement modified the gallery".into());
        }
    }
    // Export the actual four-save journal. Reopen the middle card alone on a
    // fresh cartridge so a wrong page, slot or generation cannot pass unnoticed.
    let mut shared = crate::save::round_trip(&clean)?;
    let opened = play(core, rom, &mut shared, 78, &[(24, OPEN)])?;
    check(&opened, weights, "B", Some((0, 1)), turn)?;
    for (keys, text, index) in [
        (vec![(24, OPEN)], "C", 0),
        (vec![(24, OPEN), (40, NEXT)], "B", 1),
        (vec![(24, OPEN), (40, NEXT), (57, NEXT), (75, NEXT)], "A", 2),
        (
            vec![(24, OPEN), (40, NEXT), (57, PREVIOUS), (75, PREVIOUS)],
            "C",
            0,
        ),
    ] {
        let run = play(core, rom, &mut battery, 94, &keys)?;
        check(&run, weights, text, Some((index, 3)), turn)?;
        crate::save::compare(&battery, usize::from(index), &emu::crop_black(
            run.frame.as_ref().ok_or("missing gallery export frame")?
        ))?;
    }
    let closed = play(
        core,
        rom,
        &mut battery,
        85,
        &[(24, OPEN), (40, NEXT), (57, 1)],
    )?;
    check(&closed, weights, prompt, None, turn)?;
    if battery != clean {
        return Err("gallery browsing modified battery".into());
    }

    // Cut a real native save at a video-frame boundary after its first
    // store invalidates the older page. Reboot using the bytes exported by
    // the emulator while the cartridge was still writing.
    let mut interrupted = None;
    for frame in 49..64 {
        let mut candidate = clean.clone();
        play(core, rom, &mut candidate, frame, &[(28, SAVE), (48, SAVE)])?;
        if candidate[0] == 0 && candidate[PAGE..] == clean[PAGE..] {
            interrupted = Some(candidate);
            break;
        }
    }
    let mut interrupted = interrupted.ok_or("missed native postcard save interruption")?;
    let recovered = play(core, rom, &mut interrupted, 76, &[(24, OPEN)])?;
    check(&recovered, weights, "C", Some((0, 3)), turn)?;
    crate::save::compare(&interrupted, 0, &emu::crop_black(
        recovered.frame.as_ref().ok_or("missing recovered gallery")?
    ))?;

    // Images model a power loss after invalidation, and after copying a
    // prefix. The final marker is a single byte; either cut must select
    // the older valid page. A committed page with a damaged cell must too.
    for fault in 0..4 {
        let mut broken = clean.clone();
        match fault {
            0 => broken[PAGE] = 0,
            1 => {
                broken[PAGE] = 0;
                broken[PAGE + 101..PAGE + 1 + BODY].fill(0xff);
            }
            2 => broken[PAGE + 71] ^= 1,
            _ => {
                broken[PAGE + 5] = 65;
                let crc = crate::ref_model::crc16_ccitt(&broken[PAGE + 1..PAGE + 1 + BODY], 0xffff);
                broken[PAGE + 1 + BODY..PAGE + 3 + BODY].copy_from_slice(&crc.to_le_bytes());
            }
        }
        let loaded = play(core, rom, &mut broken, 60, &[(24, OPEN)])?;
        check(&loaded, weights, "B", Some((0, 3)), turn)?;
        crate::save::compare(&broken, 0, &emu::crop_black(
            loaded.frame.as_ref().ok_or("missing fallback gallery")?
        ))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::shown_caption;

    #[test]
    fn long_captions_stop_at_a_word_inside_the_safe_columns() {
        assert_eq!(shown_caption(b"a bell at dawn"), b"a bell at dawn");
        assert_eq!(
            shown_caption(b"a sailboat and a pine tree at dusk"),
            b"a sailboat and a pine tree"
        );
        assert_eq!(shown_caption(&[b'A'; 40]), &[b'A'; 28]);
        assert_eq!(shown_caption(&[b'A'; 28]).len(), 28);
    }
}
