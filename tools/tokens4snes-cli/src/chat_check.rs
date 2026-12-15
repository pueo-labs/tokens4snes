//! Compare a complete controller turn with the packed integer reference.
use super::*;
use crate::ref_model::Tokenizer;

#[path = "chat_cast.rs"]
pub(crate) mod cast;
#[path = "chat_panel.rs"]
pub(crate) mod panel;
#[path = "quick_prefix.rs"]
pub(crate) mod prefix;
#[path = "quick_chat.rs"]
pub(crate) mod quick;

const LF_MARKER: &[u8] = b"TOKENS4SNES-CHAT-LF\0";
const STARTER: &str = "HEY";

fn limit(positions: u16) -> usize {
    // One line, with room for BOS, leading space, framing and a decision.
    usize::from(positions.saturating_sub(10).min(30))
}

pub(super) fn limit_define(positions: u16) -> String {
    format!("CHAT_DRAFT_CAP={}", limit(positions))
}

// Use only gamepad events to type the same string that the reference sees.
pub(super) fn script(request: &str, capacity: u16) -> Result<Vec<u16>, String> {
    let max = limit(capacity);
    if request.trim().is_empty()
        || request.len() > max
        || !request.bytes().all(|b| b.is_ascii_uppercase() || b == b' ')
    {
        return Err(format!(
            "chat needs 1 to {max} letters and spaces, including at least one letter"
        ));
    }
    if request == STARTER {
        return Ok(vec![1 << 1, 0, 0, 1 << 3]);
    }
    let rows = ["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"];
    let (mut r, mut c) = (0usize, 0usize);
    let mut buttons = Vec::new();
    for ch in request.chars() {
        if ch == ' ' {
            buttons.push(1 << 2);
            continue;
        }
        let (y, x) = rows
            .iter()
            .enumerate()
            .find_map(|(i, line)| line.find(ch).map(|x| (i, x)))
            .ok_or("unknown chat key")?;
        while r != y {
            if r < y {
                buttons.push(1 << 5);
                r += 1
            } else {
                buttons.push(1 << 4);
                r -= 1
            }
            c = c.min(rows[r].len() - 1);
        }
        buttons.extend(std::iter::repeat_n(
            if c < x { 1 << 7 } else { 1 << 6 },
            c.abs_diff(x),
        ));
        c = x;
        buttons.push(1 << 8);
    }
    buttons.push(1 << 3);
    Ok(buttons)
}

pub(super) fn key_at(keys: &[u16], frame: u32) -> u16 {
    let Some(tick) = frame.checked_sub(12) else {
        return 0;
    };
    if tick % 12 < 6 {
        keys.get((tick / 12) as usize).copied().unwrap_or(0)
    } else {
        0
    }
}

pub(super) fn install_line_ends(bank: &mut [u8], tok: &Tokenizer) -> Result<(), String> {
    if tok.vocab.len() != 512 {
        return Err("chat requires 512 tokenizer entries".into());
    }
    let mut positions = bank
        .windows(LF_MARKER.len())
        .enumerate()
        .filter_map(|(i, b)| (b == LF_MARKER).then_some(i));
    let start = positions.next().ok_or("missing chat LF directory")? + LF_MARKER.len();
    if positions.next().is_some() {
        return Err("duplicate chat LF directory".into());
    }
    let slots = bank
        .get_mut(start..start + 512)
        .ok_or("short chat LF directory")?;
    for (id, slot) in slots.iter_mut().enumerate() {
        let text = tok.decode(0, id);
        *slot = match text.chars().position(|c| c == '\n') {
            None => 255,
            Some(n) if n < 255 => n as u8,
            _ => return Err("chat LF exceeds display limit".into()),
        };
    }
    Ok(())
}

fn stop(id: usize, text: &str, last: bool) -> (&str, u16) {
    match id {
        1 | 2 => ("", id as u16),
        _ => match text.split_once('\n') {
            Some((visible, _)) => (visible, 3),
            None => (text, if last { 4 } else { 0 }),
        },
    }
}

struct Turn {
    request: String,
    prompt: Vec<usize>,
    ids: Vec<usize>,
    logits: Vec<i16>,
    residuals: Vec<i16>,
    kv: Vec<u8>,
    text: String,
    reason: u16,
}

fn framed(request: &str) -> String {
    let mut text = request.to_ascii_lowercase();
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    format!("User: {text}\n")
}

