//! Validate sixteen new stock top-two draws after power-off and one player override.
use super::*;
const COUNT: usize = 20;
const SPLIT: usize = 4;

struct Reference {
    inputs: Vec<usize>,
    decisions: Vec<usize>,
    states: Vec<u16>,
    logits: Vec<i16>,
    cache: Vec<u8>,
    proposed: usize,
    other: usize,
}

fn reference(tables: &Path, prompt: &[usize], swap: bool) -> Result<Reference, String> {
    let mut model = IntTransformer::load(tables)?;
    let mut r = Reference {
        inputs: Vec::new(),
        decisions: Vec::new(),
        states: Vec::new(),
        logits: Vec::new(),
        cache: Vec::new(),
        proposed: 0,
        other: 0,
    };
    let mut next = 1;
    let mut state = 0xace1;
    for pos in 0..COUNT {
        let id = prompt.get(pos).copied().unwrap_or(next);
        r.inputs.push(id);
        r.logits = model.forward(id, pos);
        if pos + 1 >= prompt.len() {
            (next, state) = model.sample_next(&r.logits, 2, 16, state, &[], false);
            if pos == SPLIT {
                let mut rows: Vec<_> = (0..512).collect();
                rows.sort_by_key(|&i| (std::cmp::Reverse(r.logits[i]), i));
                r.proposed = next;
                r.other = if next == rows[0] {
                    rows[1]
                } else if next == rows[1] {
                    rows[0]
                } else {
                    return Err("sample outside top two".into());
                };
                if swap {
                    next = r.other;
                }
            }
        }
        r.decisions.push(next);
        r.states.push(state);
    }
    r.cache = model.pack_prefix_kv(COUNT)?;
    Ok(r)
}

fn word(r: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([r[at], r[at + 1]])
}

fn verify(r: &emu::EmuRun, expected: &Reference, route: u16) -> Result<(), String> {
    let w = r.wram_prefix(0x1ec00)?;
    if word(w, 0x3700) != route || word(w, 0x1f46) != 20 {
        return Err("long radio did not finish the requested cold route".into());
    }
    verify_cached_positions(w, &expected.cache, COUNT)?;
    for i in 0..COUNT {
        if usize::from(word(w, 0x3800 + i * 2)) != expected.inputs[i]
            || i >= 2 && usize::from(word(w, 0x3000 + i * 2)) != expected.decisions[i]
            || i >= SPLIT && word(w, 0x3840 + i * 2) != expected.states[i]
        {
            return Err(format!(
                "long radio ID/state differs at position {i} on route {route}"
            ));
        }
    }
    if expected
        .logits
        .iter()
        .enumerate()
        .any(|(i, &v)| word(w, 0x1800 + i * 2) as i16 != v)
    {
        return Err("long radio final logits differ".into());
    }
    Ok(())
}

// The dock shows the two filed pieces and all sixteen new draws in full.
fn verify_dock(
    r: &emu::EmuRun,
    expected: &Reference,
    tok: &crate::ref_model::Tokenizer,
) -> Result<Vec<String>, String> {
    if r.wram.get(0x3740) != Some(&7) {
        return Err("long route left the dock before its copy was read".into());
    }
    let frame = emu::crop_black(r.frame.as_ref().ok_or("missing long dock frame")?);
    crate::scene_tiles::verify_caption(&frame, 18, "RADIO COPY")?;
    let lines = radio_lines(&radio_pieces(tok, &expected.decisions[2..]));
    let shown: usize = lines.iter().map(String::len).sum();
    let total: usize = radio_pieces(tok, &expected.decisions[2..])
        .iter()
        .map(String::len)
        .sum();
    if shown + lines.len() < total {
        return Err(format!("long radio copy is cut off: {lines:?}"));
    }
    verify_radio_copy(&frame, &lines)?;
    Ok(lines)
}

