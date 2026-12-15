//! Exact commit-frame B-cancel replays (#101) and controller regressions (#102).
//!
//! Runs model-free synthetic and authored cartridges on any libretro core
//! (Snes9x and Mesen-S in CI) to prove:
//! - B pressed on the exact token-commit frame or either neighboring frame
//!   never splits WRAM receipts, transcripts, or battery state across all five
//!   live cartridges (Terminal, Midnight Signal live, Action Desk, Notice Board
//!   live, and Ferry Post).
//! - Buttons held through power-on or generation completion never fire on
//!   screen entry, and two-button chords work in either press order.

use super::*;
use crate::ref_model::{Tokenizer, crc16_update_token};

const B_BTN: u16 = 1;
const Y_BTN: u16 = 1 << 1;
const START_BTN: u16 = 1 << 3;
const LEFT_BTN: u16 = 1 << 6;
const RIGHT_BTN: u16 = 1 << 7;
const A_BTN: u16 = 1 << 8;
const X_BTN: u16 = 1 << 9;
const L_BTN: u16 = 1 << 10;
const R_BTN: u16 = 1 << 11;

fn word(w: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([w[off], w[off + 1]])
}

fn synthetic_terminal_vocab() -> Tokenizer {
    let mut vocab: Vec<_> = (0..512)
        .map(|i| format!("ring {i} bell ").into_bytes())
        .collect();
    vocab[0] = b"ring the bell three times. ".to_vec();
    for (id, text) in [(400, " "), (401, "A"), (402, "S"), (403, "  ")] {
        vocab[id] = text.as_bytes().to_vec();
    }
    Tokenizer {
        vocab,
        scores: vec![1.0; 512],
    }
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("controls-check needs --core")?;
    let scratch = Scratch::new("controls-check")?;
    let pack = synthetic_pack(scratch.path())?;
    let lines = [
        check_terminal_cancel_and_boot(repo, scratch.path(), &pack, &core)?,
        check_midnight_cancel_and_held(repo, scratch.path(), &pack, &core)?,
        check_action_desk_cancel_and_held(repo, scratch.path(), &pack, &core)?,
        check_notice_cancel_and_held(repo, &core)?,
        check_ferry_cancel(repo, scratch.path(), &pack, &core)?,
        check_chat_cast_chords(repo, scratch.path(), &pack, &core)?,
        check_runes_desk_chords(repo, scratch.path(), &pack, &core)?,
        check_composer_held_b(repo, &core)?,
    ];
    Ok(lines.join("\n"))
}

