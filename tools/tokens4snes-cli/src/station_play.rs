//! Controller and game-authority receipts for the optional two-order desk.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Policy {
    Indexed,
    Full,
    Authored,
}
impl Policy {
    pub(super) fn define(self) -> &'static str {
        match self {
            Self::Indexed => "STATION_SPARSE",
            Self::Full => "STATION_DENSE",
            Self::Authored => "STATION_GUIDE",
        }
    }
}
pub(super) fn policy(args: &[String]) -> Result<Option<Policy>, String> {
    if !args.iter().any(|a| a == "--station-policy") {
        return Ok(None);
    }
    match crate::flag_value(args, "--station-policy").as_deref() {
        Some("indexed") => Ok(Some(Policy::Indexed)),
        Some("full") => Ok(Some(Policy::Full)),
        Some("authored") => Ok(Some(Policy::Authored)),
        _ => Err("station policy must be indexed, full or authored".into()),
    }
}
pub(super) fn install_ids(rom: &mut [u8], ids: &[usize; 5]) -> Result<(), String> {
    let marker = b"STATION-SHIFT-IDS\0";
    let start = rom
        .windows(marker.len())
        .position(|v| v == marker)
        .ok_or("missing station shift IDs")?
        + marker.len();
    for (slot, id) in rom[start..start + 12]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(std::iter::once(2).chain(ids.iter().copied()))
    {
        *slot = u16::try_from(id)
            .map_err(|_| "shift row exceeds word")?
            .to_le_bytes();
    }
    Ok(())
}
pub(super) fn check(
    repo: &Path,
    core: &Path,
    rom: &[u8],
    policy: Policy,
    tables: &Path,
    tok: &crate::ref_model::Tokenizer,
    capture: Option<&Path>,
) -> Result<String, String> {
    let guided = policy == Policy::Authored;
    let expected = |draft, ids: &[usize]| -> Result<_, String> {
        let mut model = IntTransformer::load(tables)?;
        let prompt = tok.encode(draft, true, false);
        let mut residuals = Vec::new();
        let mut scores = Vec::new();
        for (pos, &id) in prompt.iter().enumerate() {
            scores = model.forward_layers(id, pos, &mut residuals);
        }
        Ok((
            ids.iter().map(|&id| scores[id]).collect::<Vec<_>>(),
            model.pack_prefix_kv(prompt.len())?,
            residuals
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect::<Vec<_>>(),
        ))
    };
    let dispatch = crate::tools::dispatch_rows(tok)?;
    let as_ids: Vec<_> = std::iter::once(2).chain(dispatch).collect();
    let aq_ids: Vec<_> = as_ids
        .iter()
        .copied()
        .filter(|&id| id != dispatch[1])
        .collect();
    let as_logits = expected("AS", &as_ids)?;
    let aq_logits = expected("AQ", &aq_ids)?;
    const A: u16 = 1 << 8;
    const B: u16 = 1;
    const RIGHT: u16 = 1 << 7;
    const LEFT: u16 = 1 << 6;
    const START: u16 = 1 << 3;
    let input = |f: u32| -> u16 {
        match f {
            150..=158 => B,
            230..=235 => START,
            2470..=2475 if guided => LEFT,
            2500..=2506 => A,
            2530..=2536 => RIGHT | A,
            2570..=2582 => A,
            2650..=2656 => B,
            2690..=2696 => B,
            2720..=2726 => A,
            2780..=2786 => START,
            5150..=5156 => LEFT,
            5180..=5186 => RIGHT | A,
            5220..=5232 => A,
            5300..=5306 => B,
            5340..=5346 => START,
            _ => editor_buttons(f),
        }
    };
    let mut ready = [None; 2];
    let mut seen = 0;
    let run = emu::drive_observed(core, rom, input, &mut |frame, ram| {
        let word = |n: usize| u16::from_le_bytes([ram[n], ram[n + 1]]);
        if (230..2470).contains(&frame) && word(0x38b0) == 1 && ready[0].is_none() {
            ready[0] = Some(frame);
        }
        if (2780..5150).contains(&frame) && word(0x38b0) == 1 && ready[1].is_none() {
            ready[1] = Some(frame);
        }
        let check = |cond: bool, msg: &str| -> Result<(), String> {
            if cond {
                Ok(())
            } else {
                Err(format!(
                    "station field {frame}: {msg}; draft {:?}, phase {}, score {}, proposal {}, selected {}, message {}, model calls {}, IDs {:?}, Q9 {:?}, count {}",
                    &ram[0x1f70..0x1f76],
                    word(0x38b0),
                    word(0x38d0),
                    word(0x38dc),
                    word(0x38da),
                    word(0x38e0),
                    word(0x38d6),
                    (0..6).map(|i| word(0x3700 + 2 * i)).collect::<Vec<_>>(),
                    (0..6)
                        .map(|i| word(0x3720 + 2 * i) as i16)
                        .collect::<Vec<_>>(),
                    word(0x38e8)
                ))
            }
        };
        let rows = |ids: &[usize],
                    (logits, kv, residuals): &(Vec<i16>, Vec<u8>, Vec<u8>)|
         -> Result<(), String> {
            if guided {
                return check(word(0x38d6) == 0, "authored ran a model");
            }
            verify_cached_positions(ram, kv, kv.len() / 340)?;
            check(
                ram.get(0xc800..0xc800 + residuals.len()) == Some(residuals.as_slice()),
                "layer words differ",
            )?;
            check(
                word(0x38e8) as usize == 2 * ids.len()
                    && ids
                        .iter()
                        .zip(logits)
                        .enumerate()
                        .all(|(i, (&id, &logit))| {
                            word(0x3700 + 2 * i) as usize == id
                                && word(0x3720 + 2 * i) as i16 == logit
                        }),
                "closed rows differ",
            )
        };
        match frame {
            210 => {
                check(
                    word(0x38d0) == 0
                        && word(0x38d6) == 0
                        && word(0x38b0) == 0
                        && &ram[0x1f72..0x1f74] == b"AS",
                    "B did not restore untouched AS",
                )?;
                seen += 1;
            }
            2450 => {
                check(
                    word(0x38dc) == if guided { 2 } else { 1 }
                        && word(0x38b0) == 1
                        && word(0x38d0) == 0,
                    "AS proposal or ownership",
                )?;
                rows(&as_ids, &as_logits)?;
                seen += 1;
            }
            2520 => {
                check(
                    word(0x38d0) == 0 && word(0x38da) == 1 && word(0x38e0) == 1,
                    "wrong legal action filed",
                )?;
                seen += 1;
            }
            2555 => {
                check(
                    word(0x38d0) == 0 && word(0x38da) == 2 && word(0x38e0) == 0,
                    "direction and A filed",
                )?;
                seen += 1;
            }
            2605 => {
                check(
                    word(0x38d0) == 1
                        && word(0x38d2) == 2
                        && word(0x38d4) == 0
                        && word(0x38b0) == 2,
                    "first filing or held A changed score",
                )?;
                seen += 1;
            }
            5100 => {
                check(
                    word(0x38dc) == 3 && word(0x38b0) == 1 && word(0x38d0) == 1,
                    "AQ proposal or ownership",
                )?;
                rows(&aq_ids, &aq_logits)?;
                seen += 1;
            }
            5170 => {
                check(
                    word(0x38da) == 1 && word(0x38d0) == 1,
                    "left selected unavailable SAY",
                )?;
                seen += 1;
            }
            5205 => {
                check(
                    word(0x38da) == 3 && word(0x38d0) == 1,
                    "right and A filed AQ",
                )?;
                seen += 1;
            }
            5250 => {
                check(
                    word(0x38d0) == 2
                        && word(0x38d2) == 2
                        && word(0x38d4) == 3
                        && word(0x38b0) == 2,
                    "incorrect final score or observations",
                )?;
                seen += 1;
            }
            _ => (),
        }
        Ok(())
    })?;
    if seen != 9
        || run.wram.get(0x38dc..0x38de) != Some(&[0, 0])
        || run.wram.get(0x38d6..0x38d8) != Some(&[if guided { 0 } else { 2 }, 0])
    {
        return Err(format!(
            "station did not abstain after both completed jobs (checks {seen}, frame {})",
            run.frames
        ));
    }
    let screen = run.frame.as_ref().ok_or("missing station framebuffer")?;
    // After the shift the board names why nothing can be filed, in place of
    // a WAIT proposal and selection.
    for (row, line) in [
        (2, "STATION SHIFT"),
        (3, "SHIFT COMPLETE"),
        (4, "SCORE TWO OF TWO"),
        (8, ""),
        (9, ""),
        (11, ""),
        (12, ""),
        (15, ""),
        (18, "ALL ORDERS FILED"),
    ] {
        emu::terminal_text_row(screen, row, line)?;
    }
    let [Some(first), Some(second)] = ready else {
        return Err("missing ready fields".into());
    };
    let mut captured = None;
    emu::drive_pad_checkpoints(
        core,
        rom,
        input,
        &[2450, 2605, 5100],
        0x38ec,
        &mut |view: &emu::EmuRun| {
            let panel = view.frame.as_ref().ok_or("missing proposal framebuffer")?;
            if view.frames == 2605 {
                // Filing clears the stale proposal and selection.
                for (row, line) in [
                    (3, "TYPE AQ  FOR THE DIAL"),
                    (4, "SCORE ONE OF TWO"),
                    (8, ""),
                    (9, ""),
                    (11, ""),
                    (12, ""),
                    (15, ""),
                    (18, "FILED"),
                ] {
                    emu::terminal_text_row(panel, row, line)?;
                }
                return Ok(());
            }
            let (order, score, proposal) = if view.frames == 2450 {
                (
                    "TYPE AS  FOR THE CALL SIGN",
                    "SCORE ZERO OF TWO",
                    if guided { "SAY" } else { "SEE" },
                )
            } else {
                ("TYPE AQ  FOR THE DIAL", "SCORE ONE OF TWO", "HOLD")
            };
            for (row, line) in [
                (2, "STATION SHIFT"),
                (3, order),
                (4, score),
                (9, proposal),
                (12, proposal),
                (15, "LEFT RIGHT CHOOSE   A FILE"),
                (18, ""),
            ] {
                emu::terminal_text_row(panel, row, line)?;
            }
            if view.frames == 2450
                && policy == Policy::Indexed
                && crate::hostpath::is_named_core(core, "snes9x")
            {
                let published = repo.join("docs/screens/station-shift.png");
                let actual = emu::encode_png(&emu::crop_black(panel))?;
                if actual != sfc::read_capped(&published, 1024 * 1024)? {
                    return Err(
                        "Snes9x station proposal differs from the published field 2450".into(),
                    );
                }
            }
            if view.frames == 2450 && capture.is_some() {
                captured = Some(emu::crop_black(panel));
            }
            Ok(())
        },
    )?;
    if let (Some(path), Some(frame)) = (capture, captured) {
        crate::scene_tiles::publish_capture(&frame, path)?;
    }
    let calls = if guided { 0 } else { 2 };
    Ok(format!(
        "{}: player filed SAY then HOLD, score 2/2; AS ready at {first} after Start 230, AQ ready at {second} after Start 2780; {calls} model decisions, final abstain at field {}; ROM {}",
        policy.define(),
        run.frames,
        sfc::sha256_hex(rom)
    ))
}