pub(super) fn check(
    core: &Path,
    rom: &[u8],
    tables: &Path,
    prompt: &[usize],
    tok: &crate::ref_model::Tokenizer,
    args: &[String],
) -> Result<String, String> {
    let accepted = reference(tables, prompt, false)?;
    let switched = reference(tables, prompt, true)?;
    if accepted.cache == switched.cache
        || accepted.decisions[SPLIT + 1..] == switched.decisions[SPLIT + 1..]
    {
        return Err("first radio choice did not change subsequent output".into());
    }
    let collect = |f: u32| {
        if f < 2250 && (10..16).contains(&(f % 40)) {
            1 << 8
        } else {
            0
        }
    };
    let resume = |f| if (12..18).contains(&f) { 1 << 3 } else { 0 };
    let mut battery = vec![0xff; 2048];
    let filed = emu::drive_battery(core, rom, 2250, collect, &mut battery)?;
    if word(&filed.wram, 0x3740) != 4
        || word(&battery, 44) != accepted.states[SPLIT - 1]
        || (0..=SPLIT).any(|i| usize::from(word(&battery, 34 + 2 * i)) != accepted.inputs[i])
        || battery[56..].iter().any(|&v| v != 0xff)
    {
        return Err("long radio checkpoint differs".into());
    }
    let saved = battery.clone();
    let mut receipt = saved.clone();
    receipt[52..54].copy_from_slice(&0xd17eu16.to_le_bytes());
    receipt.copy_within(46..48, 54);
    super::waltz::from_receipt(core, rom, &receipt)?;
    let first = emu::drive_battery_until(core, rom, (0x3740, 11), 4500, resume, &mut battery)?;
    let visible = emu::drive_battery(core, rom, first.frames + 5, resume, &mut battery)?;
    let view = emu::crop_black(visible.frame.as_ref().ok_or("missing radio reply menu")?);
    // A lone space is named. Every other piece is quoted, so a leading
    // space stays visible, and sits indented on its own row.
    let piece_name = |id| {
        let text = String::from_utf8(lettering(&tok.decode(0, id))).unwrap();
        if text == " " {
            "    SPACE".to_string()
        } else {
            format!("    \"{}\"", text.chars().take(22).collect::<String>())
        }
    };
    for (row, text) in [
        (14, "SEND YOUR RADIO REPLY".to_string()),
        (16, "A   SEND SAMPLED PIECE".to_string()),
        (18, piece_name(accepted.proposed)),
        (20, "X   SEND OTHER PIECE".to_string()),
        (22, piece_name(accepted.other)),
    ] {
        crate::scene_tiles::verify_caption(&view, row, &text)?;
    }
    if word(&visible.wram, 0x3750) as usize != accepted.proposed
        || word(&visible.wram, 0x3752) as usize != accepted.other
        || battery != saved
    {
        return Err(
            "displaying reply choices altered the save or read the wrong classifier rows".into(),
        );
    }
    let mut blank = vec![0xff; 2048];
    let fresh = emu::drive_battery_until(
        core,
        rom,
        (0x3740, 7),
        22000,
        |f| {
            if (2260..2268).contains(&f) {
                1 << 3
            } else if f > 2500 && (10..16).contains(&(f % 40)) {
                1 << 8
            } else {
                collect(f)
            }
        },
        &mut blank,
    )?;
    verify(&fresh, &accepted, 0)?;
    if blank != saved {
        return Err("live and power-off filings differ".into());
    }
    let mut finishes = Vec::new();
    let mut copies = Vec::new();
    for (key, oracle) in [(1 << 8, &accepted), (1 << 9, &switched)] {
        let answer = first.frames + 12;
        let run = emu::drive_battery_until(
            core,
            rom,
            (0x3740, 7),
            22000,
            |f| {
                if (answer..answer + 8).contains(&f) {
                    key
                } else {
                    resume(f)
                }
            },
            &mut battery,
        )?;
        verify(&run, oracle, 1)?;
        // The dock page is drawn during the field that set it. Read it later.
        let shown = emu::drive_battery(
            core,
            rom,
            run.frames + 5,
            |f| {
                if (answer..answer + 8).contains(&f) {
                    key
                } else {
                    resume(f)
                }
            },
            &mut saved.clone(),
        )?;
        copies.push(verify_dock(&shown, oracle, tok)?.join(" / "));
        if battery != saved {
            return Err("radio choice changed the filed route".into());
        }
        finishes.push(run.frames);
    }
    if let Some(out) = flag_path(args, "--capture") {
        crate::scene_tiles::publish_capture(&view, &out)?;
    }
    Ok(format!(
        "stock long Ferry Post {}: 16 subsequent IDs {:?}, states {:?}, first A {} / X {}, switched IDs {:?}, 6800 KV bytes and 512 final logits on each path; first controllable reply field {}, uninterrupted dock {}, restored docks {:?}, dock copy A {:?} / X {:?}; ROM {}",
        core.display(),
        &accepted.decisions[SPLIT..],
        &accepted.states[SPLIT..],
        accepted.proposed,
        accepted.other,
        &switched.decisions[SPLIT..],
        first.frames,
        fresh.frames,
        finishes,
        copies[0],
        copies[1],
        sfc::sha256_hex(rom)
    ))
}