/// Terminal (#101 + #102): exact commit-frame B cancel at first and final token,
/// plus held A / Start at power-on.
fn check_terminal_cancel_and_boot(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    const POSITIONS: usize = 6;
    let tok = synthetic_terminal_vocab();
    let rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Keyboard {
            dry: false,
            positions: POSITIONS as u16,
            tokenizer: &tok,
        },
    )?;
    sfc::preflight(&rom)?;

    // #102: buttons held at power-on must be ignored until released and pressed fresh.
    let held_a = emu::drive_pad(core, &rom, None, 20, |f| if f < 20 { A_BTN } else { 0 })?;
    let w = held_a.wram_prefix(0x25)?;
    if w[0x24] != 0 || w[0x10] != 0 {
        return Err("terminal accepted A held through power-on".into());
    }
    let frame = held_a.frame.as_ref().ok_or("missing held-A terminal frame")?;
    emu::terminal_text_row(frame, 3, "")?;
    let fresh_a = emu::drive_pad(
        core,
        &rom,
        None,
        38,
        |f| if f < 20 || (26..31).contains(&f) { A_BTN } else { 0 },
    )?;
    if fresh_a.wram_prefix(0x25)?[0x24] != 1 {
        return Err("terminal missed fresh A after power-on release".into());
    }
    emu::terminal_text_row(fresh_a.frame.as_ref().ok_or("missing fresh-A frame")?, 3, "Q")?;

    let held_start = emu::drive_pad(core, &rom, None, 20, |f| if f < 20 { START_BTN } else { 0 })?;
    let frame = held_start.frame.as_ref().ok_or("missing held-Start frame")?;
    emu::terminal_text_row(frame, 1, "A TYPE  B ERASE  START RUN")?;
    emu::terminal_text_row(frame, 4, "")?;

    // Reference forward pass for prompt "AS".
    let prompt = tok.encode("AS", true, false);
    if prompt.len() != 4 {
        return Err(format!("expected 4 prompt IDs for AS, got {}", prompt.len()));
    }
    let mut model = IntTransformer::load(tables)?;
    let mut ids = Vec::new();
    let mut crcs = Vec::new();
    let mut crc = 0xffffu16;
    let mut next = 1usize;
    for pos in 0..POSITIONS {
        let input = prompt.get(pos).copied().unwrap_or(next);
        let logits = model.forward(input, pos);
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        if pos + 1 >= prompt.len() {
            crc = crc16_update_token(crc, next as u16);
        }
        ids.push(next);
        crcs.push(crc);
    }

    // Measure exact commit fields T_first (SEQ_POS -> 4) and T_final ($10 -> 1).
    let mut saw_running = false;
    let mut t_first = None;
    let ref_run = emu::drive_observed_until(
        core,
        &rom,
        (0x10, 1),
        6000,
        editor_buttons,
        &mut |frame, ram| {
            if frame <= 115 {
                return Ok(());
            }
            let pos = word(ram, 0x1f46);
            if pos < 4 {
                saw_running = true;
            } else if saw_running && t_first.is_none() && pos == 4 {
                t_first = Some(frame);
            }
            Ok(())
        },
    )?;
    let t_first = t_first.ok_or("never observed first terminal token commit")?;
    let t_final = ref_run.frames;

    // Bracket exact first-token commit: snapshot at T_first-8 and test every
    // frame in [T_first-5, T_first+2] for atomic WRAM/editor state.
    let mut first_cancelled_before = false;
    let mut first_committed = false;
    let first_ks: Vec<u32> = (t_first.saturating_sub(5)..=t_first + 2).collect();
    let first_closures: Vec<Box<dyn Fn(u32) -> u16>> = first_ks
        .iter()
        .map(|&k| Box::new(move |f| if (k..k + 6).contains(&f) { B_BTN } else { editor_buttons(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let first_forks: Vec<(u32, &dyn Fn(u32) -> u16)> = first_closures
        .iter()
        .map(|c| (t_first + 42, c.as_ref()))
        .collect();
    let first_runs = emu::drive_forks(core, &rom, None, t_first.saturating_sub(8), editor_buttons, &first_forks)?;
    for (&k, (run, _)) in first_ks.iter().zip(first_runs) {
        let w = run.wram_prefix(0x3210)?;
        let frame = run.frame.as_ref().ok_or("missing first-commit cancel frame")?;
        if w[0x3205] != 1 || w[0x10] != 0 || word(w, 0x1f70) != 2 || &w[0x1f72..0x1f74] != b"AS" {
            return Err(format!(
                "terminal first-commit B@{k} broke cancel or draft: flag={} done={} len={}",
                w[0x3205], w[0x10], word(w, 0x1f70)
            ));
        }
        emu::terminal_text_row(frame, 3, "AS")?;
        emu::terminal_text_row(frame, 4, emu::TERMINAL_STOPPED)?;
        let pos = word(w, 0x1f46);
        let pieces = word(w, 0x1f42);
        let got_crc = word(w, 0x1f4c);
        // edit_entry clears $1f42 upon returning to the editor.
        if pieces != 0 {
            return Err(format!("terminal returned to editor with nonzero piece count {pieces} at B@{k}"));
        }
        match pos {
            3 => {
                if got_crc != 0xffff {
                    return Err(format!(
                        "terminal first-commit split at B@{k}: pos=3 crc={got_crc:04x}"
                    ));
                }
                first_cancelled_before = true;
            }
            4 => {
                if word(w, 0x1f50 + 6) != ids[3] as u16
                    || got_crc != crcs[3]
                    || word(w, 0x2080 + 6) != crcs[3]
                {
                    return Err(format!(
                        "terminal first-commit split at B@{k}: pos=4 id={} crc={got_crc:04x}",
                        word(w, 0x1f50 + 6)
                    ));
                }
                first_committed = true;
            }
            other => {
                return Err(format!("unexpected terminal SEQ_POS {other} at B@{k} (T_first={t_first})"));
            }
        }
    }
    if !first_cancelled_before || !first_committed {
        return Err(format!(
            "terminal first-commit window around {t_first} did not straddle boundary (before={first_cancelled_before}, after={first_committed})"
        ));
    }

    // Bracket exact final-token commit with held B (f >= k):
    // either clean cancel before final commit, or clean final commit where held B
    // stays on the completed reply without STOPPED (or fresh B after idle opens editor
    // without STOPPED).
    let mut final_cancelled = false;
    let mut final_committed_held = false;
    let final_ks: Vec<u32> = (t_final.saturating_sub(5)..=t_final + 2).collect();
    let final_closures: Vec<Box<dyn Fn(u32) -> u16>> = final_ks
        .iter()
        .map(|&k| Box::new(move |f| if f >= k { B_BTN } else { editor_buttons(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let final_forks: Vec<(u32, &dyn Fn(u32) -> u16)> = final_closures
        .iter()
        .map(|c| (t_final + 18, c.as_ref()))
        .collect();
    let final_runs = emu::drive_forks(core, &rom, None, t_final.saturating_sub(8), editor_buttons, &final_forks)?;
    for (&k, (run, _)) in final_ks.iter().zip(final_runs) {
        let w = run.wram_prefix(0x3210)?;
        let frame = run.frame.as_ref().ok_or("missing final-commit cancel frame")?;
        let pos = word(w, 0x1f46);
        if w[0x10] == 0 {
            if w[0x3205] != 1
                || pos != 5
                || word(w, 0x1f42) != 0
                || word(w, 0x1f4c) != crcs[4]
                || word(w, 0x1f70) != 2
                || &w[0x1f72..0x1f74] != b"AS"
            {
                return Err(format!(
                    "terminal final-commit split on cancel at B@{k}: flag={} pos={pos} pieces={} crc={:04x}",
                    w[0x3205], word(w, 0x1f42), word(w, 0x1f4c)
                ));
            }
            emu::terminal_text_row(frame, 3, "AS")?;
            emu::terminal_text_row(frame, 4, emu::TERMINAL_STOPPED)?;
            final_cancelled = true;
        } else {
            let pieces = word(w, 0x1f42);
            if w[0x3205] != 0
                || pos != 6
                || word(w, 0x1f4c) != crcs[5]
                || (3..6).any(|p| word(w, 0x1f50 + 2 * p) != ids[p] as u16)
            {
                return Err(format!(
                    "terminal final-commit split on commit at B@{k}: flag={} pos={pos} pieces={pieces} crc={:04x}",
                    w[0x3205], word(w, 0x1f4c)
                ));
            }
            // Must NEVER display STOPPED after a completed turn.
            if emu::terminal_text_row(frame, 4, emu::TERMINAL_STOPPED).is_ok() {
                return Err(format!("terminal showed STOPPED after committed turn at B@{k}"));
            }
            if emu::terminal_text_row(frame, 1, "A TYPE  B ERASE  START RUN").is_ok() {
                // Fresh B after inspect_controls polled idle returned to the editor cleanly.
                if pieces != 0 {
                    return Err(format!("terminal B EDIT left pieces={pieces} at B@{k}"));
                }
                emu::terminal_text_row(frame, 3, "AS")?;
                emu::terminal_text_row(frame, 4, "")?;
            } else {
                // Held B during commit stayed on the completed reply screen.
                if pieces != 3 {
                    return Err(format!("terminal completed reply had pieces={pieces} at B@{k}"));
                }
                final_committed_held = true;
            }
        }
    }
    if !final_cancelled || !final_committed_held {
        return Err(format!(
            "terminal final-commit window around {t_final} did not straddle boundary (cancel={final_cancelled}, held_commit={final_committed_held})"
        ));
    }
    Ok(format!(
        "Terminal: held A/Start ignored at boot; B straddled first commit ({t_first}) and final commit ({t_final}) atomically"
    ))
}

/// Midnight Signal live (#101 + #102): exact commit-frame B cancel and held X across completion.
fn check_midnight_cancel_and_held(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    let prompt = [1, 31, 257, 400];
    let generated = 4usize;
    let model_sha = sfc::sha256_hex(&pack.image);
    let mut model = IntTransformer::load(tables)?;
    let mut ids = Vec::new();
    let mut next = 1usize;
    for pos in 0..prompt.len() + generated - 1 {
        let logits = model.forward(prompt.get(pos).copied().unwrap_or(next), pos);
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
    }
    let prefix_cache = model.pack_prefix_kv(prompt.len())?;
    let blob = crate::prefix::scene_blob(&prompt, prefix_cache, &model_sha)?;
    let tok = Tokenizer {
        vocab: vec![b"the sea.".to_vec(); 512],
        scores: vec![1.0; 512],
    };
    let script = RadioScript {
        cold_prefix: false,
        repo,
        tokenizer: &tok,
        language: Language::English,
        cutoffs: &[],
    };
    let rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Resident {
            positions: (prompt.len() + generated - 1) as u16,
            prompt: &prompt,
            blob: &blob,
            model_sha: &model_sha,
            night: Some(script),
        },
    )?;
    sfc::preflight(&rom)?;

    // Reference run to find exact final commit field (VOICE == 2 / $10 == 1).
    let mut t_voice = None;
    let ref_run = emu::drive_observed_until(
        core,
        &rom,
        (0x10, 1),
        12000,
        crate::midnight::listen_buttons,
        &mut |frame, ram| {
            if frame > 75 && t_voice.is_none() && ram.get(0x3304) == Some(&2) {
                t_voice = Some(frame);
            }
            Ok(())
        },
    )?;
    let t_final = t_voice.unwrap_or(ref_run.frames);
    let expected_ids = &ids[prompt.len() - 1..];
    let mut prev = *prompt.last().ok_or("empty midnight prompt")?;
    let mut text = String::new();
    for &id in expected_ids {
        if id != 1 && id != 2 {
            text.push_str(&tok.decode(prev, id));
        }
        prev = id;
    }
    let shown: String = text.chars().take(23).collect();
    let expected_caption = if shown.trim().is_empty() {
        "NO LINE RECEIVED".to_string()
    } else {
        format!("LIVE {shown}")
    };

    // Snapshot once before the window for #102 (held X) and #101 (B around T_final).
    let midnight_ks: Vec<u32> = (t_final.saturating_sub(6)..=t_final + 2).collect();
    let held_x_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if f >= t_final.saturating_sub(10) { X_BTN } else { crate::midnight::listen_buttons(f) }
    });
    let b_fns: Vec<Box<dyn Fn(u32) -> u16>> = midnight_ks
        .iter()
        .map(|&k| Box::new(move |f| if (k..k + 6).contains(&f) { B_BTN } else { crate::midnight::listen_buttons(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let mut forks: Vec<(u32, &dyn Fn(u32) -> u16)> = vec![(t_final + 25, held_x_fn.as_ref())];
    forks.extend(b_fns.iter().map(|c| (t_final + 24, c.as_ref())));
    let mut results = emu::drive_forks(core, &rom, None, t_final.saturating_sub(12), crate::midnight::listen_buttons, &forks)?;
    let (held_x, _) = results.remove(0);
    let w = held_x.wram_prefix(0x33e0)?;
    if w[0x3304] != 2 || word(w, 0x0302) != 1 || w[0x10] != 1 {
        return Err(format!(
            "Midnight live re-triggered on held X: voice={} epoch={} done={}",
            w[0x3304], word(w, 0x0302), w[0x10]
        ));
    }

    // #101: B around exact final commit frame.
    let mut saw_cancel = false;
    let mut saw_commit = false;
    for (&k, (run, _)) in midnight_ks.iter().zip(results) {
        let w = run.wram_prefix(0x33e0)?;
        let frame = emu::crop_black(run.frame.as_ref().ok_or("missing midnight cancel frame")?);
        match w[0x3304] {
            3 => {
                if w[0x10] != 0
                    || word(w, 0x0300) != 5
                    || word(w, 0x33c8) != 0
                    || word(w, 0x3306) != 0
                    || w[0x3340..0x3370].iter().any(|&b| b != 0)
                {
                    return Err(format!(
                        "Midnight cancel split at B@{k}: done={} rt={} air={} len={}",
                        w[0x10], word(w, 0x0300), word(w, 0x33c8), word(w, 0x3306)
                    ));
                }
                Language::English.check(&frame, 19, "RELAY SKIPPED")?;
                saw_cancel = true;
            }
            2 => {
                if w[0x10] != 1
                    || w[0x3205] != 0
                    || word(w, 0x0300) != 4
                    || usize::from(word(w, 0x33c8)) != generated
                    || expected_ids
                        .iter()
                        .enumerate()
                        .any(|(i, &id)| usize::from(word(w, 0x33d0 + 2 * i)) != id)
                {
                    return Err(format!(
                        "Midnight commit split at B@{k}: done={} flag={} rt={} air={}",
                        w[0x10], w[0x3205], word(w, 0x0300), word(w, 0x33c8)
                    ));
                }
                Language::English.check(&frame, 19, &expected_caption)?;
                saw_commit = true;
            }
            other => {
                return Err(format!("unexpected Midnight VOICE {other} at B@{k} (T_final={t_final})"));
            }
        }
    }
    if !saw_cancel || !saw_commit {
        return Err(format!(
            "Midnight final-commit window around {t_final} did not straddle boundary (cancel={saw_cancel}, commit={saw_commit})"
        ));
    }
    Ok(format!(
        "Midnight Signal live: held X ignored on completion; B straddled final commit ({t_final}) atomically"
    ))
}

/// Action Desk (#101 + #102): exact proposal-commit B cancel and held A across arrival.
fn check_action_desk_cancel_and_held(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    let tok = synthetic_terminal_vocab();
    let prompt = tok.encode("AS", true, false);
    let mut model = IntTransformer::load(tables)?;
    let (base, _) = crate::tools::prefill(&mut model, &prompt)?;
    let mut ranked: Vec<_> = (0..512).collect();
    ranked.sort_by_key(|&i| base[i]);
    let legal = [ranked[511], ranked[0], ranked[1], ranked[2], ranked[3]];
    let actions = legal.map(|id| vec![400, id, 17, 7, 399, 300]);
    let rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &legal,
        ForwardMode::ActionDesk {
            policy: None,
            tokenizer: &tok,
            actions: &actions,
        },
    )?;
    sfc::preflight(&rom)?;

    let ref_run = emu::drive_pad(core, &rom, Some((0x38b0, 1)), 10_000, editor_buttons)?;
    let t_prop = ref_run.frames;

    // Snapshot once at T_prop-12 for #102 (held A + fresh A) and #101 (B around T_prop).
    let desk_ks: Vec<u32> = (t_prop.saturating_sub(5)..=t_prop + 2).collect();
    let held_a_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if f >= t_prop.saturating_sub(10) { A_BTN } else { editor_buttons(f) }
    });
    let rel_a_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if (t_prop.saturating_sub(10)..t_prop + 20).contains(&f)
            || (t_prop + 28..t_prop + 34).contains(&f)
        {
            A_BTN
        } else {
            editor_buttons(f)
        }
    });
    let b_fns: Vec<Box<dyn Fn(u32) -> u16>> = desk_ks
        .iter()
        .map(|&k| Box::new(move |f| if f >= k { B_BTN } else { editor_buttons(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let mut forks: Vec<(u32, &dyn Fn(u32) -> u16)> = vec![
        (t_prop + 20, held_a_fn.as_ref()),
        (t_prop + 42, rel_a_fn.as_ref()),
    ];
    forks.extend(b_fns.iter().map(|c| (t_prop + 20, c.as_ref())));
    let mut results = emu::drive_forks(core, &rom, None, t_prop.saturating_sub(12), editor_buttons, &forks)?;
    let (held_a, _) = results.remove(0);
    let (released_then_a, _) = results.remove(0);
    let w = held_a.wram_prefix(0x38c0)?;
    if w[0x38b0] != 1 || w[0x38b2] != 0 {
        return Err(format!(
            "Action Desk auto-accepted held A: state={} obs={}",
            w[0x38b0], w[0x38b2]
        ));
    }
    let frame = held_a.frame.as_ref().ok_or("missing held-A Action Desk frame")?;
    emu::terminal_text_row(frame, 15, "A  ACCEPT   B  EDIT")?;
    let w = released_then_a.wram_prefix(0x38c0)?;
    if w[0x38b0] != 2 || w[0x38b2] != 1 {
        return Err("Action Desk did not accept fresh A after release".into());
    }

    // #101: held B starting at k around T_prop.
    let mut saw_cancel = false;
    let mut saw_proposal = false;
    for (&k, (run, _)) in desk_ks.iter().zip(results) {
        let w = run.wram_prefix(0x38c0)?;
        let frame = run.frame.as_ref().ok_or("missing Action Desk cancel frame")?;
        match w[0x38b0] {
            0 => {
                if w[0x38b2] != 0 || word(w, 0x1f70) != 2 || &w[0x1f72..0x1f74] != b"AS" {
                    return Err(format!(
                        "Action Desk editor split at B@{k}: flag={} obs={} len={}",
                        w[0x3205], w[0x38b2], word(w, 0x1f70)
                    ));
                }
                emu::terminal_text_row(frame, 3, "AS")?;
                if w[0x3205] == 1 {
                    emu::terminal_text_row(frame, 4, emu::TERMINAL_STOPPED)?;
                    saw_cancel = true;
                } else {
                    // Fresh B after action_panel polled idle returned to editor cleanly without STOPPED.
                    emu::terminal_text_row(frame, 4, "")?;
                }
            }
            1 => {
                if w[0x3205] != 0 || w[0x38b2] != 0 || w[0x381c] != 0 {
                    return Err(format!(
                        "Action Desk proposal split at B@{k}: flag={} obs={} win={}",
                        w[0x3205], w[0x38b2], w[0x381c]
                    ));
                }
                if emu::terminal_text_row(frame, 4, emu::TERMINAL_STOPPED).is_ok() {
                    return Err(format!("Action Desk showed STOPPED on committed proposal at B@{k}"));
                }
                if emu::terminal_text_row(frame, 15, "A  ACCEPT   B  EDIT").is_ok() {
                    saw_proposal = true;
                }
            }
            other => {
                return Err(format!("unexpected Action Desk state {other} at B@{k} (T_prop={t_prop})"));
            }
        }
    }
    if !saw_cancel || !saw_proposal {
        return Err(format!(
            "Action Desk commit window around {t_prop} did not straddle boundary (cancel={saw_cancel}, proposal={saw_proposal})"
        ));
    }
    Ok(format!(
        "Action Desk: held A ignored on proposal arrival; B straddled proposal commit ({t_prop}) atomically"
    ))
}

/// Notice Board live (#101 + #102): exact rumor-commit B cancel and held Right across arrival.
fn check_notice_cancel_and_held(repo: &Path, core: &Path) -> Result<String, String> {
    let dir = Scratch::new("notice-controls")?;
    let context = notice_live::notice_context::read(repo)?;
    let (rom, words) = notice_live::cartridge(repo, repo, dir.path(), true, &context)?;
    let expected = scene_words::expected(dir.path(), &words.prompts[0], &words.allowed)?;
    let expected_line = format!(
        "{} {} THE KETTLE BY MIRA",
        notice_live::WORDS[usize::from(expected.ids[0] == words.allowed[1])].to_uppercase(),
        notice_live::WORDS[2 + usize::from(expected.ids[1] == words.allowed[3])].to_uppercase()
    );
    let pad = |f: u32| match f {
        8..=11 | 92..=95 => X_BTN,
        20..=23 => LEFT_BTN,
        32..=35 | 68..=71 => A_BTN,
        48..=51 => RIGHT_BTN,
        _ => 0,
    };

    let ref_run = emu::drive_pad(core, &rom, Some((0x3520, 2)), 12_000, pad)?;
    let t_rumor = ref_run.frames;

    // Snapshot once at T_rumor-12 for #102 (held Right) and #101 (B around T_rumor).
    let notice_ks: Vec<u32> = (t_rumor.saturating_sub(6)..=t_rumor + 2).collect();
    let held_r_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if f >= t_rumor.saturating_sub(10) { RIGHT_BTN } else { pad(f) }
    });
    let b_fns: Vec<Box<dyn Fn(u32) -> u16>> = notice_ks
        .iter()
        .map(|&k| Box::new(move |f| if (k..k + 6).contains(&f) { B_BTN } else { pad(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let mut forks: Vec<(u32, &dyn Fn(u32) -> u16)> = vec![(t_rumor + 20, held_r_fn.as_ref())];
    forks.extend(b_fns.iter().map(|c| (t_rumor + 20, c.as_ref())));
    let mut results = emu::drive_forks(core, &rom, None, t_rumor.saturating_sub(12), pad, &forks)?;
    let (held_right, _) = results.remove(0);
    let w = held_right.wram_prefix(0x3530)?;
    if w[0x1240] != 0 || w[0x3520] != 2 {
        return Err(format!(
            "Notice Board live moved cursor on held Right: board={} state={}",
            w[0x1240], w[0x3520]
        ));
    }
    notice_live::check_line(&held_right, &expected_line)?;

    // #101: B around exact rumor completion frame.
    let mut saw_cancel = false;
    let mut saw_commit = false;
    let id_bytes = [
        (expected.ids[0] as u16).to_le_bytes()[0],
        (expected.ids[0] as u16).to_le_bytes()[1],
        (expected.ids[1] as u16).to_le_bytes()[0],
        (expected.ids[1] as u16).to_le_bytes()[1],
    ];
    for (&k, (run, _)) in notice_ks.iter().zip(results) {
        let w = run.wram_prefix(0x3530)?;
        match w[0x3520] {
            3 => {
                if w[0x352a..0x352e] != [0; 4] || w[0x1100..0x1104] != [0; 4] || w[0x1200] != 5 {
                    return Err(format!(
                        "Notice Board cancel split at B@{k}: ids={:?} kit={}",
                        &w[0x352a..0x352e], w[0x1200]
                    ));
                }
                notice_live::check_line(&run, "RUMOR FOLDED")?;
                saw_cancel = true;
            }
            2 => {
                if w[0x352a..0x352e] != id_bytes || w[0x1200] != 4 || w[0x3205] != 0 {
                    return Err(format!(
                        "Notice Board commit split at B@{k}: ids={:?} kit={} flag={}",
                        &w[0x352a..0x352e], w[0x1200], w[0x3205]
                    ));
                }
                notice_live::check_line(&run, &expected_line)?;
                saw_commit = true;
            }
            0 => {
                // Fresh B after the completed rumor polled idle cleared the rumor card cleanly.
                if w[0x352a..0x352e] != [0; 4] || w[0x3205] != 0 {
                    return Err(format!(
                        "Notice Board post-commit dismiss split at B@{k}: ids={:?} flag={}",
                        &w[0x352a..0x352e], w[0x3205]
                    ));
                }
                if notice_live::check_line(&run, "RUMOR FOLDED").is_ok() {
                    return Err(format!("Notice Board showed RUMOR FOLDED after committed dismiss at B@{k}"));
                }
            }
            other => {
                return Err(format!("unexpected Notice Board state {other} at B@{k} (T_rumor={t_rumor})"));
            }
        }
    }
    if !saw_cancel || !saw_commit {
        return Err(format!(
            "Notice Board commit window around {t_rumor} did not straddle boundary (cancel={saw_cancel}, commit={saw_commit})"
        ));
    }
    Ok(format!(
        "Notice Board live: held Right ignored on completion; B straddled rumor commit ({t_rumor}) atomically"
    ))
}

/// Ferry Post (#101): exact commit-frame B cancel on leg 1 (amend) and leg 2 (dock).
fn synthetic_ferry_vocab() -> Tokenizer {
    let mut vocab: Vec<_> = (0..512)
        .map(|i| [" sea", " bay", " map", " log"][i % 4].as_bytes().to_vec())
        .collect();
    for (id, text) in [(400, " "), (401, "A"), (402, "S")] {
        vocab[id] = text.as_bytes().to_vec();
    }
    Tokenizer {
        vocab,
        scores: vec![1.0; 512],
    }
}

fn check_ferry_cancel(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    let tok = synthetic_ferry_vocab();
    let prompt = tok.encode("A", true, false);
    let identity = sfc::sha256_bytes(b"ferry-controls-fixture/1");
    let mut rom = saved_replay::image_with_dispatch(
        repo,
        tables,
        pack,
        &SYNTHETIC_DISPATCH,
        &prompt,
        saved_replay::Mode::Ferry,
        &identity,
    )?;
    ferry_post::install(repo, &mut rom, &tok, false)?;
    pack.verify_cartridge(&rom, true)?;

    let mut model = IntTransformer::load(tables)?;
    let mut ids = Vec::new();
    let mut state = 0xace1u16;
    let mut next = 1usize;
    for pos in 0..6 {
        let id = prompt.get(pos).copied().unwrap_or(next);
        let logits = model.forward(id, pos);
        if pos + 1 >= prompt.len() {
            (next, state) = model.sample_next(&logits, 2, 16, state, &[], false);
            ids.push(next);
        }
    }
    let expected_lines = ferry_post::radio_lines(&ferry_post::radio_pieces(&tok, &ids));

    let erased = vec![0xffu8; 2048];
    let leave_west = |f: u32| if (10..16).contains(&f) { A_BTN } else { 0 };
    let mut bat = erased.clone();
    let leg1 = emu::drive_battery_until(core, &rom, (0x3740, 3), 6000, leave_west, &mut bat)?;
    let t_amend = leg1.frames;

    // Snapshot once at T_amend-10 for all 9 leg-1 B frames plus the filing A press.
    let mut leg1_cancel = false;
    let mut leg1_commit = false;
    let leg1_ks: Vec<u32> = (t_amend.saturating_sub(6)..=t_amend + 2).collect();
    let leg1_fns: Vec<Box<dyn Fn(u32) -> u16>> = leg1_ks
        .iter()
        .map(|&k| Box::new(move |f| if (k..k + 6).contains(&f) { B_BTN } else { leave_west(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let file_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if (t_amend + 10..t_amend + 16).contains(&f) { A_BTN } else { leave_west(f) }
    });
    let mut leg1_forks: Vec<(u32, &dyn Fn(u32) -> u16)> = leg1_fns
        .iter()
        .map(|c| (t_amend + 24, c.as_ref()))
        .collect();
    leg1_forks.push((t_amend + 60, file_fn.as_ref()));
    let mut leg1_runs = emu::drive_forks(core, &rom, Some(&erased), t_amend.saturating_sub(10), leave_west, &leg1_forks)?;
    let (filed, saved) = leg1_runs.pop().ok_or("missing filed ferry fork")?;
    for (&k, (run, sram)) in leg1_ks.iter().zip(leg1_runs) {
        let w = run.wram_prefix(0x3760)?;
        match w[0x3740] {
            1 => {
                if sram != erased || word(w, 0x1f46) >= 4 || w[0x3759] != 0 {
                    return Err(format!(
                        "Ferry leg 1 cancel split at B@{k}: pos={} flag={} sram_dirty={}",
                        word(w, 0x1f46), w[0x3759], sram != erased
                    ));
                }
                leg1_cancel = true;
            }
            3 => {
                // saved_checkpoint clears SAVE[0..2] and SAVE[52..54] to stage
                // the unfiled card while waiting at amend; magic $C156 is not written yet.
                if sram[0..2] != [0, 0]
                    || sram[52..54] != [0, 0]
                    || sram[2..52] != erased[2..52]
                    || sram[54..] != erased[54..]
                    || word(w, 0x1f46) != 4
                    || word(w, 0x1f50 + 6) != ids[1] as u16
                {
                    return Err(format!(
                        "Ferry leg 1 commit split at B@{k}: pos={} id={} magic={:02x}{:02x}",
                        word(w, 0x1f46), word(w, 0x1f50 + 6), sram[0], sram[1]
                    ));
                }
                leg1_commit = true;
            }
            other => {
                return Err(format!("unexpected Ferry leg 1 PAGE {other} at B@{k} (T_amend={t_amend})"));
            }
        }
    }
    if !leg1_cancel || !leg1_commit {
        return Err(format!(
            "Ferry leg 1 window around {t_amend} did not straddle boundary (cancel={leg1_cancel}, commit={leg1_commit})"
        ));
    }

    if filed.wram_prefix(0x3741)?[0x3740] != 4 || saved == erased {
        return Err("Ferry synthetic card failed to file".into());
    }

    let resume = |f: u32| if (12..18).contains(&f) { START_BTN } else { 0 };
    let mut bat2 = saved.clone();
    let leg2 = emu::drive_battery_until(core, &rom, (0x3740, 7), 6000, resume, &mut bat2)?;
    let t_dock = leg2.frames;

    let mut leg2_cancel = false;
    let mut leg2_commit = false;
    let leg2_ks: Vec<u32> = (t_dock.saturating_sub(6)..=t_dock + 2).collect();
    let leg2_fns: Vec<Box<dyn Fn(u32) -> u16>> = leg2_ks
        .iter()
        .map(|&k| Box::new(move |f| if (k..k + 6).contains(&f) { B_BTN } else { resume(f) }) as Box<dyn Fn(u32) -> u16>)
        .collect();
    let leg2_forks: Vec<(u32, &dyn Fn(u32) -> u16)> = leg2_fns
        .iter()
        .map(|c| (t_dock + 24, c.as_ref()))
        .collect();
    let leg2_runs = emu::drive_forks(core, &rom, Some(&saved), t_dock.saturating_sub(10), resume, &leg2_forks)?;
    for (&k, (run, sram)) in leg2_ks.iter().zip(leg2_runs) {
        let w = run.wram_prefix(0x3760)?;
        if sram != saved {
            return Err(format!("Ferry leg 2 altered filed SRAM before dock confirmation at B@{k}"));
        }
        match w[0x3740] {
            5 => {
                if word(w, 0x1f46) >= 6 || w[0x3759] != 0 {
                    return Err(format!(
                        "Ferry leg 2 cancel split at B@{k}: pos={} flag={}",
                        word(w, 0x1f46), w[0x3759]
                    ));
                }
                leg2_cancel = true;
            }
            7 => {
                if word(w, 0x1f46) != 6
                    || word(w, 0x1f50 + 8) != ids[2] as u16
                    || word(w, 0x1f50 + 10) != ids[3] as u16
                {
                    return Err(format!(
                        "Ferry leg 2 commit split at B@{k}: pos={} ids=[{}, {}]",
                        word(w, 0x1f46), word(w, 0x1f50 + 8), word(w, 0x1f50 + 10)
                    ));
                }
                let frame = emu::crop_black(run.frame.as_ref().ok_or("missing Ferry dock frame")?);
                ferry_post::verify_radio_copy(&frame, &expected_lines)?;
                leg2_commit = true;
            }
            other => {
                return Err(format!("unexpected Ferry leg 2 PAGE {other} at B@{k} (T_dock={t_dock})"));
            }
        }
    }
    if !leg2_cancel || !leg2_commit {
        return Err(format!(
            "Ferry leg 2 window around {t_dock} did not straddle boundary (cancel={leg2_cancel}, commit={leg2_commit})"
        ));
    }
    Ok(format!(
        "Ferry Post: B straddled leg 1 ({t_amend}) and leg 2 ({t_dock}) atomically with SRAM intact"
    ))
}

/// T4S Chat (#102): Y+Start tool chord in both sequential orders + simultaneous,
/// single-tap Y and Start on release, and L+R clear chord in both orders.
fn check_chat_cast_chords(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    let tok = chat_check::fixture_tokenizer();
    let rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Chat {
            positions: 64,
            tokenizer: &tok,
            quick: true,
            cast: true,
        },
    )?;
    sfc::preflight(&rom)?;

    // Switch Rune (1) -> Mara (2) -> Free Writer (0), then type "TWO PLUS TWO".
    let mut base = vec![X_BTN, 0, X_BTN, 0];
    let mut typed = chat_check::script("TWO PLUS TWO", 64)?;
    typed.pop(); // drop trailing Start
    base.extend(typed);
    let after_type = 12 + base.len() as u32 * 12 + 12;
    let expected_tiles = chat_check::cast::tiles("TWO PLUS TWO")?;

    // Test all three Y+Start orders: Y-then-Start, Start-then-Y, simultaneous Y|Start.
    for (label, first_mask, second_mask) in [
        ("Y-then-Start", Y_BTN, Y_BTN | START_BTN),
        ("Start-then-Y", START_BTN, Y_BTN | START_BTN),
        ("Y|Start", Y_BTN | START_BTN, Y_BTN | START_BTN),
    ] {
        let run = emu::drive_pad(core, &rom, None, after_type + 40, |f| {
            if f < after_type {
                chat_check::key_at(&base, f)
            } else if (after_type..after_type + 6).contains(&f) {
                first_mask
            } else if (after_type + 6..after_type + 12).contains(&f) {
                second_mask
            } else {
                0
            }
        })?;
        let w = run.wram_prefix(0x620)?;
        if w[0x610] != 0
            || w[0x24] != 12
            || w[0x440..0x44c] != expected_tiles[..12]
            || w[0x527] != 1
            || w[0x520..0x527] != [1, 2, 2, 4, 0, 0, 0]
            || w[0x10] != 0
        {
            return Err(format!(
                "T4S Chat Free Writer {label} failed: actor={} len={} kind={} receipt={:?}",
                w[0x610], w[0x24], w[0x527], &w[0x520..0x527]
            ));
        }
    }

    // Single tap Y alone copies starter ("HEY") on release; single tap Start alone launches AI.
    let tap_y = emu::drive_pad(core, &rom, None, after_type + 30, |f| {
        if f < after_type {
            chat_check::key_at(&base, f)
        } else if (after_type..after_type + 6).contains(&f) {
            Y_BTN
        } else {
            0
        }
    })?;
    let w = tap_y.wram_prefix(0x620)?;
    let hey = chat_check::cast::tiles("HEY")?;
    if w[0x24] != 3 || w[0x440..0x443] != hey[..3] {
        return Err(format!("T4S Chat single Y tap did not copy starter: len={}", w[0x24]));
    }

    let tap_start = emu::drive_pad(core, &rom, None, after_type + 40, |f| {
        if f < after_type {
            chat_check::key_at(&base, f)
        } else if (after_type..after_type + 6).contains(&f) {
            START_BTN
        } else {
            0
        }
    })?;
    let w = tap_start.wram_prefix(0x32b0)?;
    if &w[0x3290..0x329c] != b"TWO PLUS TWO" || w[0x329c] != 0 {
        return Err("T4S Chat single Start tap did not submit draft to AI".into());
    }

    // L-then-R and R-then-L clear-text chord in both press orders.
    for (label, first_mask) in [("L-then-R", L_BTN), ("R-then-L", R_BTN)] {
        let cleared = emu::drive_pad(core, &rom, None, after_type + 30, |f| {
            if f < after_type {
                chat_check::key_at(&base, f)
            } else if (after_type..after_type + 6).contains(&f) {
                first_mask
            } else if (after_type + 6..after_type + 12).contains(&f) {
                L_BTN | R_BTN
            } else {
                0
            }
        })?;
        let w = cleared.wram_prefix(0x25)?;
        if w[0x24] != 0 {
            return Err(format!("T4S Chat {label} did not clear draft: len={}", w[0x24]));
        }
    }
    Ok("T4S Chat: Y+Start tool chord (Y-first, Start-first, simultaneous), solo Y/Start release, and L+R clear chord (both orders) passed".into())
}

/// Rune's Desk (#102): L+R opening-mode chord works in both L-then-R and R-then-L order.
fn check_runes_desk_chords(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    let tok = synthetic_terminal_vocab();
    let rom = forward_image(
        repo,
        tables,
        pack,
        false,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Keyboard {
            dry: false,
            positions: 32,
            tokenizer: &tok,
        },
    )?;
    sfc::preflight(&rom)?;
    let run = emu::drive_pad(core, &rom, None, 96, |f| match f {
        12..=17 => L_BTN,
        18..=23 => L_BTN | R_BTN,
        44..=49 => R_BTN,
        50..=55 => L_BTN | R_BTN,
        _ => 0,
    })?;
    let mode = run.wram_prefix(0x3240)?[0x323e];
    if mode != 2 {
        return Err(format!(
            "Rune's Desk sequential L-then-R and R-then-L chords expected opening mode 2, got {mode}"
        ));
    }
    Ok("Rune's Desk: sequential L-then-R and R-then-L opening chords passed".into())
}

/// Scene Composer (#102): holding B through readback and DONE must stay on the final score panel.
fn check_composer_held_b(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = crate::composer::image_bytes(repo)?;
    let base_pad = crate::composer::caption_pad(0);
    let done_run = emu::drive_pad(core, &rom, Some((crate::composer::W_DONE, 1)), 6000, &base_pad)?;
    let t_done = done_run.frames;
    let done_rgb = done_run.frame.as_ref().ok_or("missing composer finished frame")?.rgb.clone();

    let held_pad = crate::composer::caption_pad(0);
    let left_pad = crate::composer::caption_pad(0);
    let held_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if f >= t_done.saturating_sub(15) { B_BTN } else { held_pad(f) }
    });
    let left_fn: Box<dyn Fn(u32) -> u16> = Box::new(move |f| {
        if (t_done.saturating_sub(15)..t_done + 30).contains(&f)
            || (t_done + 38..t_done + 44).contains(&f)
        {
            B_BTN
        } else {
            left_pad(f)
        }
    });
    let forks: [(u32, &dyn Fn(u32) -> u16); 2] = [
        (t_done + 30, held_fn.as_ref()),
        (t_done + 56, left_fn.as_ref()),
    ];
    let mut runs = emu::drive_forks(core, &rom, None, t_done.saturating_sub(18), &base_pad, &forks)?;
    let (held, _) = runs.remove(0);
    let (left, _) = runs.remove(0);
    if held.wram_prefix(0x11)?[crate::composer::W_DONE] != 1
        || held.frame.as_ref().ok_or("missing held-B composer frame")?.rgb != done_rgb
    {
        return Err("Scene Composer skipped final score panel on B held through readback".into());
    }
    if left.frame.as_ref().ok_or("missing menu-return composer frame")?.rgb == done_rgb {
        return Err("Scene Composer did not return to menu on fresh B press after release".into());
    }
    Ok(format!(
        "Scene Composer: held B across readback ({t_done}) kept final panel; fresh B returned to menu"
    ))
}