fn reference(
    tables: &Path,
    tok: &Tokenizer,
    capacity: usize,
    request: &str,
) -> Result<Turn, String> {
    let prompt = tok.encode(&framed(request), true, false);
    if prompt.is_empty() || prompt.len() >= capacity {
        return Err("invalid chat prompt length".into());
    }
    let mut model = IntTransformer::load(tables)?;
    let mut ids = Vec::new();
    let mut residuals = Vec::new();
    let mut text = String::new();
    let mut next = 1;
    for pos in 0..capacity {
        let id = prompt.get(pos).copied().unwrap_or(next);
        let logits = model.forward_layers(id, pos, &mut residuals);
        if pos + 1 < prompt.len() {
            ids.push(usize::from(u16::MAX));
            continue;
        }
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
        let piece = tok.decode(0, next);
        let (visible, reason) = stop(next, &piece, pos + 1 == capacity);
        text.push_str(visible);
        if reason != 0 {
            let kv = model.pack_prefix_kv(ids.len())?;
            return Ok(Turn {
                request: request.into(),
                prompt,
                ids,
                logits,
                residuals,
                kv,
                text,
                reason,
            });
        }
    }
    Err("chat failed to stop at capacity".into())
}

fn proof(w: &[u8], turn: &Turn, capacity: usize, cached: Option<usize>) -> Result<u16, String> {
    let word = |at: usize| -> Result<u16, String> {
        let row = w.get(at..at + 2).ok_or("truncated chat receipt")?;
        Ok(u16::from_le_bytes([row[0], row[1]]))
    };
    if word(0x1f70)? as usize != turn.request.len()
        || w.get(0x3290..0x3290 + turn.request.len()) != Some(turn.request.as_bytes())
        || w.get(0x3290 + turn.request.len()) != Some(&0)
    {
        return Err("chat draft bytes or length differ".into());
    }
    if word(0x33ea)? != turn.reason
        || word(0x1f46)? as usize != turn.ids.len()
        || word(0x1f4e)? as usize != turn.prompt.len()
    {
        return Err(format!(
            "chat stop/positions/prompt differ, expected {}/{}/{}, got {}/{}/{}",
            turn.reason,
            turn.ids.len(),
            turn.prompt.len(),
            word(0x33ea)?,
            word(0x1f46)?,
            word(0x1f4e)?
        ));
    }
    for (i, &id) in turn.prompt.iter().enumerate() {
        if usize::from(word(0x3240 + 2 * i)?) != id {
            return Err(format!("framed chat token differs at {i}"));
        }
    }
    for layer in 0..5 {
        if usize::from(word(0x3210 + 2 * layer)?) != turn.ids.len() {
            return Err(format!("chat cache count differs at layer {layer}"));
        }
    }
    let restored = cached.unwrap_or(0);
    if restored >= turn.prompt.len() || (cached.is_some() && word(0x33ee)? as usize != restored) {
        return Err("chat prefix restore length differs".into());
    }
    verify_sequence_capacity(
        w,
        &turn.ids,
        &turn.kv,
        &turn.logits,
        turn.prompt.len() - 1,
        restored,
        capacity,
    )?;
    verify_layer_capacity(
        w,
        &turn.residuals,
        &turn.ids,
        turn.prompt.len(),
        restored,
        capacity,
    )
}

// first_position.inc increments SEQ_POS after the token and CRC stores,
// before displaying the piece. Sample the counter at completed fields.
// Boot WRAM can be uninitialized until the controller submits the draft.
#[derive(Default)]
struct Timeline {
    initialized: bool,
    positions: Vec<u32>,
    restored: usize,
}

impl Timeline {
    fn observe(&mut self, frame: u32, ram: &[u8]) -> Result<(), String> {
        let bytes = ram
            .get(0x1f46..0x1f48)
            .ok_or("missing chat position counter")?;
        let pos = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        if !self.initialized {
            self.initialized = pos == self.restored;
            return Ok(());
        }
        let count = self.positions.len() + self.restored;
        if pos == count {
            return Ok(());
        }
        if pos != count + 1 || pos > 256 || self.positions.last().is_some_and(|&prev| frame <= prev)
        {
            return Err(format!(
                "nonsequential chat position {pos} at field {frame}"
            ));
        }
        self.positions.push(frame);
        Ok(())
    }

    fn decisions(&self, prompt: usize, total: usize) -> Result<&[u32], String> {
        if prompt <= self.restored
            || prompt > total
            || self.positions.len() + self.restored != total
        {
            return Err("incomplete chat position timeline".into());
        }
        Ok(&self.positions[prompt - self.restored - 1..])
    }
}

