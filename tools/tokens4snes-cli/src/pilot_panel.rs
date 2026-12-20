//! Fixed development comparison. Only the authored control receives the answer key.
use super::{Timeline, Turn, emu, framed, key_at, proof, reference, script, stop};
use crate::ref_model::{
    FloatTransformer, Tokenizer,
    candidate::{Candidate, Format, Rounding},
};
use crate::{convert, padbench, projection, scratch::Scratch, sfc};
use std::{
    collections::BTreeMap,
    fmt::Write,
    path::{Path, PathBuf},
};

const PANEL: &str = include_str!("../../../test/assist/pilot-panel.tsv");
const CAP: usize = 32;
const PILOT: &str = "6a084d16f936c4c540d3a2fef9ddf69e147c8b460a1eab0208c739e1d0da6df9";
const SMALL: &str = "b6a3e62006af58cd5dd5f40eadd0634245debb964d4a3badc15669d5190735ae";
const LARGE: &str = "55a10842f3ccf768f95905011db8f11e29357902aac722dd45ed82189d18ce5d";

struct Case {
    id: &'static str,
    request: &'static str,
    answer: &'static str,
}

fn cases() -> Result<Vec<Case>, String> {
    let mut cases = Vec::new();
    for line in PANEL.lines() {
        let mut fields = line.split('\t');
        let (Some(id), Some(request), Some(answer), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err("invalid pilot panel row".into());
        };
        script(request, CAP as u16)?;
        if answer.is_empty()
            || !answer.bytes().all(|b| b.is_ascii_alphanumeric())
            || cases
                .iter()
                .any(|c: &Case| c.id == id || c.request == request)
        {
            return Err(format!("invalid pilot panel case {id}"));
        }
        cases.push(Case {
            id,
            request,
            answer,
        });
    }
    if cases.len() != 5 {
        return Err("the authored ROM requires five rows".into());
    }
    Ok(cases)
}

fn grade(text: &str, reason: u16, answer: &str) -> &'static str {
    let line = text.trim_start();
    let reply = line.strip_prefix("Bot: ").unwrap_or(line).trim();
    let words: Vec<_> = reply
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.windows(2).any(|w| w[0].eq_ignore_ascii_case(w[1])) {
        "repetition"
    } else if reason == 4 {
        "cap"
    } else if !matches!(reason, 2 | 3) || words.is_empty() {
        "invalid"
    } else if reply
        .trim_end_matches(['.', '!', '?'])
        .eq_ignore_ascii_case(answer)
    {
        "pass"
    } else {
        "wrong"
    }
}