/// CI uses its existing model-free keyboard fixture. The guide must file both
/// actual controller orders without entering the classifier, even once.
pub(super) fn synthetic_guide(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    tok: &crate::ref_model::Tokenizer,
    core: &Path,
) -> Result<(), String> {
    let actions = SYNTHETIC_DISPATCH.map(|id| vec![400, id]);
    let rom = forward_image(
        repo,
        tables,
        pack,
        true,
        &SYNTHETIC_DISPATCH,
        ForwardMode::ActionDesk {
            policy: Some(Policy::Authored),
            tokenizer: tok,
            actions: &actions,
        },
    )?;
    let input = |f| match f {
        140..=145 | 210..=215 | 280..=285 => 1 << 8,
        165..=170 | 190..=195 | 310..=315 => 1,
        245..=250 | 340..=345 => 1 << 3,
        _ => editor_buttons(f),
    };
    let run = emu::drive_pad(core, &rom, Some((0x10, 1)), 400, input)?;
    if run.wram.get(0x38d0..0x38d8) != Some(&[2, 0, 2, 0, 3, 0, 0, 0])
        || run.wram.get(0x38dc) != Some(&0)
    {
        return Err("synthetic station guide did not file both actions and abstain".into());
    }
    emu::terminal_text_row(
        run.frame.as_ref().ok_or("missing station shift score")?,
        4,
        "SCORE TWO OF TWO",
    )
}