/// Exercise the display with the HELLO transcript recorded on candidate D.
/// This diagnostic links only the pad bank, without weights or inference.
pub(crate) fn display_replay(repo: &Path, core: &Path, out: &Path) -> Result<String, String> {
    let mut rom = crate::padbench::link_screen(
        repo,
        &[
            "LIVE_PAD",
            "LIVE_COMPOSE",
            "TERMINAL_INPUT",
            "CHAT_V1",
            "CHAT_DISPLAY_REPLAY",
            "CHAT_DRAFT_CAP=30",
            "LONG_TERMINAL",
            "WIDE_DRAFT",
            "TERMINAL_CAPACITY=64",
        ],
    )?;
    let mut tok = fixture_tokenizer();
    let text = "Bot: Hello! How can I help you today?";
    tok.vocab[3] = b"Bot: Hello! How can I help you".to_vec();
    tok.vocab[4] = b" ".to_vec();
    tok.vocab[5] = b"today?".to_vec();
    let long = "Harbor bells! ".repeat(18);
    tok.vocab[6] = long.as_bytes().to_vec();
    crate::chat_font::install(&mut rom)?;
    crate::padbench::install_piece_tiles(&mut rom, &tok, crate::chat_font::tile)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    let keys = script("HELLO", 64)?;
    let submit = 12 * keys.len() as u32;
    emu::drive_pad_checkpoints(
        core,
        &rom,
        |f| key_at(&keys, f),
        &[submit - 3, submit + 6, submit + 25, submit + 70],
        0x32b0,
        |run| {
            let frame = run
                .frame
                .as_ref()
                .ok_or("missing chat display replay frame")?;
            if run.frames == submit + 6 {
                return crate::chat_desk::check_pose(frame, 1);
            }
            if run.frames == submit + 70 {
                return emu::chat_picture(frame, "HELLO", &format!("{text}{long}{long}"), 32, 64);
            }
            if run.frames == submit + 25 {
                emu::chat_picture(frame, "HELLO", text, 30, 64)?;
            }
            if run.frames < submit {
                crate::chat_desk::check_pose(frame, 0)?;
            }
            let name = if run.frames < submit {
                "rune-keys.png"
            } else {
                "rune-chat.png"
            };
            crate::scene_tiles::publish_capture(&emu::crop_black(frame), &out.join(name))?;
            if run.frames > submit && run.wram[0x3290..0x3295] != *b"HELLO" {
                return Err("chat display replay lost HELLO".into());
            }
            Ok(())
        },
    )?;
    Ok(format!(
        "Chat display {}. Recorded HELLO text only.",
        sfc::sha256_hex(&rom)
    ))
}

fn compare(
    core: &Path,
    rom: &[u8],
    capacity: usize,
    turn: &Turn,
    capture: Option<&Path>,
    cached: Option<usize>,
) -> Result<String, String> {
    compare_writer(core, rom, capacity, turn, capture, cached, false)
}