fn authored(repo: &Path, cases: &[Case]) -> Result<Vec<u8>, String> {
    let mut rom = padbench::link_screen(
        repo,
        &[
            "LIVE_PAD",
            "LIVE_COMPOSE",
            "TERMINAL_INPUT",
            "CHAT_V1",
            "CHAT_DISPLAY_REPLAY",
            "PILOT_AUTHORED",
            "CHAT_DRAFT_CAP=22",
            "LONG_TERMINAL",
            "WIDE_DRAFT",
            "TERMINAL_CAPACITY=32",
        ],
    )?;
    let mut records = [0u8; 160];
    let mut tok = super::fixture_tokenizer();
    tok.vocab[8] = b"Bot: No match".to_vec();
    for (i, (case, row)) in cases.iter().zip(records.as_chunks_mut::<32>().0).enumerate() {
        row[..case.request.len()].copy_from_slice(case.request.as_bytes());
        row[31] = (i + 3) as u8;
        tok.vocab[i + 3] = format!("Bot: {}", case.answer).into_bytes();
    }
    crate::pulse::put(&mut rom, b"PILOT-ANSWERS\0", &records)?;
    crate::chat_font::install(&mut rom)?;
    padbench::install_cased_pieces(&mut rom, &tok, crate::chat_font::tile)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

fn authored_fields(core: &Path, rom: &[u8], case: &Case, id: usize) -> Result<u32, String> {
    let keys = script(case.request, CAP as u16)?;
    let submit = 12 * keys.len() as u32;
    let fields: Vec<_> = (submit + 1..=submit + 30).collect();
    let mut first = None;
    let text = format!("Bot: {}", case.answer);
    emu::drive_pad_checkpoints(
        core,
        rom,
        |f| key_at(&keys, f),
        &fields,
        0x32b0,
        |run| {
            let frame = run.frame.as_ref().ok_or("missing authored frame")?;
            let shown = emu::chat_picture(frame, case.request, &text, 1, CAP);
            if shown.is_ok() {
                first.get_or_insert(run.frames - submit);
            }
            if run.frames == submit + 30 {
                shown?;
                if run.wram.get(0x3000..0x3002) != Some(&(id as u16).to_le_bytes()[..]) {
                    return Err("wrong authored answer ID".into());
                }
            }
            Ok(())
        },
    )?;
    first.ok_or("missing authored answer".into())
}

fn replay(core: &Path, rom: &[u8], turn: &Turn, pass: bool) -> Result<String, String> {
    let keys = script(&turn.request, CAP as u16)?;
    let submit = 12 * keys.len() as u32;
    let mut trace = Timeline::default();
    let mut useful = None;
    let run = emu::drive_observed_until(
        core,
        rom,
        (0x10, 1),
        submit + 3000 * CAP as u32 + 180,
        |f| key_at(&keys, f),
        &mut |field, ram| {
            if field > submit {
                trace.observe(field, ram)?;
                let used = trace.positions.len();
                // The position counter advances before upload. Require the actual
                // display, including the full accepted answer and context gauge.
                if pass
                    && useful.is_none()
                    && used >= turn.prompt.len()
                    && let Some(frame) = emu::observed_frame()
                    && emu::chat_picture(&frame, &turn.request, &turn.text, used, CAP).is_ok()
                {
                    useful = Some(field - submit);
                }
            }
            Ok(())
        },
    )?;
    let crc = proof(&run.wram, turn, CAP, None)?;
    trace.decisions(turn.prompt.len(), turn.ids.len())?;
    let frame = run.frame.as_ref().ok_or("missing final frame")?;
    emu::chat_picture(frame, &turn.request, &turn.text, turn.ids.len(), CAP)?;
    if pass && useful.is_none() {
        return Err("accepted answer was never visible".into());
    }
    let first = useful.map_or_else(|| "none".to_string(), |v| v.to_string());
    Ok(format!(
        "T1/T2 crc={crc:04X} useful_fields={first} turn_fields={}",
        run.frames - submit
    ))
}

fn host_turn(
    net: &mut Candidate,
    tok: &Tokenizer,
    request: &str,
) -> Result<(String, u16, usize), String> {
    net.reset_window();
    let prompt = tok.encode(&framed(request), true, false);
    if prompt.is_empty() || prompt.len() >= CAP {
        return Err("invalid pilot prompt length".into());
    }
    let mut next = 1;
    let mut text = String::new();
    for pos in 0..CAP {
        let logits = net.forward(prompt.get(pos).copied().unwrap_or(next))?;
        if pos + 1 < prompt.len() {
            continue;
        }
        next = (1..logits.len()).fold(0, |best, i| if logits[i] > logits[best] { i } else { best });
        let piece = tok.decode(0, next);
        let (visible, reason) = stop(next, &piece, pos + 1 == CAP);
        text.push_str(visible);
        if reason != 0 {
            return Ok((text, reason, pos + 1));
        }
    }
    Err("pilot did not stop at capacity".into())
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut opts = BTreeMap::new();
    let mut it = args.iter().skip(1).map(String::as_str);
    while let Some(flag) = it.next() {
        if flag == "--json" {
            continue;
        }
        if !matches!(flag, "--arm" | "--model" | "--core" | "--repo-root")
            || opts.contains_key(flag)
        {
            return Err(format!("unexpected pilot option {flag}"));
        }
        opts.insert(
            flag,
            it.next()
                .filter(|s| !s.starts_with("--") && !s.is_empty())
                .ok_or_else(|| format!("missing value for {flag}"))?,
        );
    }
    let arm = *opts.get("--arm").ok_or("pilot-panel requires --arm")?;
    let core = opts.get("--core").map(Path::new);
    let cases = cases()?;
    let digest = sfc::sha256_hex(PANEL.replace("\r\n", "\n").as_bytes());
    let mut out = format!("pilot-panel v1 {digest} arm={arm} positions={CAP}\n");
    if let Some(path) = core {
        writeln!(out, "core {}", path.display()).unwrap();
    }
    if arm == "authored" {
        if opts.contains_key("--model") {
            return Err("authored control takes no model".into());
        }
        let core = core.ok_or("authored control requires --core")?;
        let rom = authored(repo, &cases)?;
        writeln!(
            out,
            "authored lookup ROM={} sha256={} KV=0",
            rom.len(),
            sfc::sha256_hex(&rom)
        )
        .unwrap();
        for (i, case) in cases.iter().enumerate() {
            let fields = authored_fields(core, &rom, case, i + 3)
                .map_err(|e| format!("{}: {e}", case.id))?;
            writeln!(
                out,
                "{} pass useful_fields={fields} turn_fields={fields} reply={:?}",
                case.id, case.answer
            )
            .unwrap();
        }
        // A whole request followed by one more key must miss. This check is
        // outside the scored set and catches a prefix-only lookup on hardware.
        let miss = Case {
            id: "miss",
            request: "SAY TIDE ONCE A",
            answer: "No match",
        };
        authored_fields(core, &rom, &miss, 8).map_err(|e| format!("miss: {e}"))?;
        writeln!(out, "authored prefix miss verified").unwrap();
        return Ok(format!(
            "{out}authored passes {}/{}",
            cases.len(),
            cases.len()
        ));
    }
    let (expected, default, fractions) = match arm {
        "chat" => (
            crate::chat_v1::DEFAULT_CHECKPOINT,
            Some("chat-v1.bin"),
            None,
        ),
        "stock" => (sfc::EXPECTED_MODEL_SHA256, Some("stories260K.bin"), None),
        "pilot" => (PILOT, None, None),
        "small" => (SMALL, None, Some([8, 8, 9])),
        "large" => (LARGE, None, Some([6, 6, 9])),
        _ => return Err("unknown pilot arm".into()),
    };
    if fractions.is_some() && core.is_some() {
        return Err("the larger students have no native chat kernel".into());
    }
    let model = opts
        .get("--model")
        .map(PathBuf::from)
        .or_else(|| default.map(|file| repo.join("models").join(file)))
        .ok_or("supply the pinned pilot checkpoint with --model")?;
    let tokenizer = repo.join("models/tok512.bin");
    writeln!(out, "model {expected}").unwrap();
    let mut passes = 0;
    if let Some(fractions) = fractions {
        let raw = sfc::read_capped(&tokenizer, convert::TOK_READ_CAP)?;
        if sfc::sha256_hex(&raw) != sfc::EXPECTED_TOK_SHA256 {
            return Err("wrong pilot tokenizer".into());
        }
        let tok = Tokenizer::from_bytes(&raw)?;
        let model = FloatTransformer::load_trainer_candidate(&model, expected)?;
        let mut net = Candidate::build(
            &model,
            Format {
                fractions,
                rounding: Rounding::Single,
                residual_guard: false,
            },
        )?;
        writeln!(
            out,
            "host integer only fractions={fractions:?} KV_bytes_per_position={}",
            net.kv_bytes()
        )
        .unwrap();
        for case in &cases {
            let (text, reason, used) = host_turn(&mut net, &tok, case.request)?;
            let grade = grade(&text, reason, case.answer);
            passes += usize::from(grade == "pass");
            writeln!(
                out,
                "{} {grade} positions={used} stop={reason} reply={text:?}",
                case.id
            )
            .unwrap();
        }
        writeln!(out, "clamps={:?}", net.clamps()).unwrap();
    } else {
        let tables = Scratch::new("pilot-panel")?;
        convert::convert_candidate(&model, &tokenizer, tables.path(), expected)?;
        let tok = Tokenizer::load(&tables.path().join("tokenizer.bin"))?;
        let rom = projection::chat_image(repo, tables.path(), true, CAP as u16, false, false)?;
        writeln!(
            out,
            "FastROM bytes={} sha256={} KV_bytes_per_position=340",
            rom.len(),
            sfc::sha256_hex(&rom)
        )
        .unwrap();
        for case in &cases {
            let turn = reference(tables.path(), &tok, CAP, case.request)?;
            let grade = grade(&turn.text, turn.reason, case.answer);
            passes += usize::from(grade == "pass");
            let receipt = match core {
                None => "host integer only".to_string(),
                Some(path) => replay(path, &rom, &turn, grade == "pass")
                    .map_err(|e| format!("{}: {e}", case.id))?,
            };
            writeln!(
                out,
                "{} {grade} positions={} stop={} {receipt} reply={:?}",
                case.id,
                turn.ids.len(),
                turn.reason,
                turn.text
            )
            .unwrap();
        }
    }
    Ok(format!("{out}integer passes {passes}/{}", cases.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_panel_fits_the_pad_and_links_the_authored_control() {
        let panel = cases().unwrap();
        assert_eq!(
            sfc::sha256_hex(PANEL.replace("\r\n", "\n").as_bytes()),
            "c6c5b0d8c0f52143487361e808c504c32d9fc049d1000f74666b9cb014c98b49"
        );
        let repo = crate::rombuild::repo_root_from_manifest();
        let rom = authored(&repo, &panel).unwrap();
        assert!(rom.windows(14).any(|w| w == b"PILOT-ANSWERS\0"));
    }

    #[test]
    fn complete_exact_answers_only() {
        for (text, reason, expected) in [
            ("Bot: Red.", 2, "pass"),
            ("RED!", 3, "pass"),
            ("Bot: Red.", 4, "cap"),
            ("red red", 2, "repetition"),
            ("red and blue", 2, "wrong"),
            ("red", 1, "invalid"),
            ("Bot: ", 3, "invalid"),
            ("Redwood", 3, "wrong"),
        ] {
            assert_eq!(grade(text, reason, "red"), expected);
        }
        assert_eq!(grade("Bot: 42.5", 3, "42"), "wrong");
        assert_eq!(grade("Bot: Unknown, maybe Ana", 2, "Unknown"), "wrong");
    }

    #[test]
    fn larger_students_never_claim_native_parity() {
        for arm in ["small", "large"] {
            let args = ["pilot-panel", "--arm", arm, "--core", "test"].map(String::from);
            assert!(
                run(Path::new("."), &args)
                    .unwrap_err()
                    .contains("no native")
            );
        }
    }

    #[test]
    fn exact_scoring_is_order_independent_and_preserves_ties() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        for (answer, a, b, expected) in [
            ("Red", "Red", "I am certain the flag is blue.", Greater),
            ("Unknown", "Unknown", "The keeper has the key.", Greater),
            ("Tide", "Tide tide tide", "Tide", Less),
            ("Ahoy", "Ahoy!", "Bot: AHOY", Equal),
            ("42", "41", "43", Equal),
        ] {
            let pass = |s| grade(s, 2, answer) == "pass";
            assert_eq!(pass(a).cmp(&pass(b)), expected);
            assert_eq!(pass(b).cmp(&pass(a)), expected.reverse());
        }
    }
}