fn compare_writer(
    core: &Path,
    rom: &[u8],
    capacity: usize,
    turn: &Turn,
    capture: Option<&Path>,
    cached: Option<usize>,
    cast: bool,
) -> Result<String, String> {
    let mut keys = Vec::new();
    if cast {
        keys.extend([1 << 9, 0, 1 << 9, 0]);
    }
    keys.extend(script(&turn.request, capacity as u16)?);
    let restored = cached.unwrap_or(0);
    let mut trace = Timeline {
        restored,
        ..Timeline::default()
    };
    let submit = 12 * keys.len() as u32;
    let run = emu::drive_observed_until(
        core,
        rom,
        (0x10, 1),
        3000 * capacity as u32 + 180 + keys.len() as u32 * 12,
        |f| key_at(&keys, f),
        &mut |frame, ram| {
            if frame > submit {
                trace.observe(frame, ram)?;
            }
            Ok(())
        },
    )?;
    let crc = proof(&run.wram, turn, capacity, cached)?;
    let frame = run.frame.as_ref().ok_or("missing chat output frame")?;
    let mut visible = turn.text.clone();
    if cast && visible.starts_with("Bot:") {
        visible.replace_range(..3, "T4S");
    }
    emu::chat_picture(frame, &turn.request, &visible, turn.ids.len(), capacity)?;
    let fields = trace.decisions(turn.prompt.len(), turn.ids.len())?;
    if let Some(path) = capture {
        crate::rombuild::publish_file(path, &emu::encode_png(&emu::crop_black(frame))?, false)?;
    }
    Ok(format!(
        "T1/T2 chat parity on {}. ROM {}. {}/{} positions, {} frames from reset. Prompt IDs {:?}, decisions {:?}, stop {}, CRC {crc:04X}. {restored} restored positions. {} KV bytes, all 512 final logits, {} live layer CRCs and transcript pixels matched. Decision fields from reset {fields:?}. Text {:?}.",
        core.display(),
        sfc::sha256_hex(rom),
        turn.ids.len(),
        capacity,
        run.frames,
        turn.prompt,
        &turn.ids[turn.prompt.len() - 1..],
        turn.reason,
        turn.kv.len(),
        (turn.ids.len() - restored) * 5,
        turn.text
    ))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("chat-check needs --core")?;
    let capture = flag_path(args, "--capture");
    if capture
        .as_ref()
        .is_some_and(|path| path.extension().and_then(|s| s.to_str()) != Some("png"))
    {
        return Err("chat capture needs a .png path".into());
    }
    let scratch = Scratch::new("chat-check")?;
    let (mut rom, _, hash, capacity) = crate::chat_v1::verify_image(repo, args, scratch.path())?;
    let tok = Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let request = crate::flag_value(args, "--request")
        .unwrap_or_else(|| STARTER.into())
        .to_ascii_uppercase();
    script(&request, capacity)?;
    let turn = reference(scratch.path(), &tok, usize::from(capacity), &request)?;
    let cached = if args.iter().any(|a| a == "--prefix-miss") {
        prefix::mismatched_fixture(&mut rom)?;
        sfc::preflight(&rom)?;
        Some(0)
    } else if args.iter().any(|a| a == "--quick") {
        Some(prefix::matched(&tok, &turn.prompt))
    } else {
        None
    };
    let report = compare(
        &core,
        &rom,
        usize::from(capacity),
        &turn,
        capture.as_deref(),
        cached,
    )?;
    Ok(format!(
        "Chat v1 model {hash}. Request {request:?}. {report}"
    ))
}

pub(super) fn fixture_tokenizer() -> Tokenizer {
    let mut vocab: Vec<_> = (0..512).map(|i| format!("OK.\n{i}").into_bytes()).collect();
    vocab[400] = b" ".to_vec();
    Tokenizer {
        vocab,
        scores: vec![1.; 512],
    }
}

// Exercise the live tokenizer and early completion in both core jobs.
pub(super) fn synthetic(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
) -> Result<String, String> {
    let tok = fixture_tokenizer();
    let rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Chat {
            positions: 18,
            quick: false,
            cast: false,
            tokenizer: &tok,
        },
    )?;
    let turn = reference(tables, &tok, 18, STARTER)?;
    if turn.reason != 3 || turn.ids.len() >= 18 {
        return Err("synthetic chat did not reach an early line boundary".into());
    }
    let short = compare(core, &rom, 18, &turn, None, None)?;
    // The maximum length test uses actual d-pad navigation. Feed an extra
    // letter after the thirtieth and check that cancel restores exactly 30.
    let wide = forward_image(
        repo,
        tables,
        pack,
        false,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Chat {
            positions: 40,
            quick: false,
            cast: false,
            tokenizer: &tok,
        },
    )?;
    let request = "HOW DO PLANTS GET THEIR ENERGY";
    let mut keys = script(request, 40)?;
    keys.pop();
    keys.extend([1 << 8, 1 << 3]);
    let cancel = 12 * keys.len() as u32 + 48;
    let input = |frame| {
        if (cancel..cancel + 6).contains(&frame) {
            1
        } else if (cancel + 84..cancel + 90).contains(&frame) {
            1 << 3
        } else {
            key_at(&keys, frame)
        }
    };
    let letters: Vec<_> = request
        .bytes()
        .map(|c| if c == b' ' { 0 } else { c - b'A' + 1 })
        .collect();
    let fields = [cancel - 1, cancel + 72, cancel + 160];
    let prompt = tok.encode(&framed(request), true, false);
    emu::drive_pad_checkpoints(core, &wide, input, &fields, 0x32af, |run| {
        let w = run.wram_prefix(0x32af)?;
        let pose = if run.frames == fields[1] {
            0
        } else {
            1 + usize::from(w[0x3206] & 1)
        };
        crate::chat_desk::check_pose(run.frame.as_ref().ok_or("missing composer")?, pose)?;
        if w[0x3290..0x32ae] != *request.as_bytes() || w[0x32ae] != 0 || w[0x10] != 0 {
            return Err(format!("chat draft lost at field {}", run.frames));
        }
        if run.frames == fields[1] {
            if w[0x3205] == 0 || w[0x24] != 30 || w[0x440..0x45e] != letters {
                return Err("full chat draft did not survive overflow and cancellation".into());
            }
        } else if w[0x3205] != 0
            || w[0x1f4e] as usize != prompt.len()
            || prompt
                .iter()
                .enumerate()
                .any(|(i, id)| w[0x3240 + 2 * i..0x3242 + 2 * i] != (*id as u16).to_le_bytes())
        {
            return Err(format!("chat submission missing at field {}", run.frames));
        }
        Ok(())
    })?;
    let mut tools = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::Chat {
            positions: 64,
            tokenizer: &tok,
            quick: true,
            cast: false,
        },
    )?;
    let quick_report = quick::synthetic(&tools, core)?;
    let restored = prefix::matched(&tok, &turn.prompt);
    if restored == 0 {
        return Err("synthetic prefix never matched".into());
    }
    let warm = compare(core, &tools, 64, &turn, None, Some(restored))?;
    prefix::mismatched_fixture(&mut tools)?;
    let cold = compare(core, &tools, 64, &turn, None, Some(0))?;
    let cast_rom = forward_image(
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
    let cast_report = cast::synthetic(&cast_rom, core)?;
    let writer = compare_writer(core, &cast_rom, 64, &turn, None, Some(restored), true)?;
    Ok(format!(
        "{short}\nFull chat draft restored on cancel and resubmitted, ROM {}\n{quick_report}\n{warm}\nMismatched key: {cold}\n{cast_report}\n{writer}",
        sfc::sha256_hex(&wide)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_capacity_and_framing() {
        assert_eq!(limit_define(18), "CHAT_DRAFT_CAP=8");
        assert_eq!(limit_define(256), "CHAT_DRAFT_CAP=30");
        assert_eq!(framed("HOW DO I"), "User: How do i\n");
        for invalid in [
            "",
            "   ",
            "A!",
            "ABCDEFGHIJKLMNOPQRSTUVWXZYABCDE",
            "é",
            "HEY\n",
        ] {
            assert!(script(invalid, 64).is_err())
        }
        assert!(script("SOMETHING", 18).is_err());
        let keys = script("P MZQ", 40).unwrap();
        assert_eq!(&keys[..9], &[1 << 7; 9]);
        assert_eq!(keys[9..14], [1 << 8, 1 << 2, 1 << 5, 1 << 5, 1 << 8]);
        assert_eq!(keys.last(), Some(&(1 << 3)));
        let starter = script(STARTER, 18).unwrap();
        for (t, value) in [
            (0, 0),
            (12, 2),
            (17, 2),
            (18, 0),
            (47, 0),
            (48, 8),
            (53, 8),
            (54, 0),
            (99, 0),
        ] {
            assert_eq!(key_at(&starter, t), value);
        }
    }

    #[test]
    fn timeline_excludes_prefill_and_rejects_missing_or_nonmonotonic_samples() {
        let mut trace = Timeline::default();
        let mut w = vec![0xff; 0x1f48];
        assert!(trace.observe(1, &[]).is_err());
        trace.observe(2, &w).unwrap();
        let mut observe = |frame, pos: u16| {
            w[0x1f46..].copy_from_slice(&pos.to_le_bytes());
            trace.observe(frame, &w)
        };
        observe(3, 0).unwrap();
        observe(100, 1).unwrap();
        observe(101, 1).unwrap();
        assert!(observe(105, 3).is_err());
        observe(150, 2).unwrap();
        assert!(observe(150, 3).is_err());
        assert!(observe(155, 0).is_err());
        observe(210, 3).unwrap();
        assert_eq!(trace.decisions(2, 3).unwrap(), &[150, 210]);
        assert_eq!(trace.decisions(3, 3).unwrap(), &[210]);
        assert!(trace.decisions(0, 3).is_err());
        assert!(trace.decisions(4, 3).is_err());
        assert!(trace.decisions(1, 4).is_err());
    }

    #[test]
    fn short_turn_uses_long_receipt_layout_and_checks_all_sections() {
        let scratch = Scratch::new("chat-proof").unwrap();
        synthetic_pack(scratch.path()).unwrap();
        let tok = fixture_tokenizer();
        assert!(reference(scratch.path(), &tok, 8, STARTER).is_err());
        let turn = reference(scratch.path(), &tok, 18, STARTER).unwrap();
        assert_eq!(
            (turn.reason, turn.ids.len(), turn.text.as_str()),
            (3, 12, "OK.")
        );
        let mut w = vec![0u8; 131072];
        w[4] = 72;
        w[0x10] = 1;
        w[0x1f46] = 12;
        w[0x1f4e] = 12;
        w[0x1f70] = 3;
        w[0x3290..0x3293].copy_from_slice(b"HEY");
        w[0x33ea] = 3;
        for i in 0..5 {
            w[0x3210 + 2 * i] = 12;
        }
        for i in 0..12 {
            let off = 2 * i;
            w[0x3240 + off..0x3242 + off].copy_from_slice(&(turn.prompt[i] as u16).to_le_bytes());
            w[0x3000 + off..0x3002 + off].copy_from_slice(&(turn.ids[i] as u16).to_le_bytes());
            let crc = if i < 11 {
                0xffff
            } else {
                crate::ref_model::crc16_update_token(0xffff, turn.ids[i] as u16)
            };
            w[0x2600 + off..0x2602 + off].copy_from_slice(&crc.to_le_bytes());
            for (j, bank) in [0x4000, 0x8400, 0x10000, 0x14400, 0x18800]
                .into_iter()
                .enumerate()
            {
                let src = 340 * i + 68 * j;
                let dst = bank + 68 * i;
                w[dst..dst + 68].copy_from_slice(&turn.kv[src..src + 68]);
            }
        }
        for (i, v) in turn.logits.iter().enumerate() {
            let at = 0x1800 + 2 * i;
            w[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        for (i, layer) in turn.residuals.as_chunks::<64>().0.iter().enumerate() {
            let mut crc = 0xffff;
            for (j, v) in layer.iter().enumerate() {
                let at = 0xc800 + 128 * i + 2 * j;
                w[at..at + 2].copy_from_slice(&v.to_le_bytes());
                crc = crate::ref_model::crc16_update_token(crc, *v as u16);
            }
            let at = 0x1cc00 + 2 * i;
            w[at..at + 2].copy_from_slice(&crc.to_le_bytes());
        }
        proof(&w, &turn, 18, None).unwrap();
        assert!(proof(&w, &turn, 18, Some(1)).is_err());
        for addr in [
            4, 0x10, 0x1f46, 0x1f4e, 0x1f70, 0x3290, 0x3293, 0x33ea, 0x3218, 0x3246, 0x300e,
            0x2608, 0x18801, 0x1803, 0xc802, 0x1cc02,
        ] {
            w[addr] ^= 1;
            assert!(proof(&w, &turn, 18, None).is_err(), "{addr:x}");
            w[addr] ^= 1;
        }
        assert!(proof(&[], &turn, 18, None).is_err());
        assert!(proof(&w, &turn, 11, None).is_err());
    }
    #[test]
    fn single_line_preserves_prefix_and_stop_priority() {
        for (id, text, last, visible, reason) in [
            (1, "BOS", true, "", 1),
            (2, "EOS", false, "", 2),
            (12, "\n", false, "", 3),
            (3, "OK\nnext", true, "OK", 3),
            (3, "OK", true, "OK", 4),
            (3, "OK", false, "OK", 0),
        ] {
            assert_eq!(stop(id, text, last), (visible, reason));
        }
    }

    #[test]
    fn directory_handles_byte_fallback_and_multibyte_glyphs() {
        let mut tok = Tokenizer {
            vocab: vec![b"normal".to_vec(); 512],
            scores: vec![1.; 512],
        };
        tok.vocab[13] = b"<0x0A>".to_vec();
        tok.vocab[511] = "éx\nextra".as_bytes().to_vec();
        let mut bank = LF_MARKER.to_vec();
        let at = bank.len();
        bank.resize(at + 512, 0);
        install_line_ends(&mut bank, &tok).unwrap();
        assert_eq!((bank[at], bank[at + 13], bank[at + 511]), (255, 0, 2));
        assert!(install_line_ends(&mut bank[..at + 511], &tok).is_err());
        assert!(install_line_ends(&mut [], &tok).is_err());
        bank.extend_from_slice(LF_MARKER);
        assert!(install_line_ends(&mut bank, &tok).is_err());
        tok.vocab.pop();
        assert!(install_line_ends(&mut bank, &tok).is_err());
    }
}
